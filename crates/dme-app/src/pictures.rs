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
const MAX_UPLOADS_PER_FRAME: usize = 16;

pub struct Pictures {
    ctx: egui::Context,
    known: HashMap<String, Slot>,
    loading_count: usize,
    wanted: Vec<String>,
    shared: Arc<Shared>,
    read: Receiver<(String, Option<egui::ColorImage>)>,
    frame: u64,
}

enum Slot {
    Loading,
    Ready { texture: egui::TextureHandle, shown: u64 },
    Missing,
}

struct Shared {
    archive: Mutex<Option<Arc<Archive>>>,
    waiting: Mutex<Vec<String>>,
    wake: Condvar,
    closed: AtomicBool,
}

impl Pictures {
    pub fn new(ctx: &egui::Context) -> Pictures {
        let shared = Arc::new(Shared {
            archive: Mutex::new(None),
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
        Pictures { ctx: ctx.clone(), known: HashMap::new(), loading_count: 0, wanted: Vec::new(), shared, read, frame: 0 }
    }

    pub fn use_archive(&mut self, archive: Arc<Archive>) {
        *self.shared.archive.lock().unwrap_or_else(PoisonError::into_inner) = Some(archive);
        self.known.clear();
        self.loading_count = 0;
    }

    pub fn begin_frame(&mut self) {
        self.frame += 1;
        let mut uploaded = 0usize;
        while uploaded < MAX_UPLOADS_PER_FRAME
            && let Ok((path, image)) = self.read.try_recv()
        {
            let slot = match image {
                Some(image) => {
                    uploaded += 1;
                    let texture = self.ctx.load_texture(path.as_str(), image, egui::TextureOptions::LINEAR);
                    Slot::Ready { texture, shown: self.frame }
                }
                None => Slot::Missing,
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
        let mut waiting = self.shared.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.extend(self.wanted.drain(..).rev());
        if waiting.len() > MOST_WAITING {
            let stale = waiting.len() - MOST_WAITING;
            for path in waiting.drain(..stale) {
                if matches!(self.known.remove(&path), Some(Slot::Loading)) {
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
            Some(Slot::Loading | Slot::Missing) => None,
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
        let mut shown: Vec<(u64, &String)> = self
            .known
            .iter()
            .filter_map(|(path, slot)| match slot {
                Slot::Ready { shown, .. } => Some((*shown, path)),
                _ => None,
            })
            .collect();
        if shown.len() <= MOST_KEPT {
            return;
        }
        shown.sort_unstable();
        let too_many = shown.len() - MOST_KEPT * 3 / 4;
        let on_screen = self.frame.saturating_sub(2);
        let old: Vec<String> =
            shown.into_iter().take(too_many).filter(|(frame, _)| *frame < on_screen).map(|(_, path)| path.clone()).collect();
        for path in old {
            self.known.remove(&path);
        }
    }
}

impl Drop for Pictures {
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::Relaxed);
        self.shared.wake.notify_all();
    }
}

fn load_pictures(shared: &Shared, read: &Sender<(String, Option<egui::ColorImage>)>, ctx: &egui::Context) {
    let mut open = dme_core::vpk::OpenFiles::default();
    let mut open_for: Option<usize> = None;
    loop {
        let path = {
            let mut waiting = shared.waiting.lock().unwrap_or_else(PoisonError::into_inner);
            loop {
                if shared.closed.load(Ordering::Relaxed) {
                    return;
                }
                if let Some(path) = waiting.pop() {
                    break path;
                }
                open.clear();
                open_for = None;
                waiting = shared.wake.wait(waiting).unwrap_or_else(PoisonError::into_inner);
            }
        };
        let archive = shared.archive.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let image = archive.and_then(|archive| {
            let ptr = Arc::as_ptr(&archive) as usize;
            if open_for != Some(ptr) {
                open = dme_core::vpk::OpenFiles::default();
                open_for = Some(ptr);
            }
            let file = archive.read_keeping_open(&path, &open).ok()??;
            std::panic::catch_unwind(|| decode_picture(&file)).ok().flatten()
        });
        if read.send((path, image)).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}

fn decode_picture(file: &[u8]) -> Option<egui::ColorImage> {
    let picture = pictures::decode(file).ok()?.fit_within(LARGEST_SIDE, LARGEST_SIDE);
    Some(egui::ColorImage::from_rgba_unmultiplied([picture.width as usize, picture.height as usize], &picture.rgba))
}
