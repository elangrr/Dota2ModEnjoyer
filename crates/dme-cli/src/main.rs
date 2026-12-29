mod dev;

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use dme_core::apply::{self, EffectsFor, Pick, SetPicks};
use dme_core::dota::DotaInstall;
use dme_core::effects;
use dme_core::engine::{self, ApplyOptions, Engine, Guides, ITEMS_GAME, ModState, Ready};
use dme_core::heroes::HeroFiles;
use dme_core::items::{self, Item, ItemSet, ItemsGame, Style};
use dme_core::loadout::{self, Loadout};
use dme_core::names::Names;
use dme_core::vpk::Archive;
use dme_core::{catalog, launch, map_effect, process, trails, trees};

const PICK_FORMS: &str = "A pick is written HERO=SET (axe=armor_of_the_shattered_vanguard), \
     HERO.SLOT=ITEM (axe.weapon=9040) or SLOT=ITEM (courier=10003)";

#[derive(Parser)]
#[command(name = "dme", about = "Dota 2 Mod Enjoyer, command-line edition", version)]
struct Cli {
    /// The Dota 2 folder ("dota 2 beta"). Found automatically when left out.
    #[arg(long, global = true, value_name = "FOLDER")]
    dota: Option<PathBuf>,

    /// Where settings and backups are kept. Used for testing on a copy of the game.
    #[arg(long, global = true, value_name = "FOLDER", hide = true)]
    data_dir: Option<PathBuf>,

    /// Write even while Dota is running. Only for testing on a copy of the game.
    #[arg(long, global = true, hide = true)]
    ignore_running: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Show where Dota is and whether mods are on.
    Status,
    /// List the heroes.
    Heroes,
    /// List the sets of one hero.
    Sets {
        /// A hero, such as axe or crystal_maiden.
        hero: String,
    },
    /// List the slots of one hero (weapon, head ...) and what the hero has in each normally.
    Slots {
        /// A hero, such as axe or crystal_maiden.
        hero: String,
    },
    /// List the slots that are not a hero's: courier, ward, terrain ...
    World,
    /// List the effects that can be put on an item on top of its own.
    Effects,
    /// List the items that can go in a slot: `dme items axe weapon`, or `dme items courier`.
    Items {
        /// A hero, such as axe. Or a world slot, such as courier.
        #[arg(value_name = "HERO or SLOT")]
        place: String,
        /// The hero's slot, such as weapon. Left out for a world slot.
        slot: Option<String>,
    },
    /// Show the picked items in the game. This replaces the picks applied before.
    ///
    /// A pick is written in one of three ways:
    ///
    ///   HERO=SET         a whole set          axe=armor_of_the_shattered_vanguard
    ///   HERO.SLOT=ITEM   one item on a hero   axe.weapon=9040
    ///   SLOT=ITEM        a world item         courier=10003
    ///
    /// Sets and items go by the id or name the listings show, or a part of the name that fits
    /// only one. Add :N to choose a style: axe.head=9500:1 is that item's second style.
    ///
    /// A hero's slots for ability effects take an item's effects for one ability and leave
    /// the item itself out: juggernaut.ability_effects_1=9984. `dme slots HERO` lists them.
    ///
    /// The world's fx_ slots take the effect an event had for one kind of thing, for the
    /// heroes of `dme effects-for`: fx_teleport=17482:2 is that event's third level. `dme
    /// world` lists them. emblem=12996 puts the glow of an event's emblem around those heroes,
    /// and trail=ethereal_flame (or trail=ethereal_flame:pyroclastic / trail=ethereal_flame:1)
    /// adds a walk trail (`dme items trail` lists all trails and Prismatic colours). They go on
    /// the heroes something is picked for, unless `dme effects-for` says otherwise.
    ///
    /// A hero can also be given a whole-hero special effect: axe.hero_effect=15:midas_gold (or
    /// axe.hero_effect=15:3). `dme effects` lists them and marks which ones take Prismatic
    /// colours.
    ///
    /// An item can be given an effect on top of its own, the way a gem gives one in Dota:
    /// "courier=10003,effect=15". `dme effects` lists them.
    ///
    /// Experiments: trees=winter shows the leaves of Valve's winter terrain on the trees of
    /// the normal map, and map_effect=18380 draws the whole map another way. `dme items trees`
    /// and `dme items map_effect` list what there is.
    ///
    /// A later pick for a slot replaces an earlier one, so a set can be followed by single
    /// items that swap some of its pieces.
    #[command(verbatim_doc_comment)]
    Apply {
        #[arg(required = true, value_name = "PICK")]
        picks: Vec<String>,
    },
    /// Start Dota 2 with your picks. They are put in the game first if they are not there, for
    /// example after a Dota update, and brought back if you had gone back to normal Dota.
    Play {
        /// Get the game ready but do not start it. Used for testing.
        #[arg(long, hide = true)]
        no_start: bool,
        /// Start Dota with its lightest video settings, for a computer that struggles with
        /// the game. An experiment: Dota may keep the settings afterwards.
        #[arg(long)]
        low_end: bool,
        /// Preload the match map on launch (-map dota) so connecting to a match does not freeze.
        #[arg(long)]
        map_dota: bool,
        /// Skip the intro video (-novid).
        #[arg(long)]
        novid: bool,
        /// Ask Windows for high CPU priority (-high).
        #[arg(long)]
        high: bool,
    },
    /// Choose which heroes get the effects of events (fx_ picks), an emblem and a walk trail.
    /// They go on the default items of those heroes, so they show on whoever plays one of them.
    ///
    ///   picked           the heroes you picked something for (what there is unless you choose)
    ///   every            every hero
    ///   axe,lina,...     these heroes
    ///
    /// Without a choice, says which one is in use. Takes effect at the next apply or play.
    #[command(verbatim_doc_comment)]
    EffectsFor {
        #[arg(value_name = "every, picked or HEROES")]
        choice: Option<String>,
    },
    /// Go back to normal Dota: undo the changes to the game's files and remove the mod package.
    /// Your picks are put away until `dme play` asks for them again.
    Restore {
        /// Forget the picks as well.
        #[arg(long)]
        forget: bool,
    },
    /// For whoever works on this tool: checks that help understand the game's files, which
    /// only read, and what it takes to release a version of the app.
    #[command(subcommand)]
    Dev(dev::DevCommand),
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let command = match cli.command {
        Command::Dev(command) if command.needs_no_game() => return dev::run_without_game(command),
        command => command,
    };
    let dota = match &cli.dota {
        Some(folder) => DotaInstall::at(folder)?,
        None => DotaInstall::find()?,
    };
    let engine = Engine {
        dota,
        data_dir: cli.data_dir.unwrap_or_else(engine::default_data_dir),
        refuse_while_running: !cli.ignore_running,
    };
    match command {
        Command::Status => status(&engine),
        Command::Heroes => heroes(&engine.dota),
        Command::Sets { hero } => sets(&engine.dota, &hero),
        Command::Slots { hero } => slots(&engine.dota, &hero),
        Command::World => world(&engine.dota),
        Command::Effects => list_effects(&engine.dota),
        Command::Items { place, slot } => list_items(&engine.dota, &place, slot.as_deref()),
        Command::Apply { picks } => apply(&engine, &picks),
        Command::Play { no_start, low_end, map_dota, novid, high } => {
            let options = launch::LaunchOptions { low_end, map_dota, novid, high, ..launch::LaunchOptions::default() };
            play(&engine, !no_start, &options)
        }
        Command::Restore { forget } => restore(&engine, forget),
        Command::EffectsFor { choice } => effects_for(&engine, choice.as_deref()),
        Command::Dev(command) => dev::run(&engine.dota, command),
    }
}

struct GameData {
    archive: Archive,
    items_game: Vec<u8>,
    names: Names,
    heroes: HeroFiles,
}

impl GameData {
    fn load(dota: &DotaInstall) -> Result<GameData> {
        let (archive, items_game) = open_game_archive_and_items(dota)?;
        let names = catalog::read_names(&archive);
        let heroes = HeroFiles::read(&archive);
        Ok(GameData { archive, items_game, names, heroes })
    }

    fn ability_name(&self, hero: &str, slot: &str) -> Option<&str> {
        let ability = self.heroes.ability(hero, slot)?;
        Some(self.names.get(&format!("DOTA_Tooltip_ability_{ability}")).unwrap_or(ability))
    }

    fn set_name<'a>(&'a self, set: &ItemSet<'a>) -> &'a str {
        set.name_token.and_then(|token| self.names.get(token)).unwrap_or(set.key)
    }

    fn item_name<'a>(&'a self, item: &Item<'a>) -> &'a str {
        let token = item.block.str("item_name").and_then(|token| std::str::from_utf8(token).ok());
        token.and_then(|token| self.names.get(token)).or(item.name).unwrap_or(item.id)
    }

