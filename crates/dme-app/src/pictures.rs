use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use dme_core::pictures;
use dme_core::vpk::Archive;
use eframe::egui;

const LARGEST_SIDE: u32 = 256;
const LARGEST_SIDE_LARGE: u32 = 678;
const LARGE: &str = "large:";
const MOST_WAITING: usize = 240;
const MAX_GPU_BYTES: usize = 64 * 1024 * 1024;
const MOST_READY: usize = 2000;
const MOST_MISSING: usize = 500;
const MAX_UPLOAD_PIXELS_PER_FRAME: usize = 1_048_576;
const MAX_UPLOADS_PER_FRAME: usize = 48;

type Decoded = (u64, Arc<str>, Option<egui::ColorImage>);

fn loader_count() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(3, 6)
}

pub fn large(path: &str) -> String {
    format!("{LARGE}{path}")
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Found {
    Ready(egui::TextureId, egui::Vec2),
    Coming,
    Missing,
}

pub struct Pictures {
    ctx: egui::Context,
    known: HashMap<Arc<str>, Slot>,
    loading_count: usize,
    ready_count: usize,
    ready_bytes: usize,
    missing_count: usize,
    has_loaders: bool,
    archive_gen: u64,
    wanted: Vec<Arc<str>>,
    shared: Arc<Shared>,
    read: Receiver<Decoded>,
    frame: u64,
}

enum Slot {
    Loading,
    Ready { texture: egui::TextureHandle, shown: u64, bytes: usize },
    Missing { shown: u64 },
}

struct Shared {
    archive_gen: AtomicU64,
    archive: Mutex<(u64, Option<Arc<Archive>>)>,
    waiting: Mutex<Vec<(u64, Arc<str>)>>,
    wake: Condvar,
    repaint_pending: AtomicBool,
    closed: AtomicBool,
}

impl Pictures {
    pub fn new(ctx: &egui::Context) -> Pictures {
        let (mut pictures, sender) = Pictures::without_loaders(ctx);
        for number in 0..loader_count() {
            let (shared, sender, ctx) = (Arc::clone(&pictures.shared), sender.clone(), ctx.clone());
            if std::thread::Builder::new().name(format!("pictures {number}")).spawn(move || load_pictures(&shared, &sender, &ctx)).is_ok() {
                pictures.has_loaders = true;
            }
        }
        pictures
    }

    fn without_loaders(ctx: &egui::Context) -> (Pictures, Sender<Decoded>) {
        let (sender, read) = mpsc::channel();
        let pictures = Pictures {
            ctx: ctx.clone(),
            known: HashMap::new(),
            loading_count: 0,
            ready_count: 0,
            ready_bytes: 0,
            missing_count: 0,
            has_loaders: false,
            archive_gen: 0,
            wanted: Vec::new(),
            shared: Arc::new(Shared {
                archive_gen: AtomicU64::new(0),
                archive: Mutex::new((0, None)),
                waiting: Mutex::new(Vec::new()),
                wake: Condvar::new(),
                repaint_pending: AtomicBool::new(false),
                closed: AtomicBool::new(false),
            }),
            read,
            frame: 0,
        };
        (pictures, sender)
    }

    pub fn use_archive(&mut self, archive: Arc<Archive>) {
        self.archive_gen += 1;
        *self.shared.archive.lock().unwrap_or_else(PoisonError::into_inner) = (self.archive_gen, Some(archive));
        self.shared.archive_gen.store(self.archive_gen, Ordering::Release);
        self.shared.waiting.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.shared.wake.notify_all();
        self.wanted.clear();
        self.clear_known();
    }

    pub fn begin_frame(&mut self) {
        self.frame += 1;
        self.shared.repaint_pending.store(false, Ordering::SeqCst);
        let mut uploaded = 0usize;
        let mut uploaded_pixels = 0usize;
        let mut hit_budget = false;
        while let Ok((generation, path, image)) = self.read.try_recv() {
            if generation != self.archive_gen {
                continue;
            }
            let slot = match image {
                Some(image) => {
                    let pixels = image.size[0].saturating_mul(image.size[1]);
                    let bytes = pixels.saturating_mul(4);
                    uploaded += 1;
                    uploaded_pixels = uploaded_pixels.saturating_add(pixels);
                    let texture = self.ctx.load_texture(path.as_ref(), image, egui::TextureOptions::LINEAR);
                    Slot::Ready { texture, shown: self.frame, bytes }
                }
                None => Slot::Missing { shown: self.frame },
            };
            self.insert_slot(path, slot);
            if uploaded >= MAX_UPLOADS_PER_FRAME || uploaded_pixels >= MAX_UPLOAD_PIXELS_PER_FRAME {
                hit_budget = true;
                break;
            }
        }
        if hit_budget {
            self.shared.repaint_pending.store(true, Ordering::SeqCst);
            self.ctx.request_repaint();
        }
        if self.frame.is_multiple_of(120) {
            self.forget_old();
        }
    }

    pub fn end_frame(&mut self) {
        if self.wanted.is_empty() {
            return;
        }
        let generation = self.archive_gen;
        let dropped: Vec<Arc<str>> = {
            let mut waiting = self.shared.waiting.lock().unwrap_or_else(PoisonError::into_inner);
            waiting.extend(self.wanted.drain(..).rev().map(|path| (generation, path)));
            if waiting.len() > MOST_WAITING {
                let stale = waiting.len() - MOST_WAITING;
                waiting.drain(..stale).filter_map(|(item_gen, path)| (item_gen == generation).then_some(path)).collect()
            } else {
                Vec::new()
            }
        };
        for path in dropped {
            if matches!(self.known.get(&path), Some(Slot::Loading)) {
                self.remove_slot(&path);
            }
        }
        self.shared.wake.notify_all();
    }

    pub fn get(&mut self, path: &str) -> Option<(egui::TextureId, egui::Vec2)> {
        match self.known.get_mut(path) {
            Some(Slot::Ready { texture, shown, .. }) => {
                *shown = self.frame;
                Some((texture.id(), texture.size_vec2()))
            }
            Some(Slot::Missing { shown }) => {
                *shown = self.frame;
                None
            }
            Some(Slot::Loading) => None,
            None => {
                if !self.has_loaders {
                    return None;
                }
                let key: Arc<str> = Arc::from(path);
                self.insert_slot(Arc::clone(&key), Slot::Loading);
                self.wanted.push(key);
                None
            }
        }
    }

    pub fn find(&mut self, path: &str) -> Found {
        match self.get(path) {
            Some((texture, size)) => Found::Ready(texture, size),
            None if matches!(self.known.get(path), Some(Slot::Loading)) => Found::Coming,
            None => Found::Missing,
        }
    }

    pub fn loading(&self) -> usize {
        self.loading_count
    }

    fn clear_known(&mut self) {
        self.known.clear();
        self.loading_count = 0;
        self.ready_count = 0;
        self.ready_bytes = 0;
        self.missing_count = 0;
    }

    fn track_added(&mut self, slot: &Slot) {
        match slot {
            Slot::Loading => self.loading_count += 1,
            Slot::Ready { bytes, .. } => {
                self.ready_count += 1;
                self.ready_bytes = self.ready_bytes.saturating_add(*bytes);
            }
            Slot::Missing { .. } => self.missing_count += 1,
        }
    }

    fn track_removed(&mut self, slot: &Slot) {
        match slot {
            Slot::Loading => self.loading_count = self.loading_count.saturating_sub(1),
            Slot::Ready { bytes, .. } => {
                self.ready_count = self.ready_count.saturating_sub(1);
                self.ready_bytes = self.ready_bytes.saturating_sub(*bytes);
            }
            Slot::Missing { .. } => self.missing_count = self.missing_count.saturating_sub(1),
        }
    }

    fn insert_slot(&mut self, path: Arc<str>, slot: Slot) {
        self.track_added(&slot);
        if let Some(previous) = self.known.insert(path, slot) {
            self.track_removed(&previous);
        }
    }

    fn remove_slot(&mut self, path: &str) {
        if let Some(removed) = self.known.remove(path) {
            self.track_removed(&removed);
        }
    }

    fn forget_old(&mut self) {
        if self.ready_bytes > MAX_GPU_BYTES || self.ready_count > MOST_READY {
            self.forget_until(
                |slot| if let Slot::Ready { shown, .. } = slot { Some(*shown) } else { None },
                |pictures| pictures.ready_bytes <= MAX_GPU_BYTES * 3 / 4 && pictures.ready_count <= MOST_READY * 3 / 4,
            );
        }
        if self.missing_count > MOST_MISSING {
            self.forget_until(
                |slot| if let Slot::Missing { shown } = slot { Some(*shown) } else { None },
                |pictures| pictures.missing_count <= MOST_MISSING * 3 / 4,
            );
        }
    }

    fn forget_until(&mut self, shown: impl Fn(&Slot) -> Option<u64>, enough: impl Fn(&Pictures) -> bool) {
        let on_screen = self.frame.saturating_sub(2);
        let mut old: Vec<(u64, Arc<str>)> =
            self.known.iter().filter_map(|(path, slot)| shown(slot).filter(|frame| *frame < on_screen).map(|frame| (frame, Arc::clone(path)))).collect();
        old.sort_unstable_by_key(|(frame, _)| *frame);
        for (_, path) in old {
            if enough(self) {
                break;
            }
            self.remove_slot(&path);
        }
    }

    #[cfg(test)]
    pub(crate) fn test_inert(ctx: &egui::Context) -> Pictures {
        Pictures::without_loaders(ctx).0
    }

    #[cfg(test)]
    pub(crate) fn test_set_ready(&mut self, path: &str, size: [usize; 2]) {
        let image = egui::ColorImage::filled(size, egui::Color32::WHITE);
        let bytes = size[0].saturating_mul(size[1]).saturating_mul(4);
        let texture = self.ctx.load_texture(path, image, egui::TextureOptions::LINEAR);
        self.insert_slot(Arc::from(path), Slot::Ready { texture, shown: self.frame, bytes });
    }

    #[cfg(test)]
    pub(crate) fn test_set_loading(&mut self, path: &str) {
        self.insert_slot(Arc::from(path), Slot::Loading);
    }

    #[cfg(test)]
    pub(crate) fn test_set_missing(&mut self, path: &str) {
        self.insert_slot(Arc::from(path), Slot::Missing { shown: self.frame });
    }
}

impl Drop for Pictures {
    fn drop(&mut self) {
        let waiting = self.shared.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        self.shared.closed.store(true, Ordering::Relaxed);
        drop(waiting);
        self.shared.wake.notify_all();
    }
}

fn decode_guarded(open: &mut dme_core::vpk::OpenFiles, work: impl FnOnce(&dme_core::vpk::OpenFiles) -> Option<egui::ColorImage>) -> Option<egui::ColorImage> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(open))) {
        Ok(image) => image,
        Err(_) => {
            *open = dme_core::vpk::OpenFiles::default();
            None
        }
    }
}

