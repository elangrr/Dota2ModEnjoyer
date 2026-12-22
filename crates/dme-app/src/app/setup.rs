use std::sync::mpsc::{self, Receiver, TryRecvError};

use dme_core::apply::EffectsFor;
use dme_core::catalog::Catalog;
use dme_core::engine::{PackageCheck, SetupCheck};
use dme_core::loadout::Loadout;
use eframe::egui::{self, RichText, Ui};

use super::{App, Banner, Job, Sheet, VERSION, actions::apply_pick, history::Trial, sheets::modal_sheet};
use crate::{status::Tone, theme, views::dim};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Files,
    Test,
    History,
}

type Report = (SetupCheck, bool);

pub(crate) struct Panel {
    tab: Tab,
    pending: Option<Receiver<Option<Report>>>,
    report: Option<Report>,
    trial: Trial,
    build: String,
    failed: bool,
}

impl Panel {
    pub fn waiting(&self) -> bool {
        self.pending.is_some()
    }

    fn scan(&mut self, app: &App) {
        let (reply, rx) = mpsc::channel();
        self.pending = None;
        self.report = None;
        self.failed = app.worker.is_none();
        if let Some(worker) = &app.worker {
            worker.send(Job::Inspect { selected: app.loadout.clone(), reply });
            self.pending = Some(rx);
        }
    }

    fn poll(&mut self) {
        let Some(rx) = self.pending.as_ref() else { return };
        match rx.try_recv() {
            Ok(result) => self.report = result,
            Err(TryRecvError::Disconnected) => self.report = None,
            Err(TryRecvError::Empty) => return,
        }
        self.pending = None;
        self.failed = self.report.is_none();
    }
}

enum Action {
    Scan,
    Rebuild,
    Test,
    Restore(Loadout),
    Rate(usize, bool),
    Copy(String),
}

impl App {
    pub(super) fn open_setup(&mut self, history: bool) {
        let mut panel = Panel {
            tab: if history { Tab::History } else { Tab::Files },
            pending: None,
            report: None,
            trial: Trial::Normal,
            build: self.game.as_ref().map_or_else(String::new, |g| g.build.clone()),
            failed: false,
        };
        if !history {
            panel.scan(self);
        }
        self.banner = None;
        self.sheet = Some(Sheet::Setup(Box::new(panel)));
    }

