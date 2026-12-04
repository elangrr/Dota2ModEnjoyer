use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use dme_core::pictures;
use dme_core::vpk::Archive;
use eframe::egui;

const LARGEST_SIDE: u32 = 256;
const LOADERS: usize = 3;
const MOST_WAITING: usize = 240;
const MOST_KEPT: usize = 500;
const MOST_MISSING: usize = 500;
const MAX_UPLOADS_PER_FRAME: usize = 16;

type Decoded = (u64, String, Option<egui::ColorImage>);

pub struct Pictures {
    ctx: egui::Context,
    known: HashMap<String, Slot>,
    loading_count: usize,
    archive_gen: u64,
    wanted: Vec<String>,
    shared: Arc<Shared>,
    read: Receiver<Decoded>,
    frame: u64,
}

enum Slot {
    Loading,
    Ready { texture: egui::TextureHandle, shown: u64 },
    Missing { shown: u64 },
}

struct Shared {
    archive: Mutex<(u64, Option<Arc<Archive>>)>,
    waiting: Mutex<Vec<(u64, String)>>,
    wake: Condvar,
    closed: AtomicBool,
}

impl Pictures {
    pub fn new(ctx: &egui::Context) -> Pictures {
        let shared = Arc::new(Shared {
            archive: Mutex::new((0, None)),
            waiting: Mutex::new(Vec::new()),
            wake: Condvar::new(),
            closed: AtomicBool::new(false),
        });
        let (sender, read) = mpsc::channel();
        for number in 0..LOADERS {
            let (shared, sender, ctx) = (Arc::clone(&shared), sender.clone(), ctx.clone());
            std::thread::Builder::new()
                .name(format!("pictures {number}"))
                .spawn(move || load_pictures(&shared, &sender, &ctx))
                .expect("a thread can be started");
        }
        Pictures { ctx: ctx.clone(), known: HashMap::new(), loading_count: 0, archive_gen: 0, wanted: Vec::new(), shared, read, frame: 0 }
    }

    pub fn use_archive(&mut self, archive: Arc<Archive>) {
        self.archive_gen = self.archive_gen.wrapping_add(1);
        *self.shared.archive.lock().unwrap_or_else(PoisonError::into_inner) = (self.archive_gen, Some(archive));
        self.shared.waiting.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.wanted.clear();
        self.known.clear();
        self.loading_count = 0;
    }

