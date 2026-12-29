use dme_core::apply::Pick;
use dme_core::launch;
use dme_core::share::{self, LONGEST_NAME};
use eframe::egui::{self, CornerRadius, RichText};

use super::chrome::primary;
use super::{App, Banner, ShareCached, ShareState, ShareTaken, Sheet, TITLE, VERSION};
use crate::lang::{self, T};
use crate::report;
use crate::status::Tone;
use crate::support;
use crate::theme;
use crate::update::Updater;
use crate::views::{self, dim};

const NOTICE: [T; 3] = [T::Notice1, T::Notice2, T::Notice3];

const TOUR: [(T, T); 4] = [(T::Tour1, T::Tour1Text), (T::Tour2, T::Tour2Text), (T::Tour3, T::Tour3Text), (T::Tour4, T::Tour4Text)];

const HELP: [(T, T); 19] = [
    (T::HelpFinding, T::HelpFindingText),
    (T::HelpPresets, T::HelpPresetsText),
    (T::HelpDraft, T::HelpDraftText),
    (T::HelpBuilds, T::HelpBuildsText),
    (T::HelpNotShowing, T::HelpNotShowingText),
    (T::HelpOthersWear, T::HelpOthersWearText),
    (T::HelpAbilityEffects, T::HelpAbilityEffectsText),
    (T::HelpPersonas, T::HelpPersonasText),
    (T::HelpEffects, T::HelpEffectsText),
    (T::HelpEmblems, T::HelpEmblemsText),
    (T::HelpPartMissing, T::HelpPartMissingText),
    (T::HelpVideo, T::HelpVideoText),
    (T::HelpExperiments, T::HelpExperimentsText),
    (T::HelpSettings, T::HelpSettingsText),
    (T::HelpAfterUpdate, T::HelpAfterUpdateText),
    (T::HelpVac, T::HelpVacText),
    (T::HelpNotListed, T::HelpNotListedText),
    (T::BackToNormal, T::HelpBackToNormalText),
    (T::HelpReporting, T::HelpReportingText),
];

const UPDATES_HELP: (T, T) = (T::HelpUpdates, T::HelpUpdatesText);

impl App {
    pub(super) fn show_sheet(&mut self, ctx: &egui::Context) {
        match self.sheet.take() {
            Some(Sheet::Setup(mut panel)) => {
                if !self.setup_sheet(ctx, &mut panel) {
                    self.sheet = Some(Sheet::Setup(panel));
                }
            }
            Some(Sheet::Compatibility(mut state)) => {
                if !self.compatibility_sheet(ctx, &mut state) && self.sheet.is_none() {
                    self.sheet = Some(Sheet::Compatibility(state));
                }
            }
            Some(Sheet::Help) => {
                if !self.help(ctx) && self.sheet.is_none() {
                    self.sheet = Some(Sheet::Help);
                }
            }
            Some(Sheet::Support) => {
                if !self.support_sheet(ctx) {
                    self.sheet = Some(Sheet::Support);
                }
            }
            Some(Sheet::Settings { mut pool, mut to_pool, mut confirm_reset }) => {
                if !self.settings_sheet(ctx, &mut pool, &mut to_pool, &mut confirm_reset) {
                    self.sheet = Some(Sheet::Settings { pool, to_pool, confirm_reset });
                }
            }
            Some(Sheet::Share(mut state)) => {
                if !self.share_sheet(ctx, &mut state) {
                    self.sheet = Some(Sheet::Share(state));
                }
            }
            None => {}
        }
    }