    pub(super) fn setup_sheet(&mut self, ctx: &egui::Context, panel: &mut Panel) -> bool {
        panel.poll();
        let facts = self.facts(ctx);
        let can_apply = facts.can_play() && self.game.is_some() && !panel.waiting();
        let mut action = None;
        let (_, close) = modal_sheet(ctx, "setup", 560.0, tr!(SetupTitle), tr!(Close), true, |ui| {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                for (tab, label) in [(Tab::Files, tr!(CheckFiles)), (Tab::Test, tr!(TestMods)), (Tab::History, tr!(RecentPicks))] {
                    if ui.selectable_label(panel.tab == tab, label).clicked() {
                        panel.tab = tab;
                        if tab == Tab::Files && !panel.waiting() {
                            action = Some(Action::Scan);
                        }
                    }
                }
            });
            ui.separator();
            let height = (ctx.content_rect().height() - 212.0).clamp(160.0, 490.0);
            egui::ScrollArea::vertical().id_salt(("setup body", panel.tab as u8)).max_height(height).auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 7.0;
                ui.add_space(2.0);
                match panel.tab {
                    Tab::Files => self.file_check(ui, panel, can_apply, &mut action),
                    Tab::Test => self.try_setup(ui, panel, can_apply, &mut action),
                    Tab::History => self.recent_selections(ui, &mut action),
                }
            });
            ui.add_space(8.0);
        });
        if close {
            return true;
        }
        match action {
            Some(Action::Scan) => panel.scan(self),
            Some(Action::Copy(text)) => self.copy(ctx, &text),
            Some(Action::Rebuild) => {
                self.prepare_game(false, true, None);
                return true;
            }
            Some(Action::Test) => {
                self.prepare_game(true, false, Some(panel.trial));
                return true;
            }
            Some(Action::Rate(index, worked)) => {
                self.history.tests[index].worked = Some(worked);
                self.history.persist(&self.data_dir);
            }
            Some(Action::Restore(saved)) => {
                self.restore_selection(saved);
                return true;
            }
            None => {}
        }
        false
    }

    fn file_check(&self, ui: &mut Ui, panel: &Panel, can_apply: bool, action: &mut Option<Action>) {
        if panel.waiting() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(tr!(ScanBusy));
            });
            return;
        }
        if let Some((check, presets_ok)) = &panel.report {
            let saves = check.picks_ok && *presets_ok;
            let (package_ok, package) = match check.package {
                PackageCheck::Verified => (true, tr!(ModGood)),
                PackageCheck::Off => (true, tr!(ModOff)),
                PackageCheck::Repair => (false, tr!(ModBad)),
                PackageCheck::Outdated => (false, tr!(ModStale)),
                PackageCheck::Configuration => (false, tr!(ModConfig)),
            };
            check_row(ui, tr!(BaseFiles), check.archive_ok, if check.archive_ok { tr!(BaseGood) } else { tr!(BaseBad) });
            check_row(ui, tr!(ModFiles), package_ok, package);
            check_row(ui, tr!(SavesLabel), saves, if saves { tr!(SavesGood) } else { tr!(SavesBad) });
            if check.installed_matches == Some(false) || check.installed_guides == Some(!self.settings.shop_builds) {
                ui.label(RichText::new(tr!(SelectionDiffers)).color(theme::warn()).small());
            }
            ui.label(dim(tr!(SetupHint)).small());
            ui.horizontal_wrapped(|ui| {
                let enabled = can_apply && check.archive_ok && saves && check.package != PackageCheck::Configuration
                    && (!self.loadout.is_empty() || self.current_shop_builds().is_some());
                if ui.add_enabled(enabled, egui::Button::new(tr!(ForceBuild))).on_hover_text(tr!(RebuildHelp)).clicked() {
                    *action = Some(Action::Rebuild);
                }
                if ui.button(tr!(ScanAgain)).clicked() {
                    *action = Some(Action::Scan);
                }
            });
            ui.collapsing(tr!(TipLink), |ui| { ui.label(tr!(Tip)); });
            ui.collapsing(tr!(SetupPreview), |ui| {
                let report = report_text(check, *presets_ok, &self.loadout, self.settings.shop_builds);
                ui.label(dim(tr!(SetupLocal)).small());
                ui.label(RichText::new(&report).monospace().small());
                if ui.button(tr!(CopyDetails)).clicked() {
                    *action = Some(Action::Copy(report));
                }
            });
        } else if panel.failed {
            ui.label(tr!(ScanError));
            if ui.button(tr!(TryAgain)).clicked() {
                *action = Some(Action::Scan);
            }
        }
    }

    fn try_setup(&self, ui: &mut Ui, panel: &mut Panel, can_apply: bool, action: &mut Option<Action>) {
        ui.label(dim(tr!(TestHint)));
        let heroes = self.loadout.picks().iter().filter(|p| p.hero.is_some()).count();
        let has_heroes = heroes > 0;
        let has_world = self.loadout.len() > heroes;
        let modes = [(Trial::Normal, true), (Trial::NoWorld, has_world), (Trial::NoHeroes, has_heroes), (Trial::NoGuides, self.settings.shop_builds)];
        ui.horizontal_wrapped(|ui| {
            for (mode, enabled) in modes {
                if ui.add_enabled(enabled, egui::Button::selectable(panel.trial == mode, trial_name(mode))).clicked() {
                    panel.trial = mode;
                }
            }
        });
        if panel.trial == Trial::NoHeroes && self.loadout.effects_for().is_usual() && has_world {
            ui.label(dim(tr!(TrialScope)).small());
        }
        let available = modes.iter().any(|(mode, enabled)| *mode == panel.trial && *enabled);
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(can_apply && available, super::primary(tr!(TestStart))).clicked() {
                *action = Some(Action::Test);
            }
            if !can_apply {
                ui.label(dim(tr!(TestDisabled)).small());
            } else {
                let count = match panel.trial {
                    Trial::Normal => 0,
                    Trial::NoWorld => heroes,
                    Trial::NoHeroes => self.loadout.len() - heroes,
                    Trial::NoGuides => self.loadout.len(),
                };
                ui.label(dim(tr!(TestCount, build = panel.build, count)).small());
            }
        });
        if self.history.unavailable {
            ui.label(tr!(RecentBad));
        }
        if !self.history.tests.is_empty() {
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.strong(tr!(TestRecent));
                ui.label(dim(tr!(TestTell)).small());
            });
            for (i, run) in self.history.tests.iter().enumerate() {
                ui.push_id(i, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(trial_name(run.mode));
                        ui.label(dim(tr!(TestCount, build = run.build, count = run.selection.len())).small());
                        for (worked, label) in [(true, tr!(TestWorked)), (false, tr!(TestCrashed))] {
                            if ui.selectable_label(run.worked == Some(worked), label).clicked() {
                                *action = Some(Action::Rate(i, worked));
                            }
                        }
                    });
                });
            }
        }
    }

    fn recent_selections(&self, ui: &mut Ui, action: &mut Option<Action>) {
        let Some(catalog) = &self.catalog else { return };
        if self.history.unavailable {
            ui.label(tr!(RecentBad));
        }
        ui.label(dim(tr!(RecentNote)));
        if let Some(saved) = &self.history.last_applied {
            ui.strong(tr!(PreviousApplied));
            self.selection_row(ui, catalog, saved, action);
        }
        for run in self.history.tests.iter().filter(|run| run.worked == Some(true) && !run.selection.is_empty()).take(1) {
            ui.strong(format!("{} · {}", tr!(TestWorked), trial_name(run.mode)));
            self.selection_row(ui, catalog, &run.selection, action);
        }
        ui.strong(tr!(PastSelections));
        if self.history.recent.is_empty() {
            ui.label(dim(tr!(NoRecent)));
        }
        for saved in &self.history.recent {
            self.selection_row(ui, catalog, saved, action);
        }
    }

    fn selection_row(&self, ui: &mut Ui, catalog: &Catalog, saved: &Loadout, action: &mut Option<Action>) {
        let names = saved.picks().iter().map(|p| {
            let label = catalog.entry(p).map_or_else(|| p.place(), |e| e.name.clone());
            if p.style != 0 { format!("{label} ({})", p.style) } else { label }
        }).collect::<Vec<_>>();
        let current = saved == &self.loadout;
        ui.horizontal(|ui| {
            let label = if current { tr!(SameSelection) } else { tr!(UseSelection) };
            if ui.add_enabled(!current, egui::Button::new(label)).clicked() {
                *action = Some(Action::Restore(saved.clone()));
            }
            ui.label(dim(tr!(PickCount, count = saved.len())).small());
            ui.add(egui::Label::new(names.join(" · ")).truncate()).on_hover_text(names.join("\n"));
        });
    }

    fn restore_selection(&mut self, saved: Loadout) {
        let Some(catalog) = self.catalog.as_ref() else { return };
        let before = self.loadout.clone();
        let mut next = Loadout::default();
        next.set_effects_for(saved.effects_for().clone());
        let mut gone = 0;
        for pick in saved.picks() {
            if let Some(pick) = catalog.settled(pick) {
                apply_pick(&mut next, catalog, pick);
            } else {
                gone += 1;
            }
        }
        if next.is_empty() {
            self.banner = Some(Banner::new(Tone::Warn, tr!(RecentGone)));
            return;
        }
        let count = next.len();
        self.loadout = next;
        if self.save_picks() {
            self.saved = self.loadout.clone();
            self.banner = Some(Banner::with_undo(tr!(RecentBack, count, gone), before));
        } else {
            self.loadout = before;
        }
    }
}

