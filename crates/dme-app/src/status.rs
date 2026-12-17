use std::borrow::Cow;

use dme_core::engine::ModState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Busy {
    Playing,
    Restoring,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Good,
    Warn,
}

#[derive(Clone, Debug)]
pub struct Facts {
    pub loaded: bool,
    pub load_failed: bool,
    pub busy: Option<Busy>,
    pub starting: bool,
    pub running: bool,
    pub mods: ModState,
    pub picks: usize,
    pub away: bool,
    pub in_game: bool,
    pub reach_nobody: bool,
    pub half_undone: bool,
    pub undone: bool,
    pub steam_busy: bool,
    pub shop_builds: bool,
    pub shop_builds_loading: bool,
}

impl Facts {
    fn has_mods(&self) -> bool {
        self.picks > 0 || self.shop_builds || self.shop_builds_loading
    }

    pub fn sentence(&self) -> (Tone, Cow<'static, str>) {
        let plain = |text: &'static str| (Tone::Plain, Cow::Borrowed(text));
        let good = |text: &'static str| (Tone::Good, Cow::Borrowed(text));
        let warn = |text: &'static str| (Tone::Warn, Cow::Borrowed(text));

        match self.busy {
            Some(Busy::Playing) if !self.has_mods() => return plain(tr!(GettingNormalReady)),
            Some(Busy::Playing) if self.picks == 0 => return plain(tr!(PuttingShopBuildsIn)),
            Some(Busy::Playing) => return plain(tr!(PuttingPicksIn)),
            Some(Busy::Restoring) => return plain(tr!(GoingBackToNormal)),
            None => {}
        }
        if !self.loaded {
            return if self.load_failed { warn(tr!(FilesNotRead)) } else { plain(tr!(ReadingFiles)) };
        }
        if self.starting {
            return good(tr!(DotaStarting));
        }
        let ours_in_game = matches!(self.mods, ModState::On | ModState::NeedsRepair(_));
        let to_put_back = self.undone && self.has_mods();
        if self.running {
            return if self.half_undone && to_put_back {
                warn(tr!(HalfUndonePutBack))
            } else if self.half_undone {
                warn(tr!(HalfUndone))
            } else if to_put_back {
                warn(tr!(UndoneRunning))
            } else if !self.has_mods() && ours_in_game {
                warn(tr!(RunningCloseForNormal))
            } else if !self.has_mods() {
                plain(tr!(Running))
            } else if self.in_game {
                good(if self.picks == 0 { tr!(RunningWithShopBuilds) } else { tr!(RunningWithPicks) })
            } else {
                warn(tr!(RunningCloseForNew))
            };
        }
        if matches!(self.mods, ModState::ChangedByOther(_)) {
            return warn(tr!(ChangedByOther));
        }
        if to_put_back {
            return if self.steam_busy { plain(tr!(Updating)) } else { plain(tr!(PuttingBack)) };
        }
        if self.steam_busy {
            return plain(tr!(SteamUpdating));
        }
        if self.shop_builds_loading {
            return plain(tr!(GettingBuilds));
        }
        if !self.has_mods() {
            return match (self.away, ours_in_game) {
                (true, false) => plain(tr!(BackToNormalAway)),
                (true, true) => plain(tr!(AwayPressPlay)),
                (false, false) => plain(tr!(PickSomething)),
                (false, true) => plain(tr!(NoPicksPressPlay)),
            };
        }
        if self.picks == 0 {
            return if self.in_game { good(tr!(ShopBuildsInGame)) } else { plain(tr!(ShopBuildsReady)) };
        }
        if self.reach_nobody {
            return warn(tr!(ReachNobody));
        }
        if self.in_game {
            return good(tr!(PicksInGame));
        }
        (Tone::Plain, Cow::Owned(tr!(PicksReady, count = self.picks)))
    }