    fn help(&mut self, ctx: &egui::Context) -> bool {
        let room = (ctx.content_rect().height() - 200.0).max(120.0);
        let updates = self.updater.is_some().then_some(UPDATES_HELP);
        let version = match self.updater.as_ref().and_then(Updater::trial_source) {
            Some(source) => tr!(VersionTrying, version = VERSION, source),
            None => tr!(VersionIs, version = VERSION),
        };
        let mut open_report = false;
        let closed = modal_sheet(ctx, "help", 540.0, tr!(Tour4), tr!(Close), true, |ui| {
            ui.add_space(8.0);
            if ui.button(tr!(CheckSetup)).clicked() {
                self.open_setup(false);
            }
            ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
            egui::ScrollArea::vertical().max_height(room).auto_shrink([false, true]).show(ui, |ui| {
                for (heading, answer) in HELP.into_iter().chain(updates) {
                    egui::CollapsingHeader::new(RichText::new(lang::t(heading)).strong()).id_salt(heading).show(ui, |ui| {
                        ui.label(dim(lang::t(answer)));
                        ui.add_space(4.0);
                    });
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(dim(version.as_str()).small());
                    if ui.small_button(tr!(ReportProblem)).on_hover_text(tr!(ReportHint)).clicked() {
                        open_report = true;
                    }
                });
            });
            ui.add_space(6.0);
        });
        if open_report {
            let build = self.read_at.as_deref().or_else(|| self.game.as_ref().map(|game| game.build.as_str()));
            self.open_page(&report::address_with_context("", None, Some(lang::current().code), build));
        }
        closed
    }

    fn support_sheet(&mut self, ctx: &egui::Context) -> bool {
        let room = (ctx.content_rect().height() - 200.0).max(160.0);
        let mut said = None;
        let closed = modal_sheet(ctx, "support", 500.0, tr!(SupportTitle), tr!(Close), true, |ui| {
            ui.add_space(6.0);
            ui.label(dim(tr!(SupportWhy, app = TITLE)));
            ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
            egui::ScrollArea::vertical().max_height(room).auto_shrink([false, true]).show(ui, |ui| {
                views::settings::heading(ui, tr!(StarIt));
                ui.label(dim(tr!(StarWhy)).small());
                ui.add_space(4.0);
                if ui.add(primary(tr!(StarButton))).on_hover_text(support::REPOSITORY).clicked() && !self.open_page(support::REPOSITORY) {
                    said = Some(tr!(PageNotOpened, address = support::REPOSITORY));
                }
                if !support::takes_donations() {
                    return;
                }
                views::settings::heading(ui, tr!(Donate));
                ui.label(dim(tr!(DonateWhy)).small());
                if !support::PAYPAL.is_empty() {
                    ui.add_space(4.0);
                    if ui.button(tr!(DonatePaypal)).on_hover_text(support::PAYPAL).clicked() && !self.open_page(support::PAYPAL) {
                        said = Some(tr!(PageNotOpened, address = support::PAYPAL));
                    }
                }
                for wallet in support::WALLETS {
                    ui.add_space(6.0);
                    let coin = coin_words(wallet.coin);
                    ui.label(RichText::new(&coin).strong());
                    ui.horizontal(|ui| {
                        if ui.button(tr!(Copy)).on_hover_text(tr!(CopyAddress)).clicked() {
                            self.copy(ui.ctx(), wallet.address);
                            said = Some(tr!(AddressCopied, coin));
                        }
                        ui.add(egui::Label::new(RichText::new(wallet.address).monospace().size(theme::SMALL)).wrap_mode(egui::TextWrapMode::Wrap));
                    });
                }
                if !support::WALLETS.is_empty() {
                    ui.add_space(6.0);
                    ui.label(dim(tr!(SendOnly)).small());
                }
            });
            ui.add_space(10.0);
        });
        if let Some(said) = said {
            self.banner = Some(Banner::new(Tone::Plain, said));
        }
        closed
    }

    fn settings_sheet(
        &mut self,
        ctx: &egui::Context,
        pool_state: &mut views::settings::PoolState,
        to_pool: &mut bool,
        confirm_reset: &mut bool,
    ) -> bool {
        let looks = self.updater.is_some();
        let mut auto_update = self.settings.auto_update;
        let before_auto_mend = self.settings.auto_mend;
        let can_rebuild = !self.pending_load && self.busy.is_none() && self.worker.is_some();
        let width = (ctx.content_rect().width() - 80.0).clamp(480.0, 600.0);
        let room = (ctx.content_rect().height() - 200.0).max(160.0);
        let dota_path = self.engine.as_ref().map(|engine| engine.dota.root().to_path_buf());
        let dota = dota_path.as_ref().map(|path| path.display().to_string());
        let kept = self.data_dir.display().to_string();
        let catalog = self.catalog.clone();
        let current = self.loadout.effects_for().clone();
        let offered = self.offered_languages();
        let scroll_to_pool = std::mem::take(to_pool);
        let shop_synced = self.shop_builds_in_game();
        let (mut language, mut pool, mut effects_for) = (None, None, None);
        let mut settings_changed = false;
        let mut open_folder = None;
        let (mut rebuild_cache, mut do_reset) = (false, false);

        if !egui::Popup::is_any_open(ctx) {
            if pool_state.choosing.is_some()
                && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                pool_state.close();
            } else if *confirm_reset
                && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                *confirm_reset = false;
            }
        }

        let closed = modal_sheet(ctx, "settings", width, tr!(SettingsTitle), tr!(Close), true, |ui| {
            ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
            egui::ScrollArea::vertical().max_height(room).auto_shrink([false, true]).show(ui, |ui| {
                views::settings::heading(ui, tr!(Language));
                language = views::settings::language(ui, &offered);
                ui.label(dim(tr!(LanguageNote)).small());

                if scroll_to_pool {
                    ui.scroll_to_cursor(Some(egui::Align::TOP));
                }
                views::settings::heading(ui, tr!(PoolHeading));
                ui.label(dim(tr!(PoolNote)));
                ui.add_space(4.0);
                pool = views::settings::hero_pool(ui, catalog.as_deref(), &mut self.pictures, &self.settings.draft_heroes, pool_state);

                views::settings::heading(ui, tr!(EffectsHeading));
                ui.label(dim(tr!(WhichHeroes)));
                effects_for = views::settings::effects_for(ui, catalog.as_deref(), &current);
                ui.label(dim(tr!(EffectsForNote)).small());

                views::settings::heading(ui, tr!(PlayHeading));
                settings_changed |= checkbox_row(ui, &mut self.settings.shop_builds, tr!(ShopBuilds), tr!(ShopBuildsHint));
                if self.settings.shop_builds {
                    let rank = lang::words::rank(self.settings.draft_rank);
                    let role = self.settings.draft_role.map_or_else(|| tr!(MostPlayedRoleLabel), lang::words::role);
                    let (status, color) = if shop_synced {
                        (tr!(ShopBuildsSyncedTip, rank, role), theme::good())
                    } else {
                        (tr!(ShopBuildsPendingTip, rank, role), theme::text_dim())
                    };
                    ui.label(RichText::new(status).color(color).small());
                }
                ui.add_space(6.0);
                settings_card(ui, theme::line(), |ui| {
                    ui.label(RichText::new(tr!(LaunchOptionsHeading)).strong());
                    ui.add_space(6.0);
                    let col_w = ((ui.available_width() - 16.0) / 2.0).max(160.0);
                    egui::Grid::new("launch_flags_grid")
                        .num_columns(2)
                        .spacing(egui::vec2(16.0, 4.0))
                        .min_col_width(col_w)
                        .max_col_width(col_w)
                        .show(ui, |ui| {
                            settings_changed |= flag_checkbox(ui, &mut self.settings.launch_map_dota, tr!(LaunchMapDota), tr!(LaunchMapDotaHint));
                            settings_changed |= flag_checkbox(ui, &mut self.settings.launch_novid, tr!(LaunchNovid), tr!(LaunchNovidHint));
                            ui.end_row();
                            settings_changed |= flag_checkbox(ui, &mut self.settings.launch_high, tr!(LaunchHigh), tr!(LaunchHighHint));
                            settings_changed |= flag_checkbox(ui, &mut self.settings.launch_console, tr!(LaunchConsole), tr!(LaunchConsoleHint));
                            ui.end_row();
                            settings_changed |= flag_checkbox(ui, &mut self.settings.launch_nojoy, tr!(LaunchNojoy), tr!(LaunchNojoyHint));
                            ui.label("");
                            ui.end_row();
                        });
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(tr!(GraphicsApiLabel)).strong());
                        ui.add_space(4.0);
                        if let Some(api) = views::settings::graphics_api(ui, self.settings.graphics_api) {
                            self.settings.graphics_api = api;
                            settings_changed = true;
                        }
                    });
                    ui.add_space(8.0);
                    ui.label(RichText::new(tr!(CustomLaunchLabel)).strong());
                    ui.add_space(2.0);
                    let custom_edit = egui::TextEdit::singleline(&mut self.settings.custom_launch)
                        .font(egui::TextStyle::Monospace)
                        .hint_text("-noborder +fps_max 144")
                        .char_limit(256)
                        .desired_width(f32::INFINITY);
                    if ui.add(custom_edit).changed() {
                        settings_changed = true;
                    }
                    let (_, rejected) = launch::validate_custom_args(&self.settings.custom_launch);
                    if !rejected.is_empty() {
                        ui.add_space(2.0);
                        ui.label(RichText::new(tr!(CustomLaunchIgnored, tokens = rejected.join(" "))).color(theme::warn()).small());
                    } else {
                        ui.label(dim(tr!(CustomLaunchHint)).small());
                    }
                });
                ui.add_space(6.0);
                settings_changed |= checkbox_row(ui, &mut self.settings.low_end, tr!(LowEnd), tr!(LowEndHint));

                views::settings::heading(ui, tr!(WindowHeading));
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(tr!(StartupPageLabel)).strong());
                    ui.add_space(6.0);
                    if let Some(tab) = views::settings::startup_tab(ui, self.settings.startup_tab) {
                        self.settings.startup_tab = tab;
                        settings_changed = true;
                    }
                });
                ui.label(dim(tr!(StartupPageHint)).small());
                ui.add_space(6.0);
                settings_changed |= checkbox_row(ui, &mut self.settings.minimize_on_play, tr!(MinimizeOnPlay), tr!(MinimizeOnPlayHint));
                ui.add_space(6.0);
                settings_changed |= checkbox_row(ui, &mut self.settings.no_glass, tr!(PlainWindow), tr!(PlainWindowHint));

                views::settings::heading(ui, tr!(UpdatesHeading));
                settings_changed |= checkbox_row(ui, &mut self.settings.auto_mend, tr!(AutoMend), tr!(AutoMendHint));
                ui.add_space(6.0);
                ui.add_enabled(looks, egui::Checkbox::new(&mut auto_update, RichText::new(tr!(AutoUpdate)).strong()));
                ui.label(dim(if looks { tr!(AutoUpdateNote) } else { tr!(NoAutoUpdate) }).small());

                views::settings::heading(ui, tr!(FilesHeading));
                if let Some(dota) = &dota {
                    ui.label(dim(tr!(DotaIn, folder = dota)).small());
                }
                ui.label(dim(tr!(KeptIn, folder = kept)).small());
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.add_enabled(dota_path.is_some(), egui::Button::new(tr!(OpenDotaFolder))).clicked() {
                        open_folder = dota_path.clone();
                    }
                    if ui.button(tr!(OpenDataFolder)).clicked() {
                        open_folder = Some(self.data_dir.clone());
                    }
                    if ui
                        .add_enabled(can_rebuild, egui::Button::new(tr!(RebuildCache)))
                        .on_hover_text(tr!(RebuildCacheHint))
                        .clicked()
                    {
                        rebuild_cache = true;
                    }
                    if ui.button(tr!(ResetSettings)).clicked() {
                        *confirm_reset = !*confirm_reset;
                    }
                });
                if *confirm_reset {
                    ui.add_space(6.0);
                    settings_card(ui, theme::warn(), |ui| {
                        ui.label(tr!(ResetSettingsConfirm));
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if ui
                                .button(RichText::new(tr!(ResetSettingsConfirmButton)).strong().color(theme::warn()))
                                .clicked()
                            {
                                do_reset = true;
                                *confirm_reset = false;
                            }
                            if ui.button(tr!(PoolCancel)).clicked() {
                                *confirm_reset = false;
                            }
                        });
                    });
                }

                views::settings::heading(ui, tr!(About));
                ui.label(dim(tr!(AboutText, app = TITLE, version = VERSION)).small());
            });
            ui.add_space(10.0);
        });

        if let Some(language) = language {
            self.use_language(ctx, language);
        }
        if let Some(pool) = pool {
            self.settings.draft_heroes = pool;
            settings_changed = true;
        }
        if let Some(effects_for) = effects_for {
            self.loadout.set_effects_for(effects_for);
            self.picks_were_changed();
        }
        if auto_update != self.settings.auto_update {
            self.settings.auto_update = auto_update;
            settings_changed = true;
            if auto_update && self.updater.as_ref().is_some_and(|updater| updater.offer().is_some()) {
                self.update(ctx);
            }
        }
        if let Some(path) = open_folder
            && !self.open_folder(&path)
        {
            self.banner = Some(Banner::new(Tone::Plain, tr!(FolderNotOpened, folder = path.display())));
        }
        if rebuild_cache {
            self.rebuild_cache();
        }
        if do_reset {
            self.reset_settings(ctx);
        } else {
            if settings_changed {
                self.save_settings();
            }
            if !before_auto_mend && self.settings.auto_mend {
                self.mend_after_an_update();
            }
        }
        closed
    }

    pub(super) fn whats_new_sheet(&mut self, ctx: &egui::Context) {
        let Some(news) = self.whats_new.clone() else { return };
        let room = (ctx.content_rect().height() - 220.0).max(140.0);
        let closed = modal_sheet(ctx, "whats new", 500.0, &tr!(UpdatedTo, version = VERSION), tr!(GotIt), true, |ui| {
            ui.add_space(4.0);
            ui.label(dim(tr!(WhatsNew)));
            ui.add_space(10.0);
            ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
            egui::ScrollArea::vertical().max_height(room).auto_shrink([false, true]).show(ui, |ui| {
                for version in &news {
                    if news.len() > 1 {
                        ui.label(RichText::new(tr!(VersionIs, version = version.number)).strong().color(theme::accent_text()));
                        ui.add_space(4.0);
                    }
                    for change in &version.changes {
                        ui.horizontal_top(|ui| {
                            ui.label(RichText::new("•").strong().color(theme::accent_text()));
                            ui.add(egui::Label::new(change.as_str()).wrap_mode(egui::TextWrapMode::Wrap));
                        });
                        ui.add_space(4.0);
                    }
                    ui.add_space(6.0);
                }
            });
            ui.add_space(6.0);
        });
        if closed {
            self.whats_new = None;
            self.settings.seen_version = Some(VERSION.to_string());
            self.save_settings();
        }
    }

    fn share_sheet(&mut self, ctx: &egui::Context, state: &mut ShareState) -> bool {
        let Some(catalog) = self.catalog.clone() else { return true };
        if state.text.trim().is_empty() {
            state.cached = None;
        } else if state.cached.as_ref().is_none_or(|cached| cached.text != state.text) {
            let result = share::read(&state.text).map(|shared| {
                let settled: Vec<Pick> = shared.picks.iter().filter_map(|pick| catalog.settled(pick)).collect();
                let left_out = shared.picks.len() - settled.len();
                ShareTaken { name: shared.name, picks: settled, left_out }
            });
            state.cached = Some(ShareCached { text: state.text.clone(), result });
        }
        let preview_room = (ctx.content_rect().height() - 380.0).clamp(80.0, 220.0);
        let (mut use_them, mut keep) = (false, false);
        let closed = modal_sheet(ctx, "share", 520.0, tr!(UseCodeTitle), tr!(Close), true, |ui| {
            ui.add_space(4.0);
            ui.label(dim(tr!(PasteCode, prefix = share::PREFIX)));
            ui.add_space(8.0);
            let hint = format!("{}…", share::PREFIX);
            let typed = ui.add(egui::TextEdit::multiline(&mut state.text).hint_text(hint).desired_rows(3).desired_width(f32::INFINITY));
            if std::mem::take(&mut state.just_opened) {
                typed.request_focus();
            }
            ui.add_space(8.0);
            match state.cached.as_ref().map(|c| &c.result) {
                Some(Err(why)) => {
                    ui.label(RichText::new(lang::words::not_a_code(*why)).color(theme::warn()));
                }
                Some(Ok(taken)) => {
                    ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
                    egui::ScrollArea::vertical().id_salt("share preview").max_height(preview_room).auto_shrink([false, true]).show(ui, |ui| {
                        if let Some(name) = &taken.name {
                            ui.label(RichText::new(tr!(QuotedName, name)).strong());
                        }
                        ui.label(code_in_words(&taken.picks, taken.left_out, |hero| {
                            let name = views::hero_name_of(&catalog, hero);
                            (name != hero).then_some(name)
                        }));
                    });
                    if !taken.picks.is_empty() {
                        ui.add_space(8.0);
                        use_them = ui.add(primary(tr!(UseThese))).on_hover_text(tr!(UseTheseHint)).clicked();
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            let hint = taken.name.clone().unwrap_or_else(|| tr!(PresetNameHint).to_string());
                            let typed = ui.add(egui::TextEdit::singleline(&mut state.name).hint_text(hint).char_limit(LONGEST_NAME).desired_width(220.0));
                            let entered = typed.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                            let named = !state.name.trim().is_empty() || taken.name.is_some();
                            let button = ui.add_enabled(named, egui::Button::new(tr!(SaveAsPreset)));
                            keep = named && (entered || button.on_hover_text(tr!(KeepCodeHint)).clicked());
                        });
                    }
                }
                None => {}
            }
            ui.add_space(10.0);
        });
        if (use_them || keep)
            && let Some(Ok(taken)) = state.cached.as_ref().map(|c| &c.result).cloned()
        {
            if use_them {
                return self.take_in(&catalog, &taken.picks, taken.left_out);
            } else {
                let typed = state.name.trim().to_string();
                return self.keep_code(if typed.is_empty() { taken.name.as_deref().unwrap_or_default() } else { &typed }, &taken.picks);
            }
        }
        closed
    }

    pub(super) fn tour(&mut self, ctx: &egui::Context) {
        let closed = modal_sheet(ctx, "tour", 480.0, tr!(HowItWorks), tr!(GotIt), true, |ui| {
            ui.add_space(8.0);
            for (heading, sentence) in TOUR {
                ui.label(RichText::new(lang::t(heading)).strong().color(theme::accent_text()));
                ui.label(lang::t(sentence));
                ui.add_space(8.0);
            }
            ui.add_space(4.0);
        });
        if closed {
            self.settings.tour_seen = true;
            self.save_settings();
        }
    }

    pub(super) fn notice(&mut self, ctx: &egui::Context) {
        let accepted = modal_sheet(ctx, "notice", 480.0, tr!(BeforeYouStart), tr!(IUnderstand), false, |ui| {
            ui.add_space(8.0);
            for paragraph in NOTICE {
                ui.label(lang::t(paragraph));
                ui.add_space(6.0);
            }
            ui.add_space(6.0);
        });
        if accepted {
            self.settings.notice_accepted = true;
            self.save_settings();
        }
    }
}