fn trial_name(mode: Trial) -> &'static str {
    match mode {
        Trial::Normal => tr!(TestNormal),
        Trial::NoWorld => tr!(TestNoWorld),
        Trial::NoHeroes => tr!(TestNoHeroes),
        Trial::NoGuides => tr!(TestNoGuides),
    }
}

fn check_row(ui: &mut Ui, label: &str, ok: bool, result: &str) {
    egui::Frame::new().fill(theme::card()).corner_radius(8).inner_margin(9).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let color = if ok { theme::good() } else { theme::warn() };
            let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
            ui.painter().circle_filled(rect.center(), 4.0, color);
            ui.add_sized([137.0, 22.0], egui::Label::new(RichText::new(label).strong()).halign(egui::Align::LEFT));
            ui.label(dim(result).small());
        });
    });
}

fn report_text(check: &SetupCheck, presets: bool, selected: &Loadout, guides: bool) -> String {
    let scope = match selected.effects_for() {
        EffectsFor::Every => "every hero".to_string(),
        EffectsFor::Picked => "heroes with picks".to_string(),
        EffectsFor::These(ids) => format!("{} chosen heroes", ids.len()),
    };
    let build = check.build.as_deref().filter(|s| s.bytes().all(|b| b.is_ascii_digit())).unwrap_or("unknown");
    let answer = |value| match value {
        Some(true) => "yes",
        Some(false) => "no",
        None => "unknown",
    };
    let mut report = format!(
        "DME {VERSION} / Dota {build}\nArchive and item checksums OK = {}\nPackage = {:?}\n\
         Saved picks match = {} / Presets readable = {presets}\nInstalled picks match = {}\n\
         Guides selected = {guides} / Installed = {}\nEffects = {scope}\nSelected IDs (item:style+effect)",
        check.archive_ok, check.package, check.picks_ok, answer(check.installed_matches), answer(check.installed_guides)
    );
    for p in selected.picks() {
        let id = if !p.item.is_empty() && p.item.bytes().all(|b| b.is_ascii_digit()) {
            &p.item
        } else if let Some(trail) = dme_core::trails::kind(&p.item) {
            trail.id
        } else if let Some(tree) = dme_core::trees::kind(&p.item) {
            tree.id
        } else {
            continue;
        };
        report.push_str(&format!(" {id}:{}", p.style));
        if let Some(effect) = p.effect {
            report.push_str(&format!("+{effect}"));
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use dme_core::apply::Pick;

    #[test]
    fn report_only_includes_recognized_ids_and_numeric_builds() {
        let check = SetupCheck {
            archive_ok: true, package: PackageCheck::Repair, picks_ok: false,
            installed_matches: None, installed_guides: None, build: Some("private/path".into()),
        };
        let mut item = Pick::hero("PrivateName", "weapon", "123").styled(2);
        item.effect = Some(42);
        let selected = Loadout::from_picks([
            item, Pick::world("trail", "ethereal_flame"), Pick::world("ward", "PrivateName"),
        ]);
        let report = report_text(&check, true, &selected, false);
        assert!(report.contains("123:2+42") && report.contains("ethereal_flame:0"));
        assert!(report.contains("Repair") && report.contains("Dota unknown"));
        assert!(!report.to_lowercase().contains("private"));
    }
}