    fn style_name(&self, style: &Style<'_>) -> String {
        match style.name_token.and_then(|token| self.names.get(token)) {
            Some(name) => name.to_string(),
            None => format!("style {}", style.index),
        }
    }
}

fn read_items_game_from(archive: &Archive, label: &str) -> Result<Vec<u8>> {
    archive
        .read(ITEMS_GAME)?
        .with_context(|| format!("{ITEMS_GAME} is not in {label}"))
}

fn open_game_archive_and_items(dota: &DotaInstall) -> Result<(Archive, Vec<u8>)> {
    let archive = Archive::open(&dota.game_archive())?;
    let bytes = read_items_game_from(&archive, "the game's archive")?;
    Ok((archive, bytes))
}

struct Place {
    hero: Option<String>,
    slot: String,
}

impl Place {
    fn new(game: &ItemsGame<'_>, hero: Option<&str>, slot: &str) -> Result<Place> {
        let slot = slot.trim().to_ascii_lowercase();
        let hero = hero.map(|hero| known_hero(game, hero)).transpose()?;
        let for_effects = hero.as_deref().is_some_and(|hero| items::effects_slot(&slot).is_some() && game.effects_slots(hero).contains(&slot));
        let for_hero_effect = hero.is_some() && slot == apply::HERO_EFFECT_SLOT;
        let of_ours = hero.is_none()
            && (effects::kind_of(&slot).is_some()
                || [trees::SLOT, trails::SLOT, effects::EMBLEM_SLOT, map_effect::SLOT].contains(&slot.as_str()));
        let extra = items::supplementary(hero.as_deref(), &slot) && !game.items_for(hero.as_deref(), &slot).is_empty();
        if for_effects || for_hero_effect || of_ours || extra || game.default_item(hero.as_deref(), &slot).is_some() {
            return Ok(Place { hero, slot });
        }
        match &hero {
            Some(hero) => {
                let short = items::hero_short_name(hero);
                bail!("{short} has no {slot} slot. See its slots with: dme slots {short}")
            }
            None if is_world_slot(game, &slot) => {
                bail!("the game has no default item for the {slot} slot, so nothing can be shown there")
            }
            None => bail!("there is no {slot} slot. See the slots with: dme world"),
        }
    }

    fn written(&self, separator: &str) -> String {
        match &self.hero {
            Some(hero) => format!("{}{separator}{}", items::hero_short_name(hero), self.slot),
            None => self.slot.clone(),
        }
    }

    fn words(&self) -> String {
        match &self.hero {
            Some(hero) => format!("{}'s {} slot", items::hero_short_name(hero), self.slot),
            None => format!("the {} slot", self.slot),
        }
    }

    fn event_kind(&self) -> Option<&'static effects::Kind> {
        effects::kind_of(&self.slot).filter(|_| self.hero.is_none())
    }

    fn is_for_trees(&self) -> bool {
        self.hero.is_none() && self.slot == trees::SLOT
    }

    fn is_for_trails(&self) -> bool {
        self.hero.is_none() && self.slot == trails::SLOT
    }

    fn is_for_hero_effect(&self) -> bool {
        self.hero.is_some() && self.slot == apply::HERO_EFFECT_SLOT
    }

    fn is_for_an_emblem(&self) -> bool {
        self.hero.is_none() && self.slot == effects::EMBLEM_SLOT
    }

    fn is_for_the_map(&self) -> bool {
        self.hero.is_none() && self.slot == map_effect::SLOT
    }

    fn shows_an_item(&self) -> bool {
        let of_its_own_kind = self.event_kind().is_some()
            || self.is_for_trees()
            || self.is_for_trails()
            || self.is_for_hero_effect()
            || self.is_for_an_emblem()
            || self.is_for_the_map();
        !of_its_own_kind && !(self.hero.is_some() && items::effects_slot(&self.slot).is_some())
    }

    fn takes_an_effect(&self) -> bool {
        self.shows_an_item() && !(self.hero.is_some() && self.slot.eq_ignore_ascii_case(apply::PERSONA_SELECTOR))
    }
}

fn level_name(level: u32) -> String {
    format!("Level {}", level + 1)
}

fn events_for<'g, 'a>(game: &'g ItemsGame<'a>, kind: &effects::Kind) -> Vec<&'g Item<'a>> {
    game.items().iter().filter(|item| effects::is_pack(game, item) && !effects::variants(item, kind).is_empty()).collect()
}

fn emblems<'g, 'a>(game: &'g ItemsGame<'a>) -> Vec<&'g Item<'a>> {
    game.items().iter().filter(|item| !effects::emblem_blocks(game, item).is_empty()).collect()
}

fn map_effects<'g, 'a>(game: &'g ItemsGame<'a>) -> Vec<&'g Item<'a>> {
    game.items().iter().filter(|item| map_effect::material(game, item).is_some()).collect()
}

fn known_hero(game: &ItemsGame<'_>, name: &str) -> Result<String> {
    let hero = items::hero_id(name);
    if game.hero_slots(&hero).is_empty() {
        bail!("there is no hero called {}. See the hero names with: dme heroes", items::hero_short_name(&hero));
    }
    Ok(hero)
}

fn is_world_slot(game: &ItemsGame<'_>, name: &str) -> bool {
    let name = name.trim();
    game.world_slots().iter().any(|slot| slot.eq_ignore_ascii_case(name))
        || effects::kind_of(name).is_some()
        || name.eq_ignore_ascii_case(trees::SLOT)
        || name.eq_ignore_ascii_case(trails::SLOT)
        || name.eq_ignore_ascii_case(effects::EMBLEM_SLOT)
        || name.eq_ignore_ascii_case(map_effect::SLOT)
}

pub(crate) fn written(pick: &Pick) -> String {
    let place = match &pick.hero {
        Some(hero) => format!("{}.{}", items::hero_short_name(hero), pick.slot),
        None => pick.slot.clone(),
    };
    let style = if pick.style == 0 { String::new() } else { format!(":{}", pick.style) };
    let effect = pick.effect.map(|effect| format!(",effect={effect}")).unwrap_or_default();
    format!("{place}={}{style}{effect}", pick.item)
}

fn status(engine: &Engine) -> Result<()> {
    let status = engine.status()?;
    println!("Dota 2:   {}", engine.dota.root().display());
    println!("Version:  build {} ({})", status.version.build, status.version.date);
    println!("Running:  {}", if status.running { "yes" } else { "no" });
    let mods = match &status.state {
        ModState::Off => "off (the game's files are as Valve shipped them)".to_string(),
        ModState::On => "on".to_string(),
        ModState::NeedsRepair(why) => format!("needs repair: {why}. `dme play` puts it right."),
        ModState::ChangedByOther(why) => format!("not usable: {why}"),
    };
    println!("Mods:     {mods}");
    if status.steam_busy {
        println!("Steam:    busy with Dota's files, such as with an update. Nothing should be written until it is done.");
    }
    let saved = engine.loadout()?;
    if status.undone_by_an_update() {
        let how = if status.state.is_half_undone() { "half of" } else { "all but the package of" };
        let then = if !saved.is_empty() {
            "The app, while it is open, puts the picks back in by itself once Dota is closed and Steam is done; `dme play` puts them back now, and starts Dota."
        } else if !status.shop_builds_tag.is_empty() {
            "No picks are in use, but in-game shop builds were in. The app, while it is open, may put them back by itself once Dota is closed and Steam is done; `dme restore` puts the game back to normal now."
        } else if status.state.is_half_undone() {
            "No picks are in use, so the app, while it is open, puts the game back to normal by itself once Dota is closed and Steam is done; so does `dme restore`."
        } else {
            "No picks are in use, and nothing loads the package that is left."
        };
        println!("Update:   a Dota update undid {how} what Play did. {then}");
    }
    println!("Selected now: {} picks", saved.picks().len());
    for pick in saved.picks() {
        println!("  {}", written(pick));
    }
    println!("Last applied: {} picks", status.picks.len());
    if !loadout::same_picks(saved.picks(), &status.picks) {
        for pick in &status.picks {
            println!("  {}", written(pick));
        }
    }
    if !status.shop_builds_tag.is_empty() {
        println!("Builds:   in-game shop builds ({})", status.shop_builds_tag);
    }
    if !saved.effects_for().is_usual() {
        println!("Effects:  the effects of events, an emblem and a walk trail go on {}", effects_for_words(saved.effects_for()));
    }
    if saved.is_put_away() {
        println!("Away:     {} picks are put away. `dme play` brings them back.", saved.kept_away().len());
    } else if !saved.is_empty() {
        let same = loadout::same_picks(saved.picks(), &status.picks) && *saved.effects_for() == status.effects_for;
        if !(status.state == ModState::On && same) {
            println!("Waiting:  your saved selection differs from the installed mods. `dme play` applies it.");
        } else if !status.package_is_current {
            println!("Waiting:  the package in the game is from before an update of Dota or of this tool. `dme play` makes it again.");
        }
    }
    Ok(())
}