pub(super) fn modal_sheet(
    ctx: &egui::Context,
    id: &str,
    width: f32,
    title: &str,
    button: &str,
    dismissible: bool,
    body: impl FnOnce(&mut egui::Ui),
) -> bool {
    let shown = egui::Modal::new(egui::Id::unique(id)).frame(sheet()).show(ctx, |ui| {
        ui.set_width(width);
        ui.label(theme::title(title, 22.0));
        body(ui);
        ui.vertical_centered(|ui| ui.add(primary(button)).clicked()).inner
    });
    let should_close = dismissible && shown.should_close();
    shown.inner || should_close
}

fn checkbox_row(ui: &mut egui::Ui, value: &mut bool, label: &str, hint: &str) -> bool {
    let changed = ui.checkbox(value, RichText::new(label).strong()).changed();
    ui.label(dim(hint).small());
    changed
}

fn flag_checkbox(ui: &mut egui::Ui, value: &mut bool, label: &str, hint: &str) -> bool {
    ui.checkbox(value, label).on_hover_text(hint).changed()
}

fn settings_card(ui: &mut egui::Ui, border: egui::Color32, body: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(theme::card())
        .stroke(egui::Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            body(ui);
        });
}

fn coin_words(coin: &str) -> String {
    if coin.starts_with("Solana") {
        tr!(WalletSolana).to_string()
    } else if coin.starts_with("Ethereum") {
        tr!(WalletEthereum).to_string()
    } else {
        coin.to_string()
    }
}