fn load_pictures(shared: &Shared, read: &Sender<Decoded>, ctx: &egui::Context) {
    let mut open = dme_core::vpk::OpenFiles::default();
    let mut cached_gen: u64 = 0;
    let mut cached_archive: Option<Arc<Archive>> = None;
    loop {
        let (generation, path) = {
            let mut waiting = shared.waiting.lock().unwrap_or_else(PoisonError::into_inner);
            loop {
                if shared.closed.load(Ordering::Relaxed) {
                    return;
                }
                if let Some(item) = waiting.pop() {
                    break item;
                }
                open.clear();
                if cached_gen != shared.archive_gen.load(Ordering::Acquire) {
                    cached_archive = None;
                    cached_gen = 0;
                }
                waiting = shared.wake.wait(waiting).unwrap_or_else(PoisonError::into_inner);
            }
        };
        let current_gen = shared.archive_gen.load(Ordering::Acquire);
        if current_gen != generation {
            continue;
        }
        if cached_gen != current_gen {
            let (locked_gen, locked_archive) = shared.archive.lock().unwrap_or_else(PoisonError::into_inner).clone();
            if locked_gen != generation {
                continue;
            }
            open.clear();
            cached_gen = locked_gen;
            cached_archive = locked_archive;
        }
        let image = cached_archive.as_ref().and_then(|archive| {
            decode_guarded(&mut open, |open| {
                let (path, side) = path.strip_prefix(LARGE).map_or((&*path, LARGEST_SIDE), |path| (path, LARGEST_SIDE_LARGE));
                let file = archive.read_keeping_open(path, open).ok()??;
                decode_picture(&file, side)
            })
        });
        if read.send((generation, path, image)).is_err() {
            return;
        }
        if !shared.repaint_pending.swap(true, Ordering::SeqCst) {
            ctx.request_repaint();
        }
    }
}