fn heroes(dota: &DotaInstall) -> Result<()> {
    let data = GameData::load(dota)?;
    let game = ItemsGame::parse(&data.items_game)?;
    let heroes = game.heroes();
    println!("{:<24} {:>5} {:>6}", "hero", "sets", "items");
    for hero in &heroes {
        let sets = game.sets_for(hero).len();
        let items: usize =
            game.hero_slots(hero).iter().map(|(slot, _)| game.items_for(Some(hero), slot).len()).sum();
        println!("{:<24} {sets:>5} {items:>6}", items::hero_short_name(hero));
    }
    println!("\n{} heroes. See a hero's sets with `dme sets <hero>` and its slots with `dme slots <hero>`.", heroes.len());
    Ok(())
}

fn sets(dota: &DotaInstall, hero: &str) -> Result<()> {
    let data = GameData::load(dota)?;
    let game = ItemsGame::parse(&data.items_game)?;
    let hero = known_hero(&game, hero)?;
    let short = items::hero_short_name(&hero);
    let sets = game.sets_for(&hero);
    if sets.is_empty() {
        bail!("{short} has no sets. See its single items with: dme slots {short}");
    }
    for set in &sets {
        let styles = game.set_items(set).iter().flatten().map(|item| item.styles_to_choose().len()).max().unwrap_or(0);
        let styles = if styles > 1 { format!(", {styles} styles") } else { String::new() };
        let rarity = set.bundle.and_then(|bundle| game.item_named(bundle)).and_then(|bundle| game.rarity(bundle)).unwrap_or("-");
        println!("{:<44} {rarity:<10} {} ({} pieces{styles})", set.key, data.set_name(set), set.item_names.len());
    }
    println!("\n{} sets. Put one on with: dme apply {short}=<name from the left column>", sets.len());
    Ok(())
}

fn slots(dota: &DotaInstall, hero: &str) -> Result<()> {
    let data = GameData::load(dota)?;
    let game = ItemsGame::parse(&data.items_game)?;
    let hero = known_hero(&game, hero)?;
    let short = items::hero_short_name(&hero);
    println!("{:<28} {:<44} items to pick from", "slot", "what the hero has there normally");
    let (live, dead): (Vec<_>, Vec<_>) = game.hero_slots(&hero).into_iter().partition(|(slot, _)| data.heroes.has_slot(&hero, slot));
    for (slot, default) in live {
        println!("{slot:<28} {:<44} {}", data.item_name(default), game.items_for(Some(&hero), slot).len());
    }
    for slot in items::TAUNTS {
        let count = game.items_for(Some(&hero), slot).len();
        if count > 0 && game.default_item(Some(&hero), slot).is_none() {
            println!("{slot:<28} {:<44} {count}", "no taunt");
        }
    }
    for slot in game.effects_slots(&hero) {
        let ability = data.ability_name(&hero, &slot).unwrap_or("an ability");
        println!("{slot:<28} {:<44} {}", format!("the effects of {ability}"), game.items_for(Some(&hero), &slot).len());
    }
    println!("\nList a slot's items with: dme items {short} <slot>");
    if !dead.is_empty() {
        let names: Vec<&str> = dead.iter().map(|(slot, _)| *slot).collect();
        println!("The hero has these slots no more, so what is picked for them shows nowhere: {}", names.join(", "));
    }
    Ok(())
}

fn world(dota: &DotaInstall) -> Result<()> {
    let data = GameData::load(dota)?;
    let game = ItemsGame::parse(&data.items_game)?;
    println!("{:<28} {:<44} items to pick from", "slot", "what the game shows there normally");
    let available_trails: Vec<&trails::Trail> = trails::TRAILS.iter().filter(|trail| trail.is_there(&data.archive)).collect();
    let colorable_trails = available_trails.iter().filter(|trail| trail.is_colorable()).count();
    println!(
        "{:<28} {:<44} {} ({colorable_trails} with Prismatic colours)",
        trails::SLOT,
        "no walk trail",
        available_trails.len()
    );
    println!("{:<28} {:<44} {}", effects::EMBLEM_SLOT, "no emblem", emblems(&game).len());
    let mut fixed = Vec::new();
    for &slot in game.world_slots() {
        match game.default_item(None, slot) {
            Some(default) => {
                println!("{slot:<28} {:<44} {}", data.item_name(default), game.items_for(None, slot).len());
            }
            None if slot.eq_ignore_ascii_case(effects::EMBLEM_SLOT) || slot.eq_ignore_ascii_case(map_effect::SLOT) => {}
            None if items::supplementary(None, slot) => {
                println!("{slot:<28} {:<44} {}", "no override", game.items_for(None, slot).len());
            }
            None => fixed.push(slot),
        }
    }
    for kind in effects::KINDS {
        let events = events_for(&game, kind).len();
        if events > 0 {
            println!("{:<28} {:<44} {events}", kind.slot(), format!("the effect of: {}", kind.name));
        }
    }
    println!("{:<28} {:<44} {}", trees::SLOT, "the trees of the normal map (an experiment)", trees::KINDS.len());
    println!("{:<28} {:<44} {}", map_effect::SLOT, "the map as it is (an experiment)", map_effects(&game).len());
    println!("\nList a slot's items with: dme items <slot>");
    if !fixed.is_empty() {
        println!("The game has no default item for these slots, so they cannot be changed: {}", fixed.join(", "));
    }
    Ok(())
}

fn effect_name<'a>(data: &'a GameData, effect: &items::AttachedEffect<'_>) -> Option<&'a str> {
    data.names.get(&format!("Attrib_Particle{}", effect.id))
}

fn list_effects(dota: &DotaInstall) -> Result<()> {
    let data = GameData::load(dota)?;
    let game = ItemsGame::parse(&data.items_game)?;
    println!("{:<7} {:<10} name", "number", "made for");
    let mut listed = 0;
    for effect in game.attached_effects() {
        let Some(name) = effect_name(&data, effect) else { continue };
        let made_for = if effect.is_for_couriers() { "couriers" } else { "anything" };
        let prismatic = if trails::is_colorable_attached_effect(effect) { "   [prismatic colors]" } else { "" };
        println!("{:<7} {made_for:<10} {name}{prismatic}", effect.id);
        listed += 1;
    }
    println!("\n{listed} effects. Put one on an item by writing it after it: dme apply \"courier=<item>,effect=<number or name>\"");
    println!(
        "Or put one on a whole hero: dme apply <hero>.hero_effect=<number or name>[:1..={} or colour name]",
        trails::PRISMATIC_COLORS.len()
    );
    println!("On what a hero wears, the effects made for couriers are an experiment. See Prismatic colours with: dme items trail");
    Ok(())
}