    pub fn badge(&self) -> Option<(Tone, &'static str)> {
        if !self.loaded || self.busy.is_some() || self.starting || self.shop_builds_loading {
            return None;
        }
        let ours_in_game = matches!(self.mods, ModState::On | ModState::NeedsRepair(_));
        Some(match (&self.mods, self.has_mods(), self.in_game) {
            (ModState::ChangedByOther(_), ..) => (Tone::Warn, tr!(BadgeAttention)),
            _ if self.half_undone && self.running => (Tone::Warn, tr!(BadgeAttention)),
            _ if self.updating() => (Tone::Plain, tr!(BadgeUpdating)),
            (_, false, _) if ours_in_game => (Tone::Warn, tr!(BadgeOldPicks)),
            (_, false, _) => (Tone::Plain, tr!(BadgeNormal)),
            (_, true, true) => (Tone::Good, tr!(BadgeOn)),
            (_, true, false) => (Tone::Warn, tr!(BadgeNotYet)),
        })
    }

    pub fn tip(&self) -> Option<&'static str> {
        let pressing = matches!(self.mods, ModState::ChangedByOther(_)) || self.reach_nobody;
        (self.loaded && self.picks > 0 && !pressing).then_some(tr!(Tip))
    }

    pub fn working(&self) -> bool {
        self.busy.is_some() || !(self.loaded || self.load_failed) || self.shop_builds_loading
    }

    fn updating(&self) -> bool {
        self.steam_busy && !self.running
    }

    pub fn can_play(&self) -> bool {
        self.loaded && self.busy.is_none() && !self.starting && !self.running && !self.updating() && !self.shop_builds_loading
    }

    pub fn play_label(&self) -> &'static str {
        if self.busy == Some(Busy::Playing) || self.shop_builds_loading {
            tr!(PlayWorking)
        } else if self.starting {
            tr!(PlayStarting)
        } else if self.running {
            tr!(PlayRunning)
        } else if self.updating() {
            tr!(PlaySteamUpdating)
        } else {
            tr!(Play)
        }
    }

    pub fn brings_back(&self) -> bool {
        self.away && !self.has_mods()
    }

    pub fn switch_label(&self) -> &'static str {
        if self.brings_back() { tr!(BringBack) } else { tr!(BackToNormal) }
    }

    pub fn can_switch(&self) -> bool {
        if self.busy.is_some() || self.starting || self.shop_builds_loading {
            false
        } else if self.brings_back() {
            true
        } else {
            !self.running && !self.updating() && (self.has_mods() || self.mods != ModState::Off)
        }
    }

    pub fn why_no_switch(&self) -> &'static str {
        if self.running {
            tr!(NoSwitchRunning)
        } else if self.starting {
            tr!(NoSwitchStarting)
        } else if self.busy.is_some() || self.shop_builds_loading {
            tr!(NoSwitchBusy)
        } else if self.updating() {
            tr!(NoSwitchUpdating)
        } else {
            tr!(AsValveShips)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts {
        Facts {
            loaded: true,
            load_failed: false,
            busy: None,
            starting: false,
            running: false,
            mods: ModState::Off,
            picks: 0,
            away: false,
            in_game: false,
            reach_nobody: false,
            half_undone: false,
            undone: false,
            steam_busy: false,
            shop_builds: false,
            shop_builds_loading: false,
        }
    }

    #[test]
    fn dota_running_with_what_an_update_left_half_undone_is_told_to_close() {
        let half = ModState::NeedsRepair(dme_core::engine::UNDECLARED.to_string());
        let running = Facts { running: true, picks: 3, mods: half.clone(), half_undone: true, ..facts() };
        assert_eq!(running.sentence(), (Tone::Warn, Cow::Borrowed(tr!(HalfUndone))));
        assert_eq!(running.badge(), Some((Tone::Warn, "Needs attention")));
        assert!(!running.can_play() && !running.can_switch(), "nothing is written while Dota runs");
        let closed = Facts { running: false, ..running };
        assert_eq!(closed.sentence().1, "3 picks are ready. Press Play to see them in Dota.");
        assert_eq!(Facts { busy: Some(Busy::Restoring), ..closed }.sentence().1, "Going back to normal Dota…");
    }

    #[test]
    fn the_picks_that_an_update_took_out_are_said_to_go_back_in() {
        let half = ModState::NeedsRepair(dme_core::engine::UNDECLARED.to_string());
        let undone = Facts { picks: 3, mods: half, half_undone: true, undone: true, ..facts() };
        let running = Facts { running: true, ..undone.clone() };
        assert_eq!(running.sentence(), (Tone::Warn, Cow::Borrowed(tr!(HalfUndonePutBack))));
        assert_eq!(running.badge(), Some((Tone::Warn, "Needs attention")));
        assert!(!running.can_play() && !running.can_switch());
        let whole = Facts { mods: ModState::NeedsRepair("x".into()), half_undone: false, ..running };
        assert_eq!(whole.sentence(), (Tone::Warn, Cow::Borrowed(tr!(UndoneRunning))));
        let updating = Facts { steam_busy: true, ..undone.clone() };
        assert_eq!(updating.sentence(), (Tone::Plain, Cow::Borrowed(tr!(Updating))));
        assert_eq!(updating.badge(), Some((Tone::Plain, "Dota updating")));
        assert!(!updating.can_play() && updating.play_label() == "Steam is updating");
        assert!(!updating.can_switch() && updating.why_no_switch() == "Wait until Steam has updated Dota.");
        assert_eq!(undone.sentence(), (Tone::Plain, Cow::Borrowed(tr!(PuttingBack))));
        assert!(undone.can_play());
        assert_eq!(Facts { busy: Some(Busy::Playing), ..undone.clone() }.sentence().1, "Putting your picks in the game…");
        let away = Facts { picks: 0, away: true, running: true, ..undone };
        assert_eq!(away.sentence(), (Tone::Warn, Cow::Borrowed(tr!(HalfUndone))));

        let steam_busy = Facts { picks: 2, mods: ModState::On, steam_busy: true, ..facts() };
        assert_eq!(steam_busy.sentence(), (Tone::Plain, Cow::Borrowed(tr!(SteamUpdating))));
        assert_eq!(steam_busy.badge(), Some((Tone::Plain, "Dota updating")));
        assert!(!steam_busy.can_play() && !steam_busy.can_switch());
        assert_eq!(steam_busy.play_label(), "Steam is updating");
        assert_eq!(steam_busy.why_no_switch(), "Wait until Steam has updated Dota.");
        assert!(Facts { away: true, steam_busy: true, ..facts() }.can_switch());
    }

    #[test]
    fn effects_that_go_on_no_hero_are_not_called_ready() {
        let nobody = Facts { picks: 2, reach_nobody: true, ..facts() };
        assert_eq!(nobody.sentence(), (Tone::Warn, Cow::Borrowed(tr!(ReachNobody))));
        assert_eq!(Facts { in_game: true, mods: ModState::On, ..nobody.clone() }.sentence(), (Tone::Warn, Cow::Borrowed(tr!(ReachNobody))));
        assert!(nobody.can_play(), "Play still puts the rest in the game");
        assert_eq!(nobody.tip(), None, "unequipping an item of one's own would not help");
        assert_eq!(Facts { busy: Some(Busy::Playing), ..nobody.clone() }.sentence().1, "Putting your picks in the game…");
        assert_eq!(Facts { running: true, ..nobody.clone() }.sentence().1, "Dota 2 is running. Close it, then press Play to use your new picks.");
        assert!(Facts { mods: ModState::ChangedByOther("x".into()), ..nobody }.sentence().1.contains("verify the game's files"));
    }

    #[test]
    fn the_badge_says_whether_the_game_has_the_picks() {
        assert_eq!(facts().badge(), Some((Tone::Plain, "Normal Dota")));
        assert_eq!(Facts { picks: 2, ..facts() }.badge(), Some((Tone::Warn, "Not in the game yet")));
        assert_eq!(Facts { picks: 2, mods: ModState::On, in_game: true, ..facts() }.badge(), Some((Tone::Good, "Mods on")));
        assert_eq!(Facts { picks: 3, mods: ModState::On, ..facts() }.badge(), Some((Tone::Warn, "Not in the game yet")), "other picks than the game has");
        assert_eq!(Facts { mods: ModState::On, ..facts() }.badge(), Some((Tone::Warn, "Old picks in the game")));
        assert_eq!(Facts { mods: ModState::ChangedByOther("x".to_string()), picks: 1, ..facts() }.badge(), Some((Tone::Warn, "Needs attention")));
        assert_eq!(Facts { loaded: false, ..facts() }.badge(), None);
        assert_eq!(Facts { busy: Some(Busy::Playing), picks: 1, ..facts() }.badge(), None);
        assert_eq!(Facts { starting: true, picks: 1, ..facts() }.badge(), None);
    }

    #[test]
    fn waiting_is_told_apart_from_having_failed() {
        let reading = Facts { loaded: false, ..facts() };
        assert_eq!(reading.sentence(), (Tone::Plain, Cow::Borrowed("Reading your game's files…")));
        assert!(reading.working() && !reading.can_play());

        let failed = Facts { loaded: false, load_failed: true, ..facts() };
        assert_eq!(failed.sentence(), (Tone::Warn, Cow::Borrowed("Your game's files could not be read.")));
        assert!(!failed.working() && !failed.can_play());

        assert!(!facts().working());
        assert!(Facts { busy: Some(Busy::Restoring), ..facts() }.working());
    }

    #[test]
    fn the_sentence_says_what_to_do_next() {
        let says = |facts: Facts| facts.sentence().1;
        assert_eq!(says(Facts { loaded: false, ..facts() }), "Reading your game's files…");
        assert_eq!(says(facts()), "Pick something for a hero or for the world, then press Play.");
        assert_eq!(says(Facts { picks: 1, ..facts() }), "1 pick is ready. Press Play to see it in Dota.");
        assert_eq!(says(Facts { picks: 12, ..facts() }), "12 picks are ready. Press Play to see them in Dota.");
        assert_eq!(says(Facts { picks: 12, in_game: true, mods: ModState::On, ..facts() }), "Your picks are in the game. Press Play.");
        assert_eq!(says(Facts { mods: ModState::On, ..facts() }), "You have no picks. Press Play for normal Dota.");
        assert_eq!(says(Facts { busy: Some(Busy::Playing), picks: 2, ..facts() }), "Putting your picks in the game…");
        assert_eq!(says(Facts { busy: Some(Busy::Playing), mods: ModState::On, ..facts() }), "Getting normal Dota ready…");
        assert_eq!(says(Facts { busy: Some(Busy::Restoring), loaded: false, ..facts() }), "Going back to normal Dota…");
        assert_eq!(says(Facts { starting: true, picks: 3, ..facts() }), "Dota 2 is starting…");
    }

    #[test]
    fn after_going_back_to_normal_dota_nothing_is_picked_and_the_picks_can_be_brought_back() {
        let away = Facts { away: true, ..facts() };
        assert_eq!(away.sentence(), (Tone::Plain, Cow::Borrowed("Dota 2 is back to normal. Your picks are put away.")));
        assert_eq!(away.play_label(), "Play");
        assert_eq!(away.switch_label(), "Bring back my picks");
        assert!(away.can_play() && away.can_switch());
        assert_eq!(away.tip(), None, "nothing is shown, so there is nothing to explain");

        let leftovers = Facts { mods: ModState::NeedsRepair("x".into()), ..away.clone() };
        assert_eq!(leftovers.sentence().1, "Your picks are put away. Press Play for normal Dota.");
        assert_eq!(leftovers.switch_label(), "Bring back my picks");
        assert_eq!(Facts { busy: Some(Busy::Playing), ..leftovers }.sentence().1, "Getting normal Dota ready…");

        let running = Facts { running: true, ..away.clone() };
        assert_eq!(running.sentence().1, "Dota 2 is running.");
        assert!(running.can_switch(), "bringing the picks back writes nothing");
        assert!(!running.can_play());

        let back = Facts { picks: 12, away: false, ..away };
        assert_eq!(back.sentence().1, "12 picks are ready. Press Play to see them in Dota.");
        assert_eq!((back.play_label(), back.switch_label()), ("Play", "Back to normal Dota"));
    }

    #[test]
    fn a_running_game_is_never_written_to() {
        let running = Facts { running: true, picks: 2, mods: ModState::On, ..facts() };
        assert_eq!(running.sentence(), (Tone::Warn, Cow::Borrowed("Dota 2 is running. Close it, then press Play to use your new picks.")));
        assert!(!running.can_play() && !running.can_switch());
        assert_eq!(running.why_no_switch(), "Close Dota 2 first.");
        assert_eq!(running.play_label(), "Dota is running");

        let with_picks = Facts { in_game: true, ..running.clone() };
        assert_eq!(with_picks.sentence(), (Tone::Good, Cow::Borrowed("Dota 2 is running with your picks.")));

        let taken_off = Facts { picks: 0, ..running };
        assert_eq!(taken_off.sentence(), (Tone::Warn, Cow::Borrowed("Dota 2 is running. Close it, then press Play for normal Dota.")));
        assert!(!taken_off.can_switch());
        assert_eq!(Facts { running: true, ..facts() }.sentence().1, "Dota 2 is running.");
    }

    #[test]
    fn buttons_follow_the_state() {
        assert!(facts().can_play());
        assert_eq!(facts().play_label(), "Play");
        assert!(!facts().can_switch(), "no picks and nothing of ours in the game");
        assert_eq!(facts().why_no_switch(), "Dota 2 is as Valve ships it.");
        assert!(Facts { mods: ModState::On, ..facts() }.can_switch());
        assert!(Facts { mods: ModState::NeedsRepair("x".into()), ..facts() }.can_switch());
        assert!(Facts { picks: 3, ..facts() }.can_switch(), "picks that were never played can be put away too");

        assert!(!Facts { loaded: false, ..facts() }.can_play());
        let busy = Facts { busy: Some(Busy::Playing), mods: ModState::On, ..facts() };
        assert!(!busy.can_play() && !busy.can_switch());
        assert_eq!(busy.play_label(), "Working…");
        assert_eq!(busy.why_no_switch(), "Wait until this is done.", "the game may have the picks by now");
        let starting = Facts { starting: true, mods: ModState::On, ..facts() };
        assert!(!starting.can_play() && !starting.can_switch());
        assert_eq!(starting.play_label(), "Starting…");
        assert_eq!(starting.why_no_switch(), "Dota 2 is starting.");
        assert!(!Facts { busy: Some(Busy::Restoring), away: true, ..facts() }.can_switch());
    }

    #[test]
    fn files_changed_by_another_program_are_pointed_out() {
        let foreign = Facts { mods: ModState::ChangedByOther("x".into()), picks: 3, ..facts() };
        let (tone, sentence) = foreign.sentence();
        assert_eq!(tone, Tone::Warn);
        assert!(sentence.contains("verify the game's files"));
        assert_eq!(foreign.tip(), None, "one thing at a time");
    }

    #[test]
    fn the_tip_is_there_while_there_are_picks_to_show() {
        assert_eq!(facts().tip(), None);
        assert_eq!(Facts { picks: 1, ..facts() }.tip(), Some(tr!(Tip)));
        assert_eq!(Facts { picks: 1, running: true, mods: ModState::On, ..facts() }.tip(), Some(tr!(Tip)));
        assert_eq!(Facts { picks: 1, loaded: false, ..facts() }.tip(), None);
    }

    #[test]
    fn shop_builds_alone_have_clear_status_and_enable_back_to_normal() {
        let in_game = Facts { shop_builds: true, mods: ModState::On, in_game: true, ..facts() };
        assert!(in_game.can_switch());
        assert_eq!(in_game.sentence(), (Tone::Good, "In-game shop builds are in Dota. Press Play.".into()));

        let not_in_game = Facts { shop_builds: true, mods: ModState::On, in_game: false, ..facts() };
        assert!(not_in_game.can_switch());
        assert_eq!(
            not_in_game.sentence(),
            (Tone::Plain, "In-game shop builds are ready. Press Play to put them in Dota.".into()),
        );

        let ready = Facts { shop_builds: true, mods: ModState::Off, ..facts() };
        assert!(ready.can_switch());
        assert_eq!(
            ready.sentence(),
            (Tone::Plain, Cow::Borrowed("In-game shop builds are ready. Press Play to put them in Dota.")),
        );
        assert!(matches!(facts().sentence().1, Cow::Borrowed(_)));
        assert!(matches!(Facts { picks: 2, ..facts() }.sentence().1, Cow::Owned(_)));

        let away_with_shop = Facts { away: true, shop_builds: true, ..facts() };
        assert!(!away_with_shop.brings_back());
        assert_eq!(away_with_shop.switch_label(), "Back to normal Dota");

        let loading = Facts { shop_builds_loading: true, mods: ModState::On, ..facts() };
        assert!(loading.working() && !loading.can_play() && !loading.can_switch());
        assert_eq!(loading.play_label(), "Working…");
        assert_eq!(loading.badge(), None);
        assert_eq!(loading.sentence(), (Tone::Plain, Cow::Borrowed(tr!(GettingBuilds))));
    }
}
