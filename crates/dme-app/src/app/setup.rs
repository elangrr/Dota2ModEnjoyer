use std::sync::mpsc::{self, Receiver, TryRecvError};

use dme_core::apply::EffectsFor;
use dme_core::catalog::Catalog;
use dme_core::engine::{PackageCheck, SetupCheck};
use dme_core::loadout::Loadout;
use eframe::egui::{self, CornerRadius, RichText, Stroke, Ui};

use super::history::compare::{self, Diagnosis, GuidesDiff, NarrowKind, NextStep, Outcome, RunDiff};
use super::history::{Run, Trial};
use super::{App, Banner, Job, Sheet, VERSION, actions::settled_picks, sheets::modal_sheet};
use crate::presets::settled_scope;
use crate::{status::Tone, theme, views::dim};

const DIFF_PREVIEW_LIMIT: usize = 8;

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
    compare_crash: Option<u32>,
    show_all_diffs: bool,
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
    SelectTrial(Trial),
    OpenFiles,
    Restore(Loadout),
    Rate(u32, Option<bool>),
    InspectCrash(u32),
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
            compare_crash: None,
            show_all_diffs: false,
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
        let width = (ctx.content_rect().width() - 100.0).clamp(320.0, 660.0);
        let close = modal_sheet(ctx, "setup", width, tr!(SetupTitle), tr!(Close), true, |ui| {
            ui.add_space(4.0);
            let tabs = [Tab::Files, Tab::Test, Tab::History];
            let names = [tr!(CheckFiles), tr!(TestMods), tr!(RecentPicks)];
            if let Some(i) = crate::views::widgets::halves(ui, "setup sections", 36.0, names, None, panel.tab as usize) {
                panel.tab = tabs[i];
                if panel.tab == Tab::Files && !panel.waiting() {
                    action = Some(Action::Scan);
                }
            }
            ui.add_space(4.0);
            let height = (ctx.content_rect().height() - 236.0).clamp(160.0, 490.0);
            egui::ScrollArea::vertical().id_salt(("setup body", panel.tab as u8)).max_height(height).auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 7.0;
                ui.add_space(2.0);
                match panel.tab {
                    Tab::Files => self.file_check(ui, panel, can_apply, &mut action),
                    Tab::Test => self.try_setup(ui, panel, can_apply, &mut action),
                    Tab::History => self.recent_selections(ui, panel, &mut action),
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
            Some(Action::SelectTrial(mode)) => {
                panel.trial = mode;
                panel.tab = Tab::Test;
            }
            Some(Action::OpenFiles) => {
                panel.tab = Tab::Files;
                if !panel.waiting() {
                    panel.scan(self);
                }
            }
            Some(Action::Rate(number, worked)) => {
                self.history.rate(&self.data_dir, number, worked);
                if worked == Some(false) {
                    panel.compare_crash = Some(number);
                    panel.show_all_diffs = false;
                } else if panel.compare_crash == Some(number) {
                    panel.compare_crash = None;
                    panel.show_all_diffs = false;
                }
            }
            Some(Action::InspectCrash(number)) => {
                panel.compare_crash = Some(number);
                panel.show_all_diffs = false;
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
        let has_world = self.loadout.len() > heroes;
        let modes = [Trial::Normal, Trial::NoWorld, Trial::NoHeroes, Trial::NoGuides];
        ui.horizontal_wrapped(|ui| {
            for mode in modes {
                let enabled = compare::trial_enabled(mode, &self.loadout, self.settings.shop_builds);
                if ui.add_enabled(enabled, egui::Button::selectable(panel.trial == mode, trial_name(mode))).clicked() {
                    panel.trial = mode;
                }
            }
        });
        if panel.trial == Trial::NoHeroes && self.loadout.effects_for().is_usual() && has_world {
            ui.label(dim(tr!(TrialScope)).small());
        }
        let available = compare::trial_enabled(panel.trial, &self.loadout, self.settings.shop_builds);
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
        let runs = self.history.runs();
        if let Some(diagnosis) = compare::diagnose(&runs, panel.compare_crash) {
            ui.separator();
            self.crash_card(ui, panel, &diagnosis, action);
        }
        if !runs.is_empty() {
            ui.separator();
            self.runs_list(ui, &runs, panel.compare_crash, false, action);
        }
    }

    fn recent_selections(&self, ui: &mut Ui, panel: &mut Panel, action: &mut Option<Action>) {
        if self.history.unavailable {
            ui.label(tr!(RecentBad));
        }
        let runs = self.history.runs();
        if let Some(diagnosis) = compare::diagnose(&runs, panel.compare_crash) {
            self.crash_card(ui, panel, &diagnosis, action);
            ui.separator();
        }
        if !runs.is_empty() {
            self.runs_list(ui, &runs, panel.compare_crash, self.catalog.is_some(), action);
            ui.separator();
        }
        let Some(catalog) = &self.catalog else { return };
        ui.label(dim(tr!(RecentNote)));
        if let Some(saved) = &self.history.last_applied {
            ui.strong(tr!(PreviousApplied));
            self.selection_row(ui, catalog, saved, action);
        }
        if let Some(run) = runs.iter().find(|run| run.worked == Some(true) && !run.selection.is_empty()) {
            ui.strong(format!("{} · {}", tr!(RunLatestWorked), run_name(run)));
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

    fn runs_list(&self, ui: &mut Ui, runs: &[&Run], selected_crash: Option<u32>, allow_restore: bool, action: &mut Option<Action>) {
        let catalog = self.catalog.as_deref();
        let crash_count = runs.iter().filter(|r| r.worked == Some(false)).count();
        let active_crash = selected_crash
            .filter(|&num| runs.iter().any(|r| r.number == num && r.worked == Some(false)))
            .or_else(|| runs.iter().find(|r| r.worked == Some(false)).map(|r| r.number));
        ui.horizontal_wrapped(|ui| {
            ui.label(theme::title(tr!(RunRecent), 16.0));
            ui.label(dim(tr!(TestTell)).small());
        });
        for run in runs {
            ui.push_id(run.number, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let meta = run_meta(run);
                    let tip = (!run.selection.is_empty()).then(|| run_picks_tooltip(catalog, run));
                    let name_resp = ui.label(RichText::new(run_name(run)).strong());
                    let meta_resp = ui.label(dim(&meta).small());
                    if let Some(tip) = tip {
                        name_resp.on_hover_text(&tip);
                        meta_resp.on_hover_text(tip);
                    }
                    if run.applied_only {
                        ui.label(RichText::new(tr!(RunAppliedOnly)).color(theme::warn()).small())
                            .on_hover_text(tr!(RunAppliedOnlyHint));
                    }
                    let hint = if run.applied_only { tr!(RunAppliedOnlyHint) } else { tr!(RunMarkHint) };
                    for (worked, label, active_color) in [
                        (true, tr!(TestWorked), theme::good()),
                        (false, tr!(TestCrashed), theme::bad()),
                    ] {
                        let on = run.worked == Some(worked);
                        let button = if on {
                            egui::Button::new(RichText::new(label).color(active_color).strong())
                                .selected(true)
                                .fill(active_color.gamma_multiply(0.10))
                                .stroke(Stroke::new(1.0, active_color))
                        } else {
                            egui::Button::new(dim(label))
                        };
                        if ui.add(button).on_hover_text(hint).clicked() {
                            let next = (!on).then_some(worked);
                            *action = Some(Action::Rate(run.number, next));
                        }
                    }
                    if crash_count > 1 && run.worked == Some(false) {
                        let inspecting = active_crash == Some(run.number);
                        let label = if inspecting { tr!(RunComparing) } else { tr!(RunInspect) };
                        if ui.selectable_label(inspecting, RichText::new(label).small()).clicked() {
                            *action = Some(Action::InspectCrash(run.number));
                        }
                    }
                    if allow_restore && !run.selection.is_empty() {
                        let current = run.selection == self.loadout;
                        let label = if current { tr!(SameSelection) } else { tr!(UseSelection) };
                        if ui.add_enabled(!current, egui::Button::new(RichText::new(label).small())).clicked() {
                            *action = Some(Action::Restore(run.selection.clone()));
                        }
                    }
                });
            });
        }
    }

    fn crash_card(&self, ui: &mut Ui, panel: &mut Panel, diagnosis: &Diagnosis<'_>, action: &mut Option<Action>) {
        let catalog = self.catalog.as_deref();
        let border = match &diagnosis.outcome {
            Outcome::NoMods => theme::warn(),
            Outcome::Compared { normal_also_crashed: true, .. }
            | Outcome::SameSetup { normal_also_crashed: true, .. }
            | Outcome::NoWorkingRun { normal_also_crashed: true, .. } => theme::warn(),
            _ => theme::line(),
        };
        egui::Frame::new()
            .fill(theme::card())
            .stroke(Stroke::new(1.0, border))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width().max(0.0));
                ui.spacing_mut().item_spacing.y = 5.0;
                ui.label(theme::title(tr!(DiagTitle), 17.0));
                ui.label(dim(tr!(DiagDisclaimer)).small());

                match &diagnosis.outcome {
                    Outcome::NoMods => {
                        ui.label(RichText::new(tr!(DiagNoMods)).color(theme::warn()));
                    }
                    Outcome::NoBuild => {
                        ui.label(RichText::new(tr!(DiagNoBuild)).color(theme::warn()));
                    }
                    Outcome::NoWorkingRun { other_build_worked, normal_also_crashed } => {
                        if *normal_also_crashed {
                            ui.label(RichText::new(tr!(DiagNormalAlsoCrashed, build = diagnosis.crashed.build)).color(theme::warn()));
                        }
                        ui.label(tr!(DiagNoComparison, build = diagnosis.crashed.build));
                        if *other_build_worked {
                            ui.label(dim(tr!(DiagOtherBuildsIgnored)).small());
                        }
                    }
                    Outcome::SameSetup { worked, guides_unknown, app_unknown, normal_also_crashed } => {
                        ui.label(dim(tr!(DiagPair, build = diagnosis.crashed.build, crashed = run_name(diagnosis.crashed), worked = run_name(worked))).small());
                        if *normal_also_crashed {
                            ui.label(RichText::new(tr!(DiagNormalAlsoCrashed, build = diagnosis.crashed.build)).color(theme::warn()));
                        }
                        ui.label(RichText::new(tr!(DiagSameSetup, build = diagnosis.crashed.build)).color(theme::warn()));
                        ui.label(dim(tr!(DiagSameSetupHint)).small());
                        if *guides_unknown {
                            ui.label(dim(tr!(DiagGuidesUnknown)).small());
                        }
                        if *app_unknown {
                            ui.label(dim(tr!(DiagAppUnknown)).small());
                        }
                    }
                    Outcome::Compared { worked, diff, normal_also_crashed } => {
                        ui.label(dim(tr!(DiagPair, build = diagnosis.crashed.build, crashed = run_name(diagnosis.crashed), worked = run_name(worked))).small());
                        if *normal_also_crashed {
                            ui.label(RichText::new(tr!(DiagNormalAlsoCrashed, build = diagnosis.crashed.build)).color(theme::warn()));
                        }
                        diff_list(ui, catalog, diff, &mut panel.show_all_diffs);
                    }
                }

                ui.add_space(2.0);
                ui.label(RichText::new(tr!(DiagNextTitle)).color(theme::accent_text()).strong().small());
                ui.label(next_step_text(catalog, diagnosis));

                let worked_run = match &diagnosis.outcome {
                    Outcome::Compared { worked, .. } | Outcome::SameSetup { worked, .. } => Some(*worked),
                    _ => None,
                };
                self.next_step_actions(ui, panel, diagnosis, worked_run, action);
            });
    }

    fn next_step_actions(
        &self,
        ui: &mut Ui,
        panel: &Panel,
        diagnosis: &Diagnosis<'_>,
        worked_run: Option<&Run>,
        action: &mut Option<Action>,
    ) {
        let mut unavailable_note = false;
        ui.horizontal_wrapped(|ui| {
            match &diagnosis.next {
                NextStep::CheckFiles => {
                    if ui.button(tr!(DiagActionFiles)).clicked() {
                        *action = Some(Action::OpenFiles);
                    }
                }
                NextStep::RunTrial(mode) => {
                    let enabled = compare::trial_enabled(*mode, &self.loadout, self.settings.shop_builds);
                    let already_selected = panel.tab == Tab::Test && panel.trial == *mode;
                    let label = tr!(DiagActionTrial, trial = trial_name(*mode));
                    if !already_selected
                        && ui.add_enabled(enabled, egui::Button::new(label)).clicked()
                    {
                        *action = Some(Action::SelectTrial(*mode));
                    }
                    if !enabled {
                        unavailable_note = true;
                    }
                }
                NextStep::DisableGuides => {
                    let enabled = compare::trial_enabled(Trial::NoGuides, &self.loadout, self.settings.shop_builds);
                    let already_selected = panel.tab == Tab::Test && panel.trial == Trial::NoGuides;
                    if enabled && !already_selected && ui.button(tr!(DiagActionTrial, trial = trial_name(Trial::NoGuides))).clicked() {
                        *action = Some(Action::SelectTrial(Trial::NoGuides));
                    }
                }
                NextStep::CheckIntermittent => {
                    if ui.button(tr!(DiagActionFiles)).clicked() {
                        *action = Some(Action::OpenFiles);
                    }
                }
                NextStep::RevertScope | NextStep::RetestSinglePick(_) | NextStep::NarrowPicks { .. } => {}
            }
            if let Some(worked) = worked_run
                && self.catalog.is_some()
                && !worked.selection.is_empty()
            {
                let current = worked.selection == self.loadout;
                if ui.add_enabled(!current, egui::Button::new(tr!(DiagActionUseWorking))).clicked() {
                    *action = Some(Action::Restore(worked.selection.clone()));
                }
            }
        });
        if unavailable_note {
            ui.label(dim(tr!(DiagTrialUnavailable)).small());
        }
    }

    fn selection_row(&self, ui: &mut Ui, catalog: &Catalog, saved: &Loadout, action: &mut Option<Action>) {
        let names = saved.picks().iter().map(|p| compare::pick_label(Some(catalog), p)).collect::<Vec<_>>();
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
        let (before, saved_before) = (self.loadout.clone(), self.saved.clone());
        let scope = settled_scope(catalog, saved.effects_for()).0;
        let (next, gone) = settled_picks(catalog, saved.picks(), &scope);
        if next.is_empty() {
            self.banner = Some(Banner::new(Tone::Warn, tr!(RecentGone)));
            return;
        }
        let count = next.len();
        self.loadout = next;
        if self.save_picks() {
            let text = if gone == 0 { tr!(RecentBack, count) } else { tr!(RecentBackWithout, count, gone) };
            self.banner = Some(Banner::with_undo(text, before));
        } else {
            (self.loadout, self.saved) = (before, saved_before);
        }
    }
}