fn list_items(dota: &DotaInstall, place: &str, slot: Option<&str>) -> Result<()> {
    let data = GameData::load(dota)?;
    let game = ItemsGame::parse(&data.items_game)?;
    let place = match slot {
        Some(slot) => Place::new(&game, Some(place), slot)?,
        None if !is_world_slot(&game, place) && !game.hero_slots(&items::hero_id(place)).is_empty() => {
            let short = items::hero_id(place);
            let short = items::hero_short_name(&short);
            bail!("{short} is a hero: name one of its slots too, as in `dme items {short} weapon`. See its slots with: dme slots {short}")
        }
        None => Place::new(&game, None, place)?,
    };

    if place.is_for_trees() {
        for kind in trees::KINDS {
            println!("{:<7} {}", kind.id, kind.name);
        }
        println!("\nAn experiment: these are the leaves of Valve's seasonal terrains. Put them on the trees of the normal map with: dme apply trees=<name from the left column>");
        return Ok(());
    }
    if place.is_for_trails() {
        let found: Vec<&trails::Trail> = trails::TRAILS.iter().filter(|trail| trail.is_there(&data.archive)).collect();
        let colorable = found.iter().filter(|trail| trail.is_colorable()).count();
        for trail in &found {
            let tag = if trail.is_colorable() { "   [prismatic colors]" } else { "" };
            println!("{:<22} {}{tag}", trail.id, trail.name);
        }
        println!("\nPrismatic colours (add :N, :colour, or ,color=colour to a colourable trail or hero_effect):");
        println!("  {:>2}   {:<20} Signature default", 0, "default");
        for color in trails::PRISMATIC_COLORS {
            println!("  {:>2}   {:<20} {}", color.index, color.id, color.name);
        }
        println!(
            "\n{} walk trails ({colorable} with Prismatic colours). Put one on the heroes of dme effects-for with:",
            found.len()
        );
        println!("  dme apply trail=<name from the left column>");
        println!("  dme apply trail=<name from the left column>:<1..={} or colour name>", trails::PRISMATIC_COLORS.len());
        return Ok(());
    }
    if place.is_for_hero_effect() {
        let short = place.written(".");
        println!("{:<7} {:<10} name", "number", "made for");
        let mut listed = 0;
        for effect in game.attached_effects() {
            let Some(name) = effect_name(&data, effect) else { continue };
            let made_for = if effect.is_for_couriers() { "couriers" } else { "anything" };
            let prismatic = if trails::is_colorable_attached_effect(effect) { "   [prismatic colors]" } else { "" };
            println!("{:<7} {made_for:<10} {name}{prismatic}", effect.id);
            listed += 1;
        }
        println!(
            "\n{listed} whole-hero effects. Use one with: dme apply {short}=<number or name>[:1..={} or colour name]",
            trails::PRISMATIC_COLORS.len()
        );
        return Ok(());
    }
    if let Some(kind) = place.event_kind() {
        let found = events_for(&game, kind);
        for event in &found {
            let levels: Vec<String> = (0..effects::variants(event, kind).len()).map(|level| format!("{level} {}", level_name(level as u32))).collect();
            let levels = if levels.len() > 1 { format!("   [levels: {}]", levels.join(", ")) } else { String::new() };
            println!("{:<7} {}{levels}", event.id, data.item_name(event));
        }
        println!(
            "\n{} events have an effect for this: {}. Use one, for the heroes of dme effects-for, with: dme apply {}=<number from the left column>",
            found.len(),
            kind.name,
            place.slot
        );
        return Ok(());
    }
    if place.is_for_an_emblem() || place.is_for_the_map() {
        let found = if place.is_for_an_emblem() { emblems(&game) } else { map_effects(&game) };
        for item in &found {
            println!("{:<7} {:<10} {}", item.id, game.rarity(item).unwrap_or("-"), data.item_name(item));
        }
        match place.is_for_an_emblem() {
            true => println!("\n{} emblems. Put one around the heroes of dme effects-for with: dme apply emblem=<number from the left column>", found.len()),
            false => println!("\nAn experiment: {} looks for the whole map. Use one with: dme apply map_effect=<number from the left column>", found.len()),
        }
        return Ok(());
    }

    let found = game.items_for(place.hero.as_deref(), &place.slot);
    let effects = items::effects_slot(&place.slot);
    for item in &found {
        let styles = match effects {
            Some(effects) => item.effects_styles(effects.number),
            None => item.styles_to_choose(),
        };
        let styles = if styles.len() > 1 || styles.first().is_some_and(|style| style.index > 0) {
            let numbered: Vec<String> = styles.iter().map(|style| format!("{} {}", style.index, data.style_name(style))).collect();
            format!("   [styles: {}]", numbered.join(", "))
        } else {
            String::new()
        };
        println!("{:<7} {:<10} {}{styles}", item.id, game.rarity(item).unwrap_or("-"), data.item_name(item));
    }
    let (count, verb) = match found.len() {
        1 => ("1 item".to_string(), "goes"),
        many => (format!("{many} items"), "go"),
    };
    let short = place.written(".");
    match effects.and(place.hero.as_deref()) {
        Some(hero) => {
            let ability = data.ability_name(hero, &place.slot).unwrap_or("this ability");
            let (have, one) = if found.len() == 1 { ("has", "its") } else { ("have", "one's") };
            println!("\n{count} {have} effects for {ability}. Use {one} effects, whatever the hero wears, with: dme apply {short}=<number from the left column>");
        }
        None => println!("\n{count} {verb} in {}. Show one in the game with: dme apply {short}=<number from the left column>", place.words()),
    }
    Ok(())
}

fn apply(engine: &Engine, wanted: &[String]) -> Result<()> {
    let data = GameData::load(&engine.dota)?;
    let game = ItemsGame::parse(&data.items_game)?;

    let mut picks: Vec<Pick> = Vec::new();
    let mut left_out = Vec::new();
    for text in wanted {
        let read = read_pick(&game, &data, text)?;
        for pick in read.picks {
            picks.retain(|earlier| !(earlier.hero == pick.hero && earlier.slot == pick.slot));
            picks.push(pick);
        }
        left_out.extend(read.skipped);
    }
    let mut owners: Vec<Option<String>> = Vec::new();
    for pick in &picks {
        if !owners.contains(&pick.hero) {
            owners.push(pick.hero.clone());
        }
    }
    picks.sort_by_key(|pick| owners.iter().position(|owner| *owner == pick.hero));

    let mut saved = Loadout::from_picks(picks.clone());
    let picks = saved.picks().to_vec();
    let effects_for = engine.loadout()?.effects_for().clone();
    let options = ApplyOptions { effects_for: effects_for.clone(), archive: Some(&data.archive), ..ApplyOptions::default() };
    let (applied, guides) = engine.apply_keeping_guides(&picks, options)?;
    saved.set_effects_for(effects_for);
    saved.save(&engine.loadout_file())?;

    let mut owner = None;
    for (pick, change) in picks.iter().zip(&applied.changes) {
        if owner != Some(&change.hero) {
            owner = Some(&change.hero);
            println!("{}", change.hero.as_deref().map_or("world", items::hero_short_name));
        }
        println!("  {:<26} {}", change.slot, change_summary(&game, &data, pick, change));
    }
    for skipped in &left_out {
        println!("left out: {} ({})", skipped.item_name, skipped.reason);
    }
    if !applied.missing_files.is_empty() {
        let count = match applied.missing_files.len() {
            1 => "a file".to_string(),
            many => format!("{many} files"),
        };
        println!("note: these items name {count} that this copy of Dota does not have, so a part of them may not show:");
        for file in applied.missing_files.iter().take(8) {
            println!("  {file}");
        }
        if applied.missing_files.len() > 8 {
            println!("  ... and {} more", applied.missing_files.len() - 8);
        }
    }
    say_if_nobody_gets_them(&picks, saved.effects_for());
    say_what_became_of(guides);
    println!(
        "\nWrote the mod package ({:.1} MB) and set the game up to load it.",
        applied.package_len as f64 / 1_048_576.0
    );
    println!("Start Dota 2 to see it, or let `dme play` start it. To go back to normal Dota: dme restore");
    Ok(())
}

fn change_summary(game: &ItemsGame<'_>, data: &GameData, pick: &Pick, change: &apply::Change) -> String {
    let is_hero_effect = change.hero.is_some() && change.slot.eq_ignore_ascii_case(apply::HERO_EFFECT_SLOT);
    let is_trail = change.hero.is_none() && change.slot.eq_ignore_ascii_case(trails::SLOT);
    let item = if is_hero_effect || is_trail { None } else { game.item(&change.item_id) };
    let name = if is_hero_effect {
        change
            .item_id
            .parse::<u32>()
            .ok()
            .and_then(|id| game.attached_effect(id))
            .and_then(|effect| effect_name(data, effect))
            .unwrap_or(change.item_name.as_str())
    } else if is_trail {
        trails::kind(&change.item_id).map_or(change.item_name.as_str(), |trail| trail.name)
    } else {
        item.map_or(change.item_name.as_str(), |item| data.item_name(item))
    };
    let style = if is_trail || is_hero_effect {
        trails::prismatic_color(change.style).map(|color| color.name.to_string())
    } else {
        match effects::kind_of(&change.slot).filter(|_| change.hero.is_none()) {
            Some(kind) => item.filter(|item| effects::variants(item, kind).len() > 1).map(|_| level_name(change.style)),
            None => item.filter(|_| change.style > 0).and_then(|item| item.styles_to_choose().get(change.style as usize).map(|style| data.style_name(style))),
        }
    };
    let style = style.map(|name| format!(" ({name})")).unwrap_or_default();
    let effect = pick.effective_effect().and_then(|id| game.attached_effect(id));
    let effect = effect.map(|effect| format!(" + {}", effect_name(data, effect).unwrap_or(effect.system))).unwrap_or_default();
    format!("{name}{style}{effect}")
}

fn say_if_nobody_gets_them(picks: &[Pick], effects_for: &EffectsFor) {
    if apply::reach_nobody(picks, effects_for) {
        println!("note: no hero gets the effects of events, emblem or walk trail, for they go on {}. Pick something for a hero, or: dme effects-for every", effects_for_words(effects_for));
    }
}

