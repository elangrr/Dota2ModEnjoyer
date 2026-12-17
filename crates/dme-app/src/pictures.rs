use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use dme_core::pictures;
use dme_core::vpk::Archive;
use eframe::egui;

const LARGEST_SIDE: u32 = 256;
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
        let shared = Arc::new(Shared {
            archive_gen: AtomicU64::new(0),
            archive: Mutex::new((0, None)),
            waiting: Mutex::new(Vec::new()),
            wake: Condvar::new(),
            repaint_pending: AtomicBool::new(false),
            closed: AtomicBool::new(false),
        });
        let (sender, read) = mpsc::channel();
        let mut spawned = 0usize;
        for number in 0..loader_count() {
            let (shared, sender, ctx) = (Arc::clone(&shared), sender.clone(), ctx.clone());
            if std::thread::Builder::new().name(format!("pictures {number}")).spawn(move || load_pictures(&shared, &sender, &ctx)).is_ok() {
                spawned += 1;
            }
        }
        Pictures {
            ctx: ctx.clone(),
            known: HashMap::new(),
            loading_count: 0,
            ready_count: 0,
            ready_bytes: 0,
            missing_count: 0,
            has_loaders: spawned > 0,
            archive_gen: 0,
            wanted: Vec::new(),
            shared,
            read,
            frame: 0,
        }
    }

    pub fn use_archive(&mut self, archive: Arc<Archive>) {
        self.archive_gen = self.archive_gen.wrapping_add(1);
        if self.archive_gen == 0 {
            self.archive_gen = 1;
        }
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
        let over_ready = self.ready_bytes > MAX_GPU_BYTES || self.ready_count > MOST_READY;
        let over_missing = self.missing_count > MOST_MISSING;
        if !over_ready && !over_missing {
            return;
        }
        let on_screen = self.frame.saturating_sub(2);
        if over_ready {
            let mut ready: Vec<(u64, Arc<str>)> = self
                .known
                .iter()
                .filter_map(|(path, slot)| match slot {
                    Slot::Ready { shown, .. } if *shown < on_screen => Some((*shown, Arc::clone(path))),
                    _ => None,
                })
                .collect();
            ready.sort_unstable_by_key(|(shown, _)| *shown);
            let target_bytes = MAX_GPU_BYTES * 3 / 4;
            let target_count = MOST_READY * 3 / 4;
            for (_, path) in ready {
                if self.ready_bytes <= target_bytes && self.ready_count <= target_count {
                    break;
                }
                self.remove_slot(&path);
            }
        }
        if over_missing {
            let mut missing: Vec<(u64, Arc<str>)> = self
                .known
                .iter()
                .filter_map(|(path, slot)| match slot {
                    Slot::Missing { shown } if *shown < on_screen => Some((*shown, Arc::clone(path))),
                    _ => None,
                })
                .collect();
            missing.sort_unstable_by_key(|(shown, _)| *shown);
            let target_missing = MOST_MISSING * 3 / 4;
            for (_, path) in missing {
                if self.missing_count <= target_missing {
                    break;
                }
                self.remove_slot(&path);
            }
        }
    }
}

impl Drop for Pictures {
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::Relaxed);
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
                let file = archive.read_keeping_open(&path, open).ok()??;
                decode_picture(&file)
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

fn decode_picture(file: &[u8]) -> Option<egui::ColorImage> {
    let picture = pictures::decode(file).ok()?.fit_within(LARGEST_SIDE, LARGEST_SIDE);
    Some(egui::ColorImage::from_rgba_unmultiplied([picture.width as usize, picture.height as usize], &picture.rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_pictures(archive_gen: u64) -> (Pictures, Sender<Decoded>) {
        let (sender, read) = mpsc::channel();
        let shared = Arc::new(Shared {
            archive_gen: AtomicU64::new(archive_gen),
            archive: Mutex::new((archive_gen, None)),
            waiting: Mutex::new(Vec::new()),
            wake: Condvar::new(),
            repaint_pending: AtomicBool::new(false),
            closed: AtomicBool::new(false),
        });
        let pictures = Pictures {
            ctx: egui::Context::default(),
            known: HashMap::new(),
            loading_count: 0,
            ready_count: 0,
            ready_bytes: 0,
            missing_count: 0,
            has_loaders: true,
            archive_gen,
            wanted: Vec::new(),
            shared,
            read,
            frame: 0,
        };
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
}