fn diff_list(ui: &mut Ui, catalog: Option<&Catalog>, diff: &RunDiff, show_all: &mut bool) {
    let mut shown = 0usize;
    let total_picks = diff.only_in_crashed.len() + diff.changed.len() + diff.only_in_worked.len();
    let limit = if *show_all { usize::MAX } else { DIFF_PREVIEW_LIMIT };

    let mut emit_group = |ui: &mut Ui, heading: &str, lines: Vec<String>| {
        if lines.is_empty() || shown >= limit {
            return;
        }
        ui.label(RichText::new(heading).strong().small());
        for text in lines {
            if shown >= limit {
                break;
            }
            shown += 1;
            ui.add(egui::Label::new(RichText::new(format!("• {text}")).small()).wrap());
        }
    };

    emit_group(
        ui,
        tr!(DiagDiffCrashedOnly),
        diff.only_in_crashed.iter().map(|p| compare::pick_label(catalog, p)).collect(),
    );
    emit_group(
        ui,
        tr!(DiagDiffChanged),
        diff.changed
            .iter()
            .map(|(c, w)| {
                let place = compare::pick_place_only(catalog, c);
                let pair = tr!(
                    DiagDiffChangedPair,
                    crashed = compare::pick_value_only(catalog, c),
                    worked = compare::pick_value_only(catalog, w),
                );
                tr!(Piece, slot = place, item = pair)
            })
            .collect(),
    );
    emit_group(
        ui,
        tr!(DiagDiffWorkedOnly),
        diff.only_in_worked.iter().map(|p| compare::pick_label(catalog, p)).collect(),
    );

    if total_picks > DIFF_PREVIEW_LIMIT {
        let button_label = if *show_all {
            tr!(DiagLessItems).to_string()
        } else {
            tr!(DiagMoreItems, count = total_picks - shown)
        };
        if ui.small_button(button_label).clicked() {
            *show_all = !*show_all;
        }
    }

    if let Some(scope) = &diff.scope {
        ui.add(
            egui::Label::new(
                RichText::new(tr!(
                    DiagDiffScope,
                    crashed = compare::scope_label(catalog, &scope.crashed),
                    worked = compare::scope_label(catalog, &scope.worked),
                ))
                .small(),
            )
            .wrap(),
        );
    }
    match diff.guides {
        Some(GuidesDiff::OnInCrashed) => {
            ui.add(egui::Label::new(RichText::new(tr!(DiagDiffGuidesOn)).small()).wrap());
        }
        Some(GuidesDiff::OffInCrashed) => {
            ui.add(egui::Label::new(RichText::new(tr!(DiagDiffGuidesOff)).small()).wrap());
        }
        None => {}
    }
    if let Some((c_app, w_app)) = &diff.app {
        ui.add(egui::Label::new(RichText::new(tr!(DiagDiffApp, crashed = c_app, worked = w_app)).small()).wrap());
    }
    if diff.guides_unknown {
        ui.label(dim(tr!(DiagGuidesUnknown)).small());
    }
    if diff.app_unknown {
        ui.label(dim(tr!(DiagAppUnknown)).small());
    }
}