fn effects_for(engine: &Engine, choice: Option<&str>) -> Result<()> {
    let mut saved = engine.loadout()?;
    let Some(choice) = choice else {
        println!("The effects of events, an emblem and a walk trail go on {}.", effects_for_words(saved.effects_for()));
        return Ok(());
    };
    let wanted = match choice.trim().to_ascii_lowercase().as_str() {
        "every" | "all" => EffectsFor::Every,
        "picked" => EffectsFor::Picked,
        _ => {
            let game_data = GameData::load(&engine.dota)?;
            let game = ItemsGame::parse(&game_data.items_game)?;
            let heroes: Result<Vec<String>> = choice.split(',').filter(|hero| !hero.trim().is_empty()).map(|hero| known_hero(&game, hero.trim())).collect();
            let heroes = heroes?;
            if heroes.is_empty() {
                bail!("name the heroes, as in: dme effects-for axe,lina");
            }
            EffectsFor::These(heroes)
        }
    };
    saved.set_effects_for(wanted);
    saved.save(&engine.loadout_file())?;
    println!("The effects of events, an emblem and a walk trail go on {}. They are put in the game at the next apply or play.", effects_for_words(saved.effects_for()));
    Ok(())
}

fn effects_for_words(effects_for: &EffectsFor) -> String {
    match effects_for {
        EffectsFor::Every => "every hero".to_string(),
        EffectsFor::Picked => "the heroes you picked something for".to_string(),
        EffectsFor::These(heroes) if heroes.is_empty() => "no hero".to_string(),
        EffectsFor::These(heroes) => heroes.iter().map(|hero| items::hero_short_name(hero)).collect::<Vec<_>>().join(", "),
    }
}

fn say_what_became_of(guides: Guides) {
    match guides {
        Guides::NoneThere => {}
        Guides::Kept => println!("The in-game shop builds stay in the game."),
        Guides::TakenOut => println!("note: the in-game shop builds were taken out, for what was in the game was from before an update or changed since. The app puts new ones in at its next Play, if they are turned on there."),
    }
}

fn play(engine: &Engine, start: bool, options: &launch::LaunchOptions) -> Result<()> {
    let mut saved = engine.loadout()?;
    let was_put_away = saved.is_put_away();
    if was_put_away {
        saved.bring_back();
    }
    let wanted = ApplyOptions { effects_for: saved.effects_for().clone(), ..ApplyOptions::default() };
    let (ready, guides) = engine.make_ready_keeping_guides(saved.picks(), wanted)?;
    if was_put_away {
        saved.save(&engine.loadout_file())?;
        println!("Brought back the picks you had put away.");
    }
    match ready {
        Ready::Already | Ready::Applied(_) if saved.is_empty() => println!("You have no picks. Pick something with: dme apply"),
        Ready::Already => println!("Your {} picks are in the game already.", saved.len()),
        Ready::Applied(applied) => println!(
            "Put your {} picks in the game ({:.1} MB written).",
            saved.len(),
            applied.package_len as f64 / 1_048_576.0
        ),
        Ready::Normal(_) => println!("You have no picks, so Dota 2 is as Valve ships it. Pick something with: dme apply"),
    }
    say_what_became_of(guides);
    say_if_nobody_gets_them(saved.picks(), saved.effects_for());
    if !start {
        return Ok(());
    }
    if process::is_dota_running() {
        println!("Dota 2 is running already.");
        return Ok(());
    }
    launch::start_dota_with(options)?;
    let mut extras = Vec::new();
    if options.map_dota {
        extras.push("-map dota");
    }
    if options.novid {
        extras.push("-novid");
    }
    if options.high {
        extras.push("-high");
    }
    if options.low_end {
        extras.push("lightest video settings");
    }
    if extras.is_empty() {
        println!("Asked Steam to start Dota 2.");
    } else {
        println!("Asked Steam to start Dota 2 ({}).", extras.join(", "));
    }
    Ok(())
}

fn read_pick(game: &ItemsGame<'_>, data: &GameData, text: &str) -> Result<SetPicks> {
    let (place, what) = text.split_once('=').with_context(|| format!("{text:?} is not a pick. {PICK_FORMS}."))?;
    let (what, effect, color) = split_gem(what.trim());
    let (what, style) = split_style(what);
    if what.is_empty() {
        bail!("{text:?} names nothing after the = sign. {PICK_FORMS}.");
    }

    let one_item = |place: Place| -> Result<SetPicks> {
        if place.is_for_trails() {
            if effect.is_some() {
                bail!("walk trails take no extra effect");
            }
            let (trail_text, named_color) = if style.is_none()
                && let Some((name, suffix)) = what.rsplit_once(':')
            {
                (name.trim(), Some(suffix.trim()))
            } else {
                (what, None)
            };
            if trail_text.is_empty() {
                bail!("{text:?} names nothing before ':'. {PICK_FORMS}.");
            }
            if (style.is_some() || named_color.is_some()) && color.is_some() {
                bail!("name a Prismatic colour only once (either :colour or ,color=...)");
            }
            let trail = find_trail(trail_text)?;
            let chosen_style = match chosen_color(style, named_color.or(color), trail.is_colorable(), trail.name)? {
                Some(n) => n,
                None => trails::canonical_legacy(trail_text).map_or(0, |(_, legacy_style)| legacy_style),
            };
            return Ok(SetPicks {
                picks: vec![Pick::world(trails::SLOT, trail.id).styled(chosen_style)],
                skipped: Vec::new(),
            });
        }
        if place.is_for_hero_effect() {
            if effect.is_some() {
                bail!("hero effects take no extra effect");
            }
            if style.is_some() && color.is_some() {
                bail!("name a Prismatic colour only once (either :colour or ,color=...)");
            }
            let (id, named_color) = if style.is_none() && what.contains(':') {
                match find_effect(game, data, what) {
                    Ok(id) => (id, None),
                    Err(whole_err) => {
                        let Some((name, suffix)) = what.rsplit_once(':') else { return Err(whole_err) };
                        let name = name.trim();
                        if name.is_empty() {
                            bail!("{text:?} names nothing before ':'. {PICK_FORMS}.");
                        }
                        match find_effect(game, data, name) {
                            Ok(id) => (id, Some(suffix.trim())),
                            Err(_) => return Err(whole_err),
                        }
                    }
                }
            } else {
                (find_effect(game, data, what)?, None)
            };
            if named_color.is_some() && color.is_some() {
                bail!("name a Prismatic colour only once (either :colour or ,color=...)");
            }
            let colorable = game.attached_effect(id).is_some_and(trails::is_colorable_attached_effect);
            let chosen_style = chosen_color(style, named_color.or(color), colorable, &format!("effect {id}"))?.unwrap_or(0);
            let pick = Pick { hero: place.hero, slot: place.slot, item: id.to_string(), style: chosen_style, effect: None };
            return Ok(SetPicks { picks: vec![pick], skipped: Vec::new() });
        }
        if color.is_some() {
            bail!("individual items use the effect's default colour. Leave out color=... or choose a colour with <hero>.hero_effect");
        }
        if place.is_for_trees() {
            let wanted = what.to_lowercase();
            let kind = trees::KINDS.iter().find(|kind| kind.id == wanted || kind.name.to_lowercase() == wanted);
            let kind = kind.with_context(|| format!("there are no trees called {what:?}. See them with: dme items trees"))?;
            if style.is_some() || effect.is_some() {
                bail!("trees have no styles, and take no effect");
            }
            return Ok(SetPicks { picks: vec![Pick::world(trees::SLOT, kind.id)], skipped: Vec::new() });
        }
        let item = find_item(game, data, &place, what)?;
        let first = items::effects_slot(&place.slot).filter(|_| place.hero.is_some()).map_or(0, |effects| item.first_effects_style(effects.number));
        if effect.is_some() && !place.takes_an_effect() {
            bail!("an effect goes on an item that takes the place of a default item, and nothing in {} does", place.words());
        }
        if style.is_some() && (place.is_for_an_emblem() || place.is_for_the_map()) {
            bail!("what goes in {} has no styles", place.words());
        }
        let mut pick = Pick { hero: place.hero, slot: place.slot, item: item.id.to_string(), style: style.unwrap_or(first), effect: None };
        pick.effect = match effect {
            Some("0") if pick.default_courier_effect().is_some() => Some(0),
            other => other.map(|wanted| find_effect(game, data, wanted)).transpose()?,
        };
        Ok(SetPicks { picks: vec![pick], skipped: Vec::new() })
    };
    if let Some((hero, slot)) = place.split_once('.') {
        one_item(Place::new(game, Some(hero), slot)?)
    } else if is_world_slot(game, place) {
        one_item(Place::new(game, None, place)?)
    } else {
        if color.is_some() {
            bail!("set picks use the effect's default colour. Leave out color=... or choose a colour with <hero>.hero_effect");
        }
        let hero = known_hero(game, place)?;
        if effect.is_some() {
            bail!("an effect goes on one item, not on a set: write it as {}.SLOT=ITEM,effect=...", items::hero_short_name(&hero));
        }
        let set = find_set(game, data, &hero, what)?;
        let style = style.unwrap_or(0);
        let mut found = apply::set_picks(game, &hero, set.key, style)?;
        found.picks.retain(|pick| {
            let live = data.heroes.has_slot(&hero, &pick.slot) || items::supplementary(Some(&hero), &pick.slot);
            if !live {
                let item_name = game.item(&pick.item).map_or(pick.item.as_str(), |item| data.item_name(item));
                found.skipped.push(apply::Skipped {
                    item_name: item_name.to_string(),
                    reason: format!("the hero has the {} slot no more", pick.slot),
                });
            }
            live
        });
        if style > 0 && found.picks.iter().all(|pick| pick.style == 0) {
            bail!("no piece of {} has a style {style}. See the styles with: dme sets {}", data.set_name(set), items::hero_short_name(&hero));
        }
        Ok(found)
    }
}