    pub fn begin_frame(&mut self) {
        self.frame += 1;
        let mut uploaded = 0usize;
        while uploaded < MAX_UPLOADS_PER_FRAME
            && let Ok((generation, path, image)) = self.read.try_recv()
        {
            if generation != self.archive_gen {
                continue;
            }
            let slot = match image {
                Some(image) => {
                    uploaded += 1;
                    let texture = self.ctx.load_texture(path.as_str(), image, egui::TextureOptions::LINEAR);
                    Slot::Ready { texture, shown: self.frame }
                }
                None => Slot::Missing { shown: self.frame },
            };
            if matches!(self.known.insert(path, slot), Some(Slot::Loading)) {
                self.loading_count = self.loading_count.saturating_sub(1);
            }
        }
        if uploaded == MAX_UPLOADS_PER_FRAME {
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
        let mut waiting = self.shared.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.extend(self.wanted.drain(..).rev().map(|path| (generation, path)));
        if waiting.len() > MOST_WAITING {
            let stale = waiting.len() - MOST_WAITING;
            for (item_gen, path) in waiting.drain(..stale) {
                if item_gen == generation && matches!(self.known.remove(&path), Some(Slot::Loading)) {
                    self.loading_count = self.loading_count.saturating_sub(1);
                }
            }
        }
        drop(waiting);
        self.shared.wake.notify_all();
    }

    pub fn get(&mut self, path: &str) -> Option<(egui::TextureId, egui::Vec2)> {
        match self.known.get_mut(path) {
            Some(Slot::Ready { texture, shown }) => {
                *shown = self.frame;
                Some((texture.id(), texture.size_vec2()))
            }
            Some(Slot::Missing { shown }) => {
                *shown = self.frame;
                None
            }
            Some(Slot::Loading) => None,
            None => {
                self.known.insert(path.to_string(), Slot::Loading);
                self.loading_count += 1;
                self.wanted.push(path.to_string());
                None
            }
        }
    }

    pub fn loading(&self) -> usize {
        self.loading_count
    }

    fn forget_old(&mut self) {
        let on_screen = self.frame.saturating_sub(2);
        let evict = |mut items: Vec<(u64, String)>, cap: usize, known: &mut HashMap<String, Slot>| {
            if items.len() <= cap {
                return;
            }
            items.sort_unstable_by_key(|(shown, _)| *shown);
            let too_many = items.len() - cap * 3 / 4;
            for (_, path) in items.into_iter().take(too_many).filter(|(shown, _)| *shown < on_screen) {
                known.remove(&path);
            }
        };
        let mut ready = Vec::new();
        let mut missing = Vec::new();
        for (path, slot) in &self.known {
            match slot {
                Slot::Ready { shown, .. } => ready.push((*shown, path.clone())),
                Slot::Missing { shown } => missing.push((*shown, path.clone())),
                Slot::Loading => {}
            }
        }
        evict(ready, MOST_KEPT, &mut self.known);
        evict(missing, MOST_MISSING, &mut self.known);
    }
}

impl Drop for Pictures {
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::Relaxed);
        self.shared.wake.notify_all();
    }
}

fn load_pictures(shared: &Shared, read: &Sender<Decoded>, ctx: &egui::Context) {
    let mut open = dme_core::vpk::OpenFiles::default();
    let mut open_for: Option<usize> = None;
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
                open_for = None;
                waiting = shared.wake.wait(waiting).unwrap_or_else(PoisonError::into_inner);
            }
        };
        let (current_gen, archive) = shared.archive.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if current_gen != generation {
            continue;
        }
        let image = archive.and_then(|archive| {
            let ptr = Arc::as_ptr(&archive) as usize;
            if open_for != Some(ptr) {
                open = dme_core::vpk::OpenFiles::default();
                open_for = Some(ptr);
            }
            let file = archive.read_keeping_open(&path, &open).ok()??;
            std::panic::catch_unwind(|| decode_picture(&file)).ok().flatten()
        });
        if read.send((generation, path, image)).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}

fn decode_picture(file: &[u8]) -> Option<egui::ColorImage> {
    let picture = pictures::decode(file).ok()?.fit_within(LARGEST_SIDE, LARGEST_SIDE);
    Some(egui::ColorImage::from_rgba_unmultiplied([picture.width as usize, picture.height as usize], &picture.rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_decode_replies_from_an_earlier_archive_are_discarded() {
        let (sender, read) = mpsc::channel();
        let shared = Arc::new(Shared {
            archive: Mutex::new((2, None)),
            waiting: Mutex::new(Vec::new()),
            wake: Condvar::new(),
            closed: AtomicBool::new(false),
        });
        let mut pictures = Pictures {
            ctx: egui::Context::default(),
            known: HashMap::new(),
            loading_count: 0,
            archive_gen: 2,
            wanted: Vec::new(),
            shared,
            read,
            frame: 0,
        };
        sender.send((1, "old/icon.png".to_string(), None)).unwrap();
        pictures.known.insert("new/icon.png".to_string(), Slot::Loading);
        pictures.loading_count = 1;
        sender.send((2, "new/icon.png".to_string(), None)).unwrap();

        pictures.begin_frame();
        assert!(!pictures.known.contains_key("old/icon.png"));
        assert!(matches!(pictures.known.get("new/icon.png"), Some(Slot::Missing { .. })));
        assert_eq!(pictures.loading(), 0);
    }
}