fn sheet() -> egui::Frame {
    egui::Frame::new()
        .fill(theme::panel())
        .stroke(egui::Stroke::new(1.0, theme::line()))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(egui::Margin::same(26))
}

fn code_in_words<'a>(picks: &'a [Pick], left_out: usize, name_of: impl Fn(&'a str) -> Option<&'a str>) -> String {
    let mut owners: Vec<(Option<&str>, usize)> = Vec::new();
    for pick in picks {
        match owners.iter_mut().find(|(owner, _)| *owner == pick.hero.as_deref()) {
            Some((_, count)) => *count += 1,
            None => owners.push((pick.hero.as_deref(), 1)),
        }
    }
    let named: Vec<String> = owners
        .iter()
        .map(|(owner, count)| {
            let who = owner.map_or_else(|| tr!(CodeWorld), |hero| name_of(hero).unwrap_or_else(|| dme_core::items::hero_short_name(hero)));
            tr!(CodeOwner, who, count)
        })
        .collect();
    let whose = match named.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => tr!(CodeAnd, first = first.join(", "), last),
    };
    let has = match picks.len() {
        0 if left_out > 0 => tr!(CodeNothingInGame).to_string(),
        0 => tr!(CodeNoPicks).to_string(),
        count => tr!(CodeHas, count, whose),
    };
    match left_out {
        0 => has,
        _ if picks.is_empty() => has,
        1 => tr!(CodeOneLeftOut, has),
        many => tr!(CodeLeftOut, has, count = many),
    }
}