fn split_style(what: &str) -> (&str, Option<u32>) {
    match what.rsplit_once(':') {
        Some((name, style)) => match style.trim().parse() {
            Ok(style) => (name.trim(), Some(style)),
            Err(_) => (what, None),
        },
        None => (what, None),
    }
}

fn split_gem(what: &str) -> (&str, Option<&str>, Option<&str>) {
    let (mut rest, mut effect, mut color) = (what, None, None);
    while let Some((before, last)) = rest.rsplit_once(',') {
        let Some((key, value)) = last.split_once('=') else { break };
        match key.trim().to_ascii_lowercase().as_str() {
            "effect" => effect = Some(value.trim()),
            "color" | "colour" => color = Some(value.trim()),
            _ => break,
        }
        rest = before;
    }
    (rest.trim(), effect, color)
}

fn chosen_color(style: Option<u32>, named: Option<&str>, colorable: bool, what: &str) -> Result<Option<u32>> {
    let number = match (style, named) {
        (Some(number), _) => number,
        (None, Some(name)) => parse_prismatic_color(name)?,
        (None, None) => return Ok(None),
    };
    if number > 0 && !colorable {
        bail!("{what} has a fixed colour and does not take Prismatic colours");
    }
    if number > 0 && trails::prismatic_color(number).is_none() {
        bail!(
            "there is no Prismatic colour {number} (use 0 for default, or 1..={}). See them with: dme items trail",
            trails::PRISMATIC_COLORS.len()
        );
    }
    Ok(Some(number))
}

fn parse_prismatic_color(raw: &str) -> Result<u32> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!(
            "missing Prismatic colour name or number (use 0 for default, or 1..={}). See them with: dme items trail",
            trails::PRISMATIC_COLORS.len()
        );
    }
    if trimmed.eq_ignore_ascii_case("default") {
        return Ok(0);
    }
    if let Ok(number) = trimmed.parse::<u32>() {
        if number == 0 || trails::prismatic_color(number).is_some() {
            return Ok(number);
        }
        bail!(
            "there is no Prismatic colour {number} (use 0 for default, or 1..={}). See them with: dme items trail",
            trails::PRISMATIC_COLORS.len()
        );
    }
    if let Some(color) = trails::prismatic_by_name(trimmed) {
        return Ok(color.index);
    }
    let norm = |s: &str| -> String {
        s.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect()
    };
    let needle = norm(trimmed);
    if !needle.is_empty() {
        let partial: Vec<&'static trails::PrismaticColor> = trails::PRISMATIC_COLORS
            .iter()
            .filter(|c| norm(c.id).contains(&needle) || norm(c.name).contains(&needle))
            .collect();
        match partial.as_slice() {
            [color] => return Ok(color.index),
            [] => {}
            many => {
                let names: Vec<String> = many.iter().take(6).map(|c| format!("{} ({})", c.name, c.index)).collect();
                bail!("{trimmed:?} fits more than one Prismatic colour: {}", names.join(", "));
            }
        }
    }
    bail!("there is no Prismatic colour like {trimmed:?}. See them with: dme items trail")
}

fn find_trail(wanted: &str) -> Result<&'static trails::Trail> {
    if let Some(trail) = trails::kind(wanted) {
        return Ok(trail);
    }
    if let Some(trail) = trails::TRAILS.iter().find(|trail| trail.name.eq_ignore_ascii_case(wanted)) {
        return Ok(trail);
    }
    let needle = wanted.to_lowercase();
    let as_id = needle.replace(' ', "_");
    let partial: Vec<&'static trails::Trail> = trails::TRAILS
        .iter()
        .filter(|trail| trail.id.to_lowercase().contains(&as_id) || trail.name.to_lowercase().contains(&needle))
        .collect();
    match partial.as_slice() {
        [trail] => Ok(*trail),
        [] => bail!("there is no walk trail like {wanted:?}. See them with: dme items trail"),
        many => {
            let names: Vec<String> = many.iter().take(6).map(|trail| format!("{} ({})", trail.name, trail.id)).collect();
            let more = if many.len() > names.len() { " ..." } else { "" };
            bail!("{wanted:?} fits more than one walk trail: {}{more}", names.join(", "))
        }
    }
}

fn find_effect(game: &ItemsGame<'_>, data: &GameData, wanted: &str) -> Result<u32> {
    if let Ok(number) = wanted.parse::<u32>() {
        return match game.attached_effect(number) {
            Some(effect) => Ok(effect.id),
            None => bail!("there is no effect numbered {number}. See the effects with: dme effects"),
        };
    }
    let named: Vec<(u32, &str)> = game.attached_effects().iter().filter_map(|effect| Some((effect.id, effect_name(data, effect)?))).collect();
    if let Some((id, _)) = named.iter().find(|(_, name)| name.eq_ignore_ascii_case(wanted)) {
        return Ok(*id);
    }
    let needle = wanted.to_lowercase();
    let partial: Vec<&(u32, &str)> = named.iter().filter(|(_, name)| name.to_lowercase().contains(&needle)).collect();
    match partial.as_slice() {
        [(id, _)] => Ok(*id),
        [] => bail!("there is no effect like {wanted:?}. See the effects with: dme effects"),
        many => {
            let names: Vec<String> = many.iter().take(6).map(|(id, name)| format!("{name} ({id})")).collect();
            bail!("{wanted:?} fits more than one effect: {}{}", names.join(", "), if many.len() > names.len() { " ..." } else { "" })
        }
    }
}

fn find_set<'g, 'a>(game: &'g ItemsGame<'a>, data: &'a GameData, hero: &str, wanted: &str) -> Result<&'g ItemSet<'a>> {
    let short = items::hero_short_name(hero);
    let sets = game.sets_for(hero);
    if sets.is_empty() {
        bail!("{short} has no sets. See its single items with: dme slots {short}");
    }
    let exact = sets
        .iter()
        .copied()
        .find(|set| set.key.eq_ignore_ascii_case(wanted) || data.set_name(set).eq_ignore_ascii_case(wanted));
    if let Some(set) = exact {
        return Ok(set);
    }
    let needle = wanted.to_lowercase();
    let as_key = needle.replace(' ', "_");
    let partial: Vec<&ItemSet<'a>> = sets
        .iter()
        .copied()
        .filter(|set| set.key.to_lowercase().contains(&as_key) || data.set_name(set).to_lowercase().contains(&needle))
        .collect();
    match partial.as_slice() {
        [set] => Ok(*set),
        [] => bail!("{short} has no set like {wanted:?}. See its sets with: dme sets {short}"),
        many => {
            let keys: Vec<&str> = many.iter().map(|set| set.key).collect();
            bail!("{wanted:?} fits more than one set of {short}: {}", keys.join(", "))
        }
    }
}

fn find_item<'g, 'a>(game: &'g ItemsGame<'a>, data: &'a GameData, place: &Place, wanted: &str) -> Result<&'g Item<'a>> {
    let hero = place.hero.as_deref();
    let listing = format!("dme items {}", place.written(" "));
    let candidates = match place.event_kind() {
        Some(kind) => events_for(game, kind),
        None if place.is_for_an_emblem() => emblems(game),
        None if place.is_for_the_map() => map_effects(game),
        None => game.items_for(hero, &place.slot),
    };
    if let Some(item) = game.item(wanted) {
        if !candidates.iter().any(|known| known.id == item.id) {
            bail!("{} does not go in {}. See what does with: {listing}", data.item_name(item), place.words());
        }
        return Ok(item);
    }
    let named = |item: &Item<'a>, matches: &dyn Fn(&str) -> bool| item.name.is_some_and(matches) || matches(data.item_name(item));
    let exact = candidates.iter().copied().find(|item| named(item, &|name| name.eq_ignore_ascii_case(wanted)));
    if let Some(item) = exact {
        return Ok(item);
    }
    let needle = wanted.to_lowercase();
    let partial: Vec<&Item<'a>> =
        candidates.iter().copied().filter(|item| named(item, &|name| name.to_lowercase().contains(&needle))).collect();
    match partial.as_slice() {
        [item] => Ok(*item),
        [] => bail!("nothing like {wanted:?} goes in {}. See what does with: {listing}", place.words()),
        many => {
            let names: Vec<String> = many.iter().take(6).map(|item| format!("{} ({})", data.item_name(item), item.id)).collect();
            let more = if many.len() > names.len() { " ..." } else { "" };
            bail!("{wanted:?} fits more than one item for {}: {}{more}", place.words(), names.join(", "))
        }
    }
}