fn decode_picture(file: &[u8], side: u32) -> Option<egui::ColorImage> {
    let picture = pictures::decode(file).ok()?.fit_within(side, side);
    Some(egui::ColorImage::from_rgba_unmultiplied([picture.width as usize, picture.height as usize], &picture.rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_pictures(archive_gen: u64) -> (Pictures, Sender<Decoded>) {
        let (mut pictures, sender) = Pictures::without_loaders(&egui::Context::default());
        pictures.archive_gen = archive_gen;
        (pictures, sender)
    }

    #[test]
    fn stale_decode_replies_from_an_earlier_archive_are_discarded() {
        let (mut pictures, sender) = test_pictures(2);
        sender.send((1, Arc::from("old/icon.png"), None)).unwrap();
        pictures.insert_slot(Arc::from("new/icon.png"), Slot::Loading);
        assert_eq!(pictures.loading(), 1);
        sender.send((2, Arc::from("new/icon.png"), None)).unwrap();

        pictures.begin_frame();
        assert!(!pictures.known.contains_key("old/icon.png"));
        assert!(matches!(pictures.known.get("new/icon.png"), Some(Slot::Missing { .. })));
        assert_eq!(pictures.loading(), 0);
        assert_eq!(pictures.missing_count, 1);
    }

    #[test]
    fn a_picture_that_is_coming_is_told_from_one_that_is_not_there() {
        let (mut pictures, sender) = test_pictures(1);
        pictures.has_loaders = true;
        let name = large("set.png");
        assert_eq!(pictures.find(&name), Found::Coming);
        assert_eq!(pictures.wanted.len(), 1, "asking is what gets it read");
        assert_eq!(pictures.find("set.png"), Found::Coming, "its usual size is a picture of its own");
        sender.send((1, Arc::from(name.as_str()), Some(egui::ColorImage::filled([448, 678], egui::Color32::WHITE)))).unwrap();
        sender.send((1, Arc::from("set.png"), None)).unwrap();
        pictures.begin_frame();
        assert!(matches!(pictures.find(&name), Found::Ready(_, size) if size == egui::vec2(448.0, 678.0)));
        assert_eq!(pictures.find("set.png"), Found::Missing);
    }

    #[test]
    fn closing_waits_for_a_loader_about_to_sleep_and_every_loader_ends() {
        let pictures = Pictures::new(&egui::Context::default());
        let shared = Arc::clone(&pictures.shared);
        let waiting = shared.waiting.lock().unwrap();
        let closing = std::thread::spawn(move || drop(pictures));
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(!shared.closed.load(Ordering::Relaxed), "closed behind the back of a loader that is about to sleep");
        drop(waiting);
        closing.join().unwrap();
        assert!(shared.closed.load(Ordering::Relaxed));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while Arc::strong_count(&shared) > 1 {
            assert!(std::time::Instant::now() < until, "{} loaders are still there", Arc::strong_count(&shared) - 1);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn decode_guarded_catches_read_and_decode_panics_and_clears_open_files() {
        let mut open = dme_core::vpk::OpenFiles::default();
        let panicked = decode_guarded(&mut open, |_| panic!("corrupt VPK read panic"));
        assert!(panicked.is_none());
        let ok = decode_guarded(&mut open, |_| Some(egui::ColorImage::filled([4, 4], egui::Color32::WHITE)));
        assert_eq!(ok.map(|img| img.size), Some([4, 4]));
    }

    #[test]
    fn pixel_upload_budget_uploads_at_least_one_large_tile_and_many_small_icons() {
        let (mut pictures, sender) = test_pictures(1);
        for i in 0..40 {
            let path: Arc<str> = Arc::from(format!("icon/{i}.png"));
            pictures.insert_slot(Arc::clone(&path), Slot::Loading);
            sender.send((1, path, Some(egui::ColorImage::filled([32, 32], egui::Color32::WHITE)))).unwrap();
        }
        pictures.begin_frame();
        assert_eq!(pictures.ready_count, 40);
        assert_eq!(pictures.loading(), 0);
        assert_eq!(pictures.ready_bytes, 40 * 32 * 32 * 4);
        assert!(!pictures.shared.repaint_pending.load(Ordering::SeqCst));

        for i in 0..2 {
            let path: Arc<str> = Arc::from(format!("big/{i}.png"));
            pictures.insert_slot(Arc::clone(&path), Slot::Loading);
            sender.send((1, path, Some(egui::ColorImage::filled([1024, 1024], egui::Color32::WHITE)))).unwrap();
        }
        pictures.begin_frame();
        assert_eq!(pictures.ready_count, 41, "only one 1M-pixel texture uploaded in this frame");
        assert!(pictures.shared.repaint_pending.load(Ordering::SeqCst), "follow-up frame requested");
        pictures.begin_frame();
        assert_eq!(pictures.ready_count, 42);
        assert_eq!(pictures.loading(), 0);
    }

    #[test]
    fn gpu_byte_budget_evicts_oldest_offscreen_textures() {
        let (mut pictures, sender) = test_pictures(1);
        for i in 0..18 {
            let path: Arc<str> = Arc::from(format!("screen/{i}.png"));
            pictures.insert_slot(Arc::clone(&path), Slot::Loading);
            sender.send((1, path, Some(egui::ColorImage::filled([1024, 1024], egui::Color32::WHITE)))).unwrap();
            pictures.begin_frame();
        }
        assert_eq!(pictures.ready_count, 18);
        assert!(pictures.ready_bytes > MAX_GPU_BYTES);
        pictures.frame = 120;
        pictures.forget_old();
        assert!(pictures.ready_bytes <= MAX_GPU_BYTES * 3 / 4, "evicted down to 75% of budget");
        assert!(!pictures.known.contains_key("screen/0.png"), "oldest evicted first");
        assert!(pictures.known.contains_key("screen/17.png"), "newest kept");
    }

    #[test]
    fn missing_markers_long_out_of_sight_are_forgotten_and_pictures_stay() {
        let (mut pictures, _sender) = test_pictures(1);
        let texture = pictures.ctx.load_texture("old", egui::ColorImage::filled([4, 4], egui::Color32::WHITE), egui::TextureOptions::LINEAR);
        pictures.insert_slot(Arc::from("old.png"), Slot::Ready { texture, shown: 0, bytes: 64 });
        for shown in 0..=MOST_MISSING as u64 {
            pictures.insert_slot(Arc::from(format!("gone/{shown}.png")), Slot::Missing { shown });
        }
        pictures.frame = 1000;
        pictures.forget_old();
        assert_eq!(pictures.missing_count, MOST_MISSING * 3 / 4);
        assert!(!pictures.known.contains_key("gone/0.png"), "the longest out of sight goes first");
        assert!(pictures.known.contains_key(format!("gone/{MOST_MISSING}.png").as_str()));
        assert!(pictures.known.contains_key("old.png"), "a picture is no missing one");
    }
}