#[cfg(test)]
mod tests {
    use dme_core::apply::EffectsFor;
    use dme_core::loadout::Loadout;

    use super::*;
    use crate::app::chrome::headless::{app, drawn, frame};
    use crate::settings::Settings;

    fn click_in_settings(app: &mut App, words: &str) {
        let ctx = egui::Context::default();
        let mut pool = Default::default();
        let mut show = |events| frame(&ctx, 0.0, events, |ui| { app.settings_sheet(ui.ctx(), &mut pool, &mut false, &mut false); });
        show(Vec::new());
        let place = drawn(&show(Vec::new()), words).expect("the button is there");
        let button = |pressed| egui::Event::PointerButton { pos: place, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        show(vec![egui::Event::PointerMoved(place), button(true)]);
        show(vec![button(false)]);
    }

    #[test]
    fn choosing_the_heroes_for_effects_in_settings_ends_the_offer_to_undo_an_earlier_change() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(&egui::Context::default(), dir.path(), Settings::default());
        let picks = Loadout::from_picks([Pick::world("ward", "1"), Pick::world("courier", "2")]);
        app.saved = picks.clone();
        app.picks_were_changed();
        assert!(app.banner.as_ref().is_some_and(|banner| banner.undo.is_some()), "two picks were taken off");

        click_in_settings(&mut app, tr!(EveryHero));
        assert!(app.banner.is_none(), "undone now, this choice would go too");
        let saved = |app: &App| Loadout::load(&app.engine.as_ref().unwrap().loadout_file()).unwrap();
        assert_eq!(saved(&app).effects_for(), &EffectsFor::Every);

        app.loadout = picks;
        app.loadout.set_effects_for(EffectsFor::Every);
        app.loadout.put_away();
        app.saved = app.loadout.clone();
        click_in_settings(&mut app, tr!(OnlyPicked));
        assert!(app.banner.is_none());
        assert_eq!((saved(&app).effects_for(), saved(&app).kept_away().len()), (&EffectsFor::Picked, 2));
    }