fn path_exists(path: &std::path::Path) -> bool {
    dme_core::fsutil::long_path(path).try_exists().unwrap_or(true)
}

fn restore(engine: &Engine, forget: bool) -> Result<()> {
    let saved = engine.loadout();
    let restored = engine.restore()?;
    let say_notes = || restored.notes.iter().for_each(|note| println!("Note: {note}"));
    let mut saved = match saved {
        Ok(saved) => saved,
        Err(error) => {
            eprintln!("Restore completed without changing your saved picks. {error}");
            say_notes();
            return Ok(());
        }
    };
    if forget && !(saved.is_empty() && saved.kept_away().is_empty()) {
        saved.forget();
        println!("Forgot your picks.");
    }
    saved.put_away();
    if saved.is_put_away() || path_exists(&engine.loadout_file()) {
        saved.save(&engine.loadout_file())?;
    }
    let nothing = !(restored.gameinfo_restored || restored.signatures_restored || restored.package_removed);
    if nothing && restored.notes.is_empty() {
        println!("Nothing to undo: the game's files are already as Valve shipped them.");
    }
    if restored.gameinfo_restored {
        println!("Put gameinfo_branchspecific.gi back.");
    }
    if restored.signatures_restored {
        println!("Put dota.signatures back.");
    }
    if restored.package_removed {
        println!("Removed {}.", engine.dota.mod_dir().display());
    }
    say_notes();
    if !nothing && restored.notes.is_empty() {
        println!("Dota 2 is back to normal.");
    }
    if saved.is_put_away() {
        println!(
            "Your {} picks are put away: `dme play` brings them back, `dme restore --forget` drops them.",
            saved.kept_away().len()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_style_is_a_number_after_the_last_colon() {
        assert_eq!(split_style("9500"), ("9500", None));
        assert_eq!(split_style("9500:1"), ("9500", Some(1)));
        assert_eq!(split_style("9500:0"), ("9500", Some(0)));
        assert_eq!(split_style("Crested Helm : 2"), ("Crested Helm", Some(2)));
        assert_eq!(split_style("Dota: The Item"), ("Dota: The Item", None), "a colon inside a name");
        assert_eq!(split_style("Dota: The Item:3"), ("Dota: The Item", Some(3)));
        assert_eq!(split_style(":1"), ("", Some(1)));
    }

    #[test]
    fn picks_are_written_the_way_apply_reads_them() {
        assert_eq!(written(&Pick::hero("npc_dota_hero_axe", "weapon", "9040")), "axe.weapon=9040");
        assert_eq!(written(&Pick::world("courier", "10003").styled(2)), "courier=10003:2");
        let gem = Pick::world("courier", "10003").styled(1).with_effect(Some(15));
        assert_eq!(written(&gem), "courier=10003:1,effect=15");
        assert_eq!(written(&Pick::world("fx_teleport", "17482").styled(2)), "fx_teleport=17482:2");
        assert_eq!(level_name(2), "Level 3", "a pick counts levels from 0");

        let (what, effect, color) = split_gem("10003:1,effect=15");
        assert_eq!((split_style(what), effect, color), (("10003", Some(1)), Some("15"), None));
    }

    #[test]
    fn an_effect_and_a_colour_of_old_are_written_after_the_item() {
        assert_eq!(split_gem("Baby Roshan"), ("Baby Roshan", None, None));
        assert_eq!(split_gem("Baby Roshan, effect = Ethereal Flame"), ("Baby Roshan", Some("Ethereal Flame"), None));
        assert_eq!(split_gem("Baby Roshan,COLOUR=red"), ("Baby Roshan", None, Some("red")));
        assert_eq!(split_gem("9500:1,color=Ships in the Night,effect=15"), ("9500:1", Some("15"), Some("Ships in the Night")), "in either order");
        assert_eq!(split_gem("Hat, Cape and Boots"), ("Hat, Cape and Boots", None, None), "a comma inside a name");
        assert_eq!(split_gem("Hat, Cape and Boots,effect=15"), ("Hat, Cape and Boots", Some("15"), None));
        assert_eq!(split_gem("One,size=2"), ("One,size=2", None, None), "nothing that is known");
        assert_eq!(split_gem(",effect="), ("", Some(""), None));
    }

    #[test]
    fn an_effect_goes_on_an_item_that_shows_and_not_on_a_persona() {
        let place = |hero: Option<&str>, slot: &str| Place { hero: hero.map(str::to_string), slot: slot.to_string() };
        const PUDGE: &str = "npc_dota_hero_pudge";
        assert!(place(None, "courier").takes_an_effect());
        assert!(place(Some(PUDGE), "weapon").takes_an_effect());
        assert!(place(Some(PUDGE), "weapon_persona_1").takes_an_effect(), "what the persona wears is an item of its own");
        assert!(!place(Some(PUDGE), "persona_selector").takes_an_effect());
        assert!(!place(Some(PUDGE), "ability_effects_1").takes_an_effect());
        assert!(!place(None, "fx_teleport").takes_an_effect());
    }

    #[test]
    fn the_heroes_that_get_what_is_for_every_hero_are_said_in_words() {
        assert_eq!(effects_for_words(&EffectsFor::Every), "every hero");
        assert_eq!(effects_for_words(&EffectsFor::These(vec!["npc_dota_hero_axe".to_string(), "npc_dota_hero_lina".to_string()])), "axe, lina");
        assert_eq!(effects_for_words(&EffectsFor::These(Vec::new())), "no hero");
    }

    #[test]
    fn world_slot_check_includes_emblem_and_map_effect_and_play_parses_boosters() {
        let game = ItemsGame::parse(b"\"items_game\" { \"items\" { \"1\" { \"name\" \"One\" } } }").unwrap();
        assert!(is_world_slot(&game, "emblem"));
        assert!(is_world_slot(&game, "EMBLEM"));
        assert!(is_world_slot(&game, "map_effect"));
        assert!(is_world_slot(&game, "trees"));
        assert!(is_world_slot(&game, "trail"));
        assert!(is_world_slot(&game, "TRAIL"));
        assert!(!is_world_slot(&game, "axe"));

        let cli = Cli::try_parse_from(["dme", "play", "--map-dota", "--novid", "--high", "--low-end"]).unwrap();
        match cli.command {
            Command::Play { no_start, low_end, map_dota, novid, high } => {
                assert!(!no_start && low_end && map_dota && novid && high);
            }
            _ => panic!("expected Play command"),
        }
    }

    #[test]
    fn play_does_not_save_brought_back_picks_when_make_ready_fails() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("dota 2 beta").join("game");
        std::fs::create_dir_all(game.join("bin").join("win64")).unwrap();
        std::fs::create_dir_all(game.join("dota")).unwrap();
        std::fs::write(game.join("bin").join("win64").join("dota2.exe"), b"").unwrap();
        let engine = Engine {
            dota: DotaInstall::at(dir.path().join("dota 2 beta")).unwrap(),
            data_dir: dir.path().join("data"),
            refuse_while_running: false,
        };
        let mut loadout = Loadout::from_picks([Pick::hero("npc_dota_hero_axe", "weapon", "9040")]);
        loadout.put_away();
        loadout.save(&engine.loadout_file()).unwrap();

        assert!(play(&engine, false, &launch::LaunchOptions::default()).is_err());
        let after = Loadout::load(&engine.loadout_file()).unwrap();
        assert!(after.is_put_away(), "failed make_ready must leave picks put away on disk");
        assert_eq!(after.kept_away().len(), 1);
    }

    #[test]
    fn walk_trail_and_hero_effect_picks_parse_prismatic_colors_and_reject_fixed_or_invalid_styles() {
        let items_game = br#""items_game" {
            "items" {
                "1" { "name" "Axe's Axe" "prefab" "default_item" "item_slot" "weapon" "used_by_heroes" { "npc_dota_hero_axe" "1" } }
            }
            "attribute_controlled_attached_particles" {
                "4" { "system" "particles/econ/courier/courier_selfmade/selfmade.vpcf" }
                "15" { "system" "particles/econ/courier/courier_trail_01/courier_trail_01.vpcf" }
                "826" { "system" "particles/econ/seasonal/seasonal_ambient_silver.vpcf" }
            }
        }"#
        .to_vec();
        let names = Names::parse(
            br#""lang" { "Tokens" {
                "Attrib_Particle4" "Self-Made Aura"
                "Attrib_Particle15" "Ethereal Flame"
                "Attrib_Particle826" "Silver Frost"
            } }"#,
        );
        let packed = dme_core::vpk::build(&[dme_core::vpk::PackFile { path: ITEMS_GAME, data: &items_game }]).unwrap();
        let data = GameData {
            archive: Archive::from_bytes(PathBuf::from("pak01_dir.vpk"), packed).unwrap(),
            items_game,
            names,
            heroes: HeroFiles::default(),
        };
        let game = ItemsGame::parse(&data.items_game).unwrap();

        let legacy_crimson = read_pick(&game, &data, "trail=tb_crimson").unwrap();
        assert_eq!(legacy_crimson.picks, [Pick::world(trails::SLOT, "tb_footprints")]);
        assert_eq!(written(&legacy_crimson.picks[0]), "trail=tb_footprints");

        let legacy_cyan = read_pick(&game, &data, "trail=tb_cyan").unwrap();
        assert_eq!(legacy_cyan.picks, [Pick::world(trails::SLOT, "tb_footprints").styled(13)]);
        assert_eq!(written(&legacy_cyan.picks[0]), "trail=tb_footprints:13");

        let by_name = read_pick(&game, &data, "TRAIL=Terrorblade Footprints").unwrap();
        assert_eq!(by_name.picks, [Pick::world(trails::SLOT, "tb_footprints")]);

        let by_partial = read_pick(&game, &data, "trail=Lotus Blossom").unwrap();
        assert_eq!(by_partial.picks, [Pick::world(trails::SLOT, "lotus_blossom")]);

        let ef_num = read_pick(&game, &data, "trail=ethereal_flame:1").unwrap();
        assert_eq!(ef_num.picks, [Pick::world(trails::SLOT, "ethereal_flame").styled(1)]);
        assert_eq!(written(&ef_num.picks[0]), "trail=ethereal_flame:1");

        let ef_named = read_pick(&game, &data, "trail=ethereal_flame:pyroclastic").unwrap();
        assert_eq!(ef_named.picks, [Pick::world(trails::SLOT, "ethereal_flame").styled(1)]);

        let ef_comma = read_pick(&game, &data, "trail=ethereal_flame,color=Midas Gold").unwrap();
        assert_eq!(ef_comma.picks, [Pick::world(trails::SLOT, "ethereal_flame").styled(3)]);

        let ef_default = read_pick(&game, &data, "trail=ethereal_flame:default").unwrap();
        assert_eq!(ef_default.picks, [Pick::world(trails::SLOT, "ethereal_flame")]);

        let ef_zero = read_pick(&game, &data, "trail=ethereal_flame:0").unwrap();
        assert_eq!(ef_zero.picks, [Pick::world(trails::SLOT, "ethereal_flame")]);

        assert!(read_pick(&game, &data, "trail=champions").is_err(), "ambiguous between champions_2012/2013/2014");
        assert!(read_pick(&game, &data, "trail=no_such_trail").is_err());
        assert!(read_pick(&game, &data, "trail=ethereal_flame:17").is_err());
        assert!(read_pick(&game, &data, "trail=ethereal_flame:no_such_color").is_err());
        assert!(read_pick(&game, &data, "trail=ethereal_flame:1,color=pyroclastic").is_err());
        assert!(read_pick(&game, &data, "trail=hellfire:1").is_err(), "fixed-colour trail rejects non-zero style");
        assert!(read_pick(&game, &data, "trail=hellfire:pyroclastic").is_err());
        assert!(read_pick(&game, &data, "trail=hellfire,color=pyroclastic").is_err());
        assert_eq!(read_pick(&game, &data, "trail=hellfire:0").unwrap().picks, [Pick::world(trails::SLOT, "hellfire")]);
        assert!(read_pick(&game, &data, "trail=tb_crimson,effect=15").is_err());
        assert!(!Place::new(&game, None, "trail").unwrap().takes_an_effect());

        let fx_num = read_pick(&game, &data, "axe.hero_effect=15:1").unwrap();
        assert_eq!(fx_num.picks, [Pick::hero("npc_dota_hero_axe", apply::HERO_EFFECT_SLOT, "15").styled(1)]);
        assert_eq!(written(&fx_num.picks[0]), "axe.hero_effect=15:1");

        let fx_named = read_pick(&game, &data, "axe.hero_effect=Ethereal Flame:Midas Gold").unwrap();
        assert_eq!(fx_named.picks, [Pick::hero("npc_dota_hero_axe", apply::HERO_EFFECT_SLOT, "15").styled(3)]);

        let fx_comma = read_pick(&game, &data, "axe.hero_effect=15,color=glacial_flow").unwrap();
        assert_eq!(fx_comma.picks, [Pick::hero("npc_dota_hero_axe", apply::HERO_EFFECT_SLOT, "15").styled(13)]);

        let fx_seasonal = read_pick(&game, &data, "axe.hero_effect=826").unwrap();
        assert_eq!(fx_seasonal.picks, [Pick::hero("npc_dota_hero_axe", apply::HERO_EFFECT_SLOT, "826")]);
        assert!(read_pick(&game, &data, "axe.hero_effect=826:1").is_err());
        assert!(read_pick(&game, &data, "axe.hero_effect=826:pyroclastic").is_err());
        assert!(read_pick(&game, &data, "axe.hero_effect=826,color=pyroclastic").is_err());
        assert!(read_pick(&game, &data, "axe.hero_effect=4:1").is_err(), "Self-Made Aura #4 is not colorable");
        assert!(read_pick(&game, &data, "axe.hero_effect=15:17").is_err());
        assert!(read_pick(&game, &data, "axe.hero_effect=15:1,color=pyroclastic").is_err());
        assert!(read_pick(&game, &data, "axe.hero_effect=15,effect=826").is_err());
        assert!(!Place::new(&game, Some("axe"), apply::HERO_EFFECT_SLOT).unwrap().takes_an_effect());

        for (text, style) in [("trail=tb_cyan:0", 0), ("trail=tb_cyan,color=default", 0), ("trail=tb_cyan:5", 5), ("trail=tb_crimson:Midas Gold", 3)] {
            assert_eq!(read_pick(&game, &data, text).unwrap().picks, [Pick::world(trails::SLOT, "tb_footprints").styled(style)], "{text}");
        }
        let fixed = "has a fixed colour and does not take Prismatic colours";
        let unknown = "there is no Prismatic colour 17 (use 0 for default, or 1..=16). See them with: dme items trail";
        for (text, wanted) in [
            ("trail=hellfire:1", format!("Hellfire Footprints {fixed}")),
            ("trail=hellfire:17", format!("Hellfire Footprints {fixed}")),
            ("trail=hellfire:pyroclastic", format!("Hellfire Footprints {fixed}")),
            ("trail=hellfire,color=17", unknown.to_string()),
            ("trail=ethereal_flame:17", unknown.to_string()),
            ("axe.hero_effect=826:1", format!("effect 826 {fixed}")),
            ("axe.hero_effect=826:17", format!("effect 826 {fixed}")),
            ("axe.hero_effect=826,color=pyroclastic", format!("effect 826 {fixed}")),
            ("axe.hero_effect=826,color=17", unknown.to_string()),
            ("axe.hero_effect=15:17", unknown.to_string()),
        ] {
            assert_eq!(read_pick(&game, &data, text).err().unwrap().to_string(), wanted, "{text}");
        }

        let trail_change = apply::Change {
            hero: None,
            slot: trails::SLOT.to_string(),
            default_id: String::new(),
            item_id: "ethereal_flame".to_string(),
            item_name: "Ethereal Flame".to_string(),
            style: 1,
            model: None,
            files: vec![],
        };
        assert_eq!(change_summary(&game, &data, &ef_num.picks[0], &trail_change), "Ethereal Flame (Pyroclastic Flow)");

        let fx_change = apply::Change {
            hero: Some("npc_dota_hero_axe".to_string()),
            slot: apply::HERO_EFFECT_SLOT.to_string(),
            default_id: "1".to_string(),
            item_id: "15".to_string(),
            item_name: "particles/econ/courier/courier_trail_01/courier_trail_01.vpcf".to_string(),
            style: 3,
            model: None,
            files: vec![],
        };
        assert_eq!(change_summary(&game, &data, &fx_named.picks[0], &fx_change), "Ethereal Flame (Midas Gold)");
    }
}