fn next_step_text(catalog: Option<&Catalog>, diagnosis: &Diagnosis<'_>) -> String {
    match &diagnosis.next {
        NextStep::CheckFiles => tr!(DiagNextFiles).to_string(),
        NextStep::RunTrial(Trial::Normal) => {
            let build = if diagnosis.crashed.build.is_empty() { tr!(RunUnknownBuild) } else { diagnosis.crashed.build.as_str() };
            tr!(DiagNextNormal, build)
        }
        NextStep::RunTrial(mode) => tr!(DiagNextTrial, trial = trial_name(*mode)),
        NextStep::DisableGuides => tr!(DiagNextGuides).to_string(),
        NextStep::RevertScope => tr!(DiagNextScope).to_string(),
        NextStep::RetestSinglePick(pick) => tr!(DiagNextSinglePick, pick = compare::pick_label(catalog, pick)),
        NextStep::NarrowPicks { kind: NarrowKind::Heroes, count } => tr!(DiagNextNarrowHeroes, count),
        NextStep::NarrowPicks { kind: NarrowKind::World, count } => tr!(DiagNextNarrowWorld, count),
        NextStep::NarrowPicks { kind: NarrowKind::Mixed, count } => tr!(DiagNextNarrowMixed, count),
        NextStep::CheckIntermittent => tr!(DiagNextIntermittent).to_string(),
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

fn run_name(run: &Run) -> &'static str {
    match run.mode {
        Some(mode) => trial_name(mode),
        None => tr!(RunPlay),
    }
}

fn run_meta(run: &Run) -> String {
    let base = if run.build.is_empty() {
        format!("{} · {}", tr!(RunUnknownBuild), tr!(PickCount, count = run.selection.len()))
    } else {
        tr!(TestCount, build = run.build, count = run.selection.len())
    };
    if run.guides() == Some(true) {
        format!("{base} · {}", tr!(RunWithGuides))
    } else {
        base
    }
}

fn run_picks_tooltip(catalog: Option<&Catalog>, run: &Run) -> String {
    const LIMIT: usize = 8;
    let mut lines: Vec<String> = run.selection.picks().iter().take(LIMIT).map(|p| compare::pick_label(catalog, p)).collect();
    if run.selection.len() > LIMIT {
        lines.push(format!("+{}", run.selection.len() - LIMIT));
    }
    lines.join("\n")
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
    use crate::app::chrome::headless::{drawn, frame_in};
    use dme_core::apply::{HERO_EFFECT_SLOT, Pick};
    use dme_core::catalog::{Effect, Entry, Hero, Slot};

    #[test]
    fn items_left_out_of_a_restored_selection_are_named_only_where_there_are_some() {
        const AXE: &str = "npc_dota_hero_axe";
        let dir = tempfile::tempdir().unwrap();
        let mut app = crate::app::chrome::headless::app(&egui::Context::default(), dir.path(), Default::default());
        let axe = Hero { id: AXE.to_string(), name: "Axe".to_string(), aliases: Vec::new(), attribute: None, picture: None, sets: Vec::new(), slots: Vec::new() };
        let glow = Effect { id: 1, name: "Glow".to_string(), for_couriers: false, colorable: false, default_color: None };
        app.catalog = Some(std::sync::Arc::new(Catalog { plain_heroes: vec![axe], hero_effects: vec![glow].into(), ..Catalog::default() }));
        let mut restored = |picks: &[Pick]| {
            app.restore_selection(Loadout::from_picks(picks.iter().cloned()));
            app.banner.take().unwrap().text
        };
        let there = Pick::hero(AXE, HERO_EFFECT_SLOT, "1");
        assert_eq!(restored(std::slice::from_ref(&there)), "Restored 1 pick.");
        assert_eq!(restored(&[there.clone(), Pick::hero(AXE, "weapon", "404")]), "Restored 1 pick. Skipped 1 unavailable item.");
        assert_eq!(restored(&[there, Pick::hero(AXE, "weapon", "404"), Pick::world("ward", "404")]), "Restored 1 pick. Skipped 2 unavailable items.");
    }

    #[test]
    fn a_restored_selection_that_cannot_be_saved_leaves_the_picks_and_the_next_change_as_they_were() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = crate::app::chrome::headless::app(&egui::Context::default(), dir.path(), Default::default());
        let bane = Hero { id: "npc_dota_hero_bane".to_string(), name: "Bane".to_string(), aliases: Vec::new(), attribute: None, picture: None, sets: Vec::new(), slots: Vec::new() };
        let glow = Effect { id: 1, name: "Glow".to_string(), for_couriers: false, colorable: false, default_color: None };
        app.catalog = Some(std::sync::Arc::new(Catalog { plain_heroes: vec![bane], hero_effects: vec![glow].into(), ..Catalog::default() }));
        app.loadout = Loadout::from_picks([Pick::world("ward", "1"), Pick::world("courier", "2")]);
        app.picks_were_changed();
        let before = app.loadout.clone();

        let file = app.engine.as_ref().unwrap().loadout_file();
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        app.restore_selection(Loadout::from_picks([Pick::hero("npc_dota_hero_bane", HERO_EFFECT_SLOT, "1")]));
        assert_eq!((&app.loadout, &app.saved), (&before, &before));
        assert!(app.banner.take().is_some_and(|banner| banner.tone == Tone::Warn && banner.undo.is_none()));

        std::fs::remove_dir(&file).unwrap();
        app.loadout.clear_all();
        app.picks_were_changed();
        assert_eq!(app.banner.and_then(|banner| banner.undo), Some(before), "both picks were taken off");
    }

    #[test]
    fn a_change_that_cannot_be_saved_is_still_what_the_next_change_is_told_from() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = crate::app::chrome::headless::app(&egui::Context::default(), dir.path(), Default::default());
        let file = app.engine.as_ref().unwrap().loadout_file();
        std::fs::create_dir_all(&file).unwrap();
        app.loadout = Loadout::from_picks([Pick::world("ward", "1"), Pick::world("courier", "2")]);
        app.picks_were_changed();
        let before = app.loadout.clone();
        assert!(app.banner.take().is_some_and(|banner| banner.tone == Tone::Warn && banner.undo.is_none()), "the save failed");

        std::fs::remove_dir(&file).unwrap();
        app.loadout.clear_all();
        app.picks_were_changed();
        assert_eq!(app.banner.and_then(|banner| banner.undo), Some(before), "both picks were taken off");
    }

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

    #[test]
    fn setup_diagnostics_ui_marks_runs_shows_diff_and_fits_narrow_window() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut app = crate::app::chrome::headless::app(&ctx, dir.path(), Default::default());
        let entry = |id: &str, name: &str| Entry {
            id: id.into(), name: name.into(), picture: None, styles: vec![], rarity: None, worn_in: None, persona: None, gaps: vec![],
        };
        let weapon = Slot { id: "weapon".into(), name: "Weapon".into(), default: entry("0", "Def"), items: vec![entry("10", "Blood Chaser")], effects: Default::default(), shared_with: vec![] };
        let ward = Slot { id: "ward".into(), name: "Ward".into(), default: entry("0", "Def"), items: vec![entry("20", "Sky Ward")], effects: Default::default(), shared_with: vec![] };
        let axe = Hero { id: "npc_dota_hero_axe".into(), name: "Axe".into(), aliases: vec![], attribute: None, picture: None, sets: vec![], slots: vec![weapon] };
        let mut catalog = Catalog { heroes: vec![axe], world: vec![ward], ..Catalog::default() };
        catalog.rebuild_indexes();
        app.catalog = Some(std::sync::Arc::new(catalog));

        let both = Loadout::from_picks([Pick::hero("npc_dota_hero_axe", "weapon", "10"), Pick::world("ward", "20")]);
        let hero_only = Loadout::from_picks([Pick::hero("npc_dota_hero_axe", "weapon", "10")]);
        app.loadout = both.clone();
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        app.history.begin(hero_only, Some(Trial::NoWorld), "7052".into(), false);
        app.history.success(&data, true);
        let ok_num = app.history.tests[0].number;
        app.history.rate(&data, ok_num, Some(true));
        app.history.begin(both, None, "7052".into(), false);
        app.history.success(&data, false);
        assert!(app.history.plays[0].applied_only);

        let mut panel = Panel {
            tab: Tab::History,
            pending: None,
            report: None,
            trial: Trial::Normal,
            build: "7052".into(),
            failed: false,
            compare_crash: None,
            show_all_diffs: false,
        };
        let size = egui::vec2(760.0, 560.0);
        frame_in(&ctx, size, 0.0, vec![], |ui| { app.setup_sheet(ui.ctx(), &mut panel); });
        let out = frame_in(&ctx, size, 0.05, vec![], |ui| { app.setup_sheet(ui.ctx(), &mut panel); });
        assert!(drawn(&out, tr!(RunPlay)).is_some(), "regular play shown");
        assert!(drawn(&out, tr!(RunAppliedOnly)).is_some(), "applied-only labeled");

        let pos = drawn(&out, tr!(TestCrashed)).expect("Crashed button visible");
        let btn = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame_in(&ctx, size, 0.1, vec![egui::Event::PointerMoved(pos), btn(true)], |ui| { app.setup_sheet(ui.ctx(), &mut panel); });
        frame_in(&ctx, size, 0.2, vec![btn(false)], |ui| { app.setup_sheet(ui.ctx(), &mut panel); });
        assert_eq!(app.history.plays[0].worked, Some(false));

        let after = frame_in(&ctx, size, 0.3, vec![], |ui| { app.setup_sheet(ui.ctx(), &mut panel); });
        assert!(drawn(&after, tr!(DiagTitle)).is_some(), "comparison card appears");
        assert!(drawn(&after, tr!(DiagActionUseWorking)).is_some(), "working restore offered");
        assert!(after.shapes.iter().all(|s| s.clip_rect.right() <= size.x + 1.0));

        let pos2 = drawn(&after, tr!(TestCrashed)).expect("Crashed toggle still visible");
        let btn2 = |pressed| egui::Event::PointerButton { pos: pos2, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame_in(&ctx, size, 0.4, vec![egui::Event::PointerMoved(pos2), btn2(true)], |ui| { app.setup_sheet(ui.ctx(), &mut panel); });
        frame_in(&ctx, size, 0.5, vec![btn2(false)], |ui| { app.setup_sheet(ui.ctx(), &mut panel); });
        assert_eq!(app.history.plays[0].worked, None, "second click clears mark");
    }
}