    #[test]
    fn what_a_share_code_has_is_said_in_words() {
        let name_of = |hero: &str| (hero == "npc_dota_hero_axe").then_some("Axe");
        let picks = [
            Pick::hero("npc_dota_hero_axe", "weapon", "1"),
            Pick::world("courier", "2"),
            Pick::hero("npc_dota_hero_axe", "head", "3"),
            Pick::hero("npc_dota_hero_dark_willow", "head", "4"),
        ];
        assert_eq!(code_in_words(&picks, 0, name_of), "It has 4 picks: Axe (2), the world (1) and dark_willow (1).");
        assert_eq!(code_in_words(&picks[..1], 0, name_of), "It has 1 pick: Axe (1).");
        assert_eq!(code_in_words(&picks[1..2], 2, name_of), "It has 1 pick: the world (1). 2 more items in it are not in your game, and are left out.");
        assert_eq!(code_in_words(&picks[..2], 1, name_of), "It has 2 picks: Axe (1) and the world (1). One more item in it is not in your game, and is left out.");
        assert_eq!(code_in_words(&[], 3, name_of), "Nothing in this code is in your game.");
        assert_eq!(code_in_words(&[], 0, name_of), "This code has no picks.");
    }

    #[test]
    fn the_share_sheet_starts_empty_and_asks_for_the_keyboard() {
        let Sheet::Share(state) = Sheet::share() else { panic!("expected Share sheet") };
        assert!(state.just_opened && state.text.is_empty() && state.name.is_empty() && state.cached.is_none());
    }
}
