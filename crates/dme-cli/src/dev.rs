mod effects;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use clap::Subcommand;
use dme_core::apply::{self, Change, Pick};
use dme_core::catalog::{Catalog, Gap};
use dme_core::dota::DotaInstall;
use dme_core::heroes::{HeroFiles, UnitFiles};
use dme_core::items::{self, Item, ItemsGame};
use dme_core::signatures::{self, Signatures};
use dme_core::update::{self, Manifest};
use dme_core::vpk::Archive;
use dme_core::kv3::{self, Compiled};
use dme_core::aseq;
use dme_core::bodies;
use dme_core::engine;
use dme_core::sounds::{self, Sounds};
use dme_core::{fsutil, map_effect, pictures, trails, trees};

use crate::{open_game_archive_and_items, read_items_game_from};

#[derive(Subcommand)]
pub enum DevCommand {
    /// Recompute the checksums stored in a VPK (the game's archive by default).
    CheckVpk {
        /// A `*_dir.vpk` file.
        file: Option<PathBuf>,
    },
    /// Recompute the hash of every file declared in dota.signatures.
    CheckSignatures,
    /// Copy one file out of an archive (the game's by default).
    Extract {
        /// Path inside the archive, such as scripts/items/items_game.txt.
        path: String,
        /// Where to write the copy.
        out: PathBuf,
        /// A `*_dir.vpk` file to read instead of the game's archive.
        #[arg(long, value_name = "VPK")]
        from: Option<PathBuf>,
    },
    /// Print the values of a compiled file that holds them as KeyValues 3: a particle file, a
    /// file of sound events.
    Values {
        /// Path inside the archive, such as particles/ui_mouseactions/selected_ring.vpcf_c.
        path: String,
        /// Print this member of the values alone, such as the name of a sound event.
        #[arg(long)]
        member: Option<String>,
        /// A `*_dir.vpk` file to read instead of the game's archive.
        #[arg(long, value_name = "VPK")]
        from: Option<PathBuf>,
    },
    /// List exactly what differs between the game's item database and the one in a mod package.
    Compare {
        /// The package to compare with. Defaults to the installed mod package.
        package: Option<PathBuf>,
    },
    /// Print one item of the item database as the game stores it.
    Item {
        /// The item's numeric id.
        id: String,
        /// A `*_dir.vpk` file to read instead of the game's archive, such as the mod package.
        #[arg(long, value_name = "VPK")]
        from: Option<PathBuf>,
    },
    /// Count which keys default items and set items use.
    Keys,
    /// Count the keys a default item takes from, and keeps in spite of, the items that can be
    /// picked for its slot.
    CopiedKeys,
    /// Build the item database for every item in every slot, every style and every set, in
    /// memory, and report what happens.
    TryAll,
    /// Show how items describe their alternate styles.
    Styles,
    /// List the files in the game's archive whose path contains a text.
    Find {
        /// Part of a path, such as localization/items_.
        text: String,
        /// The most paths to print.
        #[arg(long, default_value_t = 60)]
        limit: usize,
        /// A VPK file to look in instead of the game's archive, such as a map or the mod package.
        #[arg(long, value_name = "VPK")]
        from: Option<PathBuf>,
    },
    /// Count what the app would offer, and try to read every picture it would show.
    Catalog,
    /// Show how the game describes ability effects that are worn apart from their item.
    Effects,
    /// Read every file of sound events in the game's archive and write it again, to check that
    /// it comes out the same; then say what becomes of the sounds that items change.
    Sounds,
    /// Say where Play puts the bodies that items give heroes, and the models of their forms.
    Bodies,
    /// Round-trip every hero/item model's ASEQ block and verify all online TE_UnitAnimation
    /// sequence alignments (Razor Arcana, DK Persona, CM/PA/WR/Rubick/Zeus Arcanas, Tidehunter,
    /// Pudge); then order the runs and idles of the checked bodies, and list the bodies of items
    /// whose runs and idles stand for other states than the hero's own at the same places.
    Aseq,
    /// Read every particle file in the game's archive whose values are of an earlier version
    /// and write it again, to check that it comes out the same; then verify every emblem, all
    /// 36 curated walk trails, and all colorable hero special effects.
    Particles,
    /// Write one of the game's pictures as a PNG file.
    Picture {
        /// A path in the archive, or a picture's name such as econ/terrain/desert_terrain.
        image: String,
        /// Where to write the PNG.
        out: PathBuf,
    },
    /// Read a file of builds as the Builds page does, and say what the game on this computer
    /// has no name, no picture or no talent for.
    Builds {
        /// The file, as publish/make_numbers.py writes it.
        file: PathBuf,
        /// Show the talents and the builds of one hero, such as axe.
        #[arg(long)]
        hero: Option<String>,
    },
    /// Look a text up in one of the game's name files.
    Name {
        /// A token, such as #DOTA_Item_Desc_Pudge_Arcana_Base.
        token: String,
        /// The name file to look in.
        #[arg(long, default_value = "resource/localization/items_english.txt")]
        file: String,
    },
    /// Make a key to sign releases of the app with. Its secret half goes into a file, and its
    /// public half is printed, to be built into the app.
    UpdateKey {
        /// Where to write the secret key. Keep that file to yourself and out of the repository.
        out: PathBuf,
    },
    /// Describe a release of the app for the app's own updater: write the manifest that goes
    /// online beside the app's file.
    Release {
        /// The app's file of the new version: Dota2ModEnjoyer.exe.
        file: PathBuf,
        /// The https address the file will be downloaded from.
        #[arg(long)]
        url: String,
        /// The version of the release. Left out, it is the version of this tool, which is
        /// built together with the app.
        #[arg(long)]
        version: Option<String>,
        /// The file with the secret key to sign the release with, as `dme dev update-key`
        /// wrote it.
        #[arg(long, value_name = "FILE")]
        key: Option<PathBuf>,
        /// What is new, in a sentence or two, for players to read.
        #[arg(long, conflicts_with = "notes_file")]
        notes: Option<String>,
        /// Read the release notes from a UTF-8 file instead of passing them on the command line.
        #[arg(long, value_name = "FILE", conflicts_with = "notes")]
        notes_file: Option<PathBuf>,
        /// Where to write the manifest.
        #[arg(long, value_name = "FILE", default_value = "update.json")]
        out: PathBuf,
        /// For trying an update out on this computer: the address may then be a plain http
        /// one, or the path of a file. Never for a release that players are to get.
        #[arg(long)]
        trial: bool,
    },
}

impl DevCommand {
    pub fn needs_no_game(&self) -> bool {
        matches!(self, DevCommand::UpdateKey { .. } | DevCommand::Release { .. })
    }
}

pub fn run_without_game(command: DevCommand) -> Result<()> {
    match command {
        DevCommand::UpdateKey { out } => update_key(&out),
        DevCommand::Release { file, url, version, key, notes, notes_file, out, trial } => {
            release(&file, &url, version, key.as_deref(), notes, notes_file.as_deref(), &out, trial)
        }
        _ => bail!("this command needs the game's files"),
    }
}

fn update_key(out: &Path) -> Result<()> {
    if crate::path_exists(out) {
        bail!("{} is there already. The key that releases were signed with must not get lost: move it away first if a new one is what you want", out.display());
    }
    let (public, secret) = update::new_key();
    fsutil::write_atomic(out, format!("{secret}\n").as_bytes()).with_context(|| format!("writing {}", out.display()))?;
    println!("The secret key is in {}.", out.display());
    println!("Keep that file to yourself and out of the repository: whoever has it can sign releases that the app takes.");
    println!("\nThe public key, to be the value of PUBLIC_KEY in crates/dme-core/src/update.rs:\n{public}");
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn release(
    file: &Path,
    url: &str,
    version: Option<String>,
    key: Option<&Path>,
    notes: Option<String>,
    notes_file: Option<&Path>,
    out: &Path,
    trial: bool,
) -> Result<()> {
    let bytes = fsutil::read(file).with_context(|| format!("reading {}", file.display()))?;
    if !update::may_fetch(url, trial) {
        bail!("{url} is not an https address, and the app fetches a new version from nothing else. To try an update out on this computer, add --trial");
    }
    let version = version.unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
    let notes = match (notes, notes_file) {
        (notes, None) => notes,
        (_, Some(path)) => {
            let raw = fsutil::read(path).with_context(|| format!("reading {}", path.display()))?;
            let text = String::from_utf8(raw).with_context(|| format!("{} is not valid UTF-8", path.display()))?;
            Some(text.strip_prefix('\u{feff}').unwrap_or(&text).to_string())
        }
    };
    let notes = notes.map(|notes| notes.trim().to_string()).filter(|notes| !notes.is_empty());
    let mut manifest = Manifest { notes, ..Manifest::describe(&bytes, &version, url) };
    match key {
        Some(key) => {
            let raw = fsutil::read(key).with_context(|| format!("reading {}", key.display()))?;
            let secret = String::from_utf8(raw).with_context(|| format!("{} is not valid UTF-8", key.display()))?;
            let public = manifest.sign(&secret)?;
            println!("Signed with the key whose public half is {public}");
            if !update::PUBLIC_KEY.is_empty() && !update::PUBLIC_KEY.trim().eq_ignore_ascii_case(&public) {
                bail!("that is not the key this build takes releases of: its PUBLIC_KEY is {}", update::PUBLIC_KEY);
            }
        }
        None if trial => println!("Not signed: an app that tries updates out asks for no signature."),
        None if !update::PUBLIC_KEY.is_empty() => bail!("the app is built to take signed releases only: give the secret key with --key"),
        None => println!("Not signed: the app is built to go by the checksum alone."),
    }
    let written = manifest.to_json();
    let read = Manifest::parse(written.as_bytes())?;
    read.check_file(&bytes)?;
    read.check_signature(if trial { "" } else { update::PUBLIC_KEY })?;
    fsutil::write_atomic(out, written.as_bytes())?;
    println!("{written}");
    if trial {
        println!("Written to {}. This is a release for trying updates out on this computer, not one for players:", out.display());
        println!("  the file has to be where the manifest says it is: {url}");
        println!("  an app built while DME_UPDATE_TRIAL named this manifest finds it within 10 seconds, and so does one started with --update-from");
        return Ok(());
    }
    println!("Written to {}. Put it online together with {}:", out.display(), file.display());
    println!("  the file where the manifest says it is: {url}");
    match update::MANIFEST_URL.is_empty() {
        true => println!("  the manifest where the app will ask for it. This build asks nobody: MANIFEST_URL in crates/dme-core/src/update.rs is empty."),
        false => println!("  the manifest where the app asks for it: {}", update::MANIFEST_URL),
    }
    Ok(())
}

pub fn run(dota: &DotaInstall, command: DevCommand) -> Result<()> {
    match command {
        DevCommand::CheckVpk { file } => check_vpk(&file.unwrap_or_else(|| dota.game_archive())),
        DevCommand::CheckSignatures => check_signatures(dota),
        DevCommand::Extract { path, out, from } => extract(&from.unwrap_or_else(|| dota.game_archive()), &path, &out),
        DevCommand::Values { path, member, from } => values(&from.unwrap_or_else(|| dota.game_archive()), &path, member.as_deref()),
        DevCommand::Compare { package } => compare(dota, &package.unwrap_or_else(|| dota.mod_package())),
        DevCommand::Item { id, from } => item(&from.unwrap_or_else(|| dota.game_archive()), &id),
        DevCommand::Keys => keys(dota),
        DevCommand::CopiedKeys => copied_keys(dota),
        DevCommand::TryAll => try_all(dota),
        DevCommand::Styles => styles(dota),
        DevCommand::Catalog => catalog(dota),
        DevCommand::Effects => effects::effects(dota),
        DevCommand::Sounds => sounds(dota),
        DevCommand::Bodies => bodies(dota),
        DevCommand::Aseq => aseq_check(dota),
        DevCommand::Particles => particles(dota),
        DevCommand::Picture { image, out } => picture(dota, &image, &out),
        DevCommand::Find { text, limit, from } => find(&from.unwrap_or_else(|| dota.game_archive()), &text, limit),
        DevCommand::Name { token, file } => name(dota, &token, &file),
        DevCommand::Builds { file, hero } => builds(dota, &file, hero.as_deref()),
        command @ (DevCommand::UpdateKey { .. } | DevCommand::Release { .. }) => run_without_game(command),
    }
}

const KV3_OBJECT: u8 = 9;
const KV3_LONG_ARRAY: u8 = 10;
const KV3_TRUE: u8 = 13;
const KV3_SHORT_ARRAY: u8 = 24;
const VPCF_CONFIGS: &str = "m_controlPointConfigurations";
const VPCF_DRIVERS: &str = "m_drivers";
const VPCF_POINT: &str = "m_iControlPoint";
const VPCF_ENTITY: &str = "m_entityName";
const VPCF_ATTACH_TYPE: &str = "m_iAttachType";
const VPCF_ATTACHMENT_NAME: &str = "m_attachmentName";
const VPCF_PARENT: &str = "parent";
const VPCF_FALLBACK_BOUNDS: &str = "m_bShouldHitboxesFallbackToRenderBounds";

fn verify_fallback_bounds(decoded: &kv3::Kv3Block, path: &str) -> Result<()> {
    let val = decoded.value.get(VPCF_FALLBACK_BOUNDS);
    if decoded.version() < 4 {
        if val != Some(&kv3::Value::Bool(true)) {
            bail!("{path}: KV3 v{} fallback_bounds must be canonical Value::Bool(true), got {val:?}", decoded.version());
        }
    } else if !matches!(val, Some(kv3::Value::Plain(KV3_TRUE) | kv3::Value::Bool(true))) {
        bail!("{path}: KV3 v{} fallback_bounds is not true, got {val:?}", decoded.version());
    }
    Ok(())
}

fn verify_root_drivers(decoded: &kv3::Kv3Block, path: &str) -> Result<()> {
    let expected_arr = if decoded.version() >= 4 { KV3_SHORT_ARRAY } else { KV3_LONG_ARRAY };
    let configs = match decoded.value.get(VPCF_CONFIGS) {
        Some(kv3::Value::Typed(arr_kind, KV3_OBJECT, items)) => {
            if *arr_kind != expected_arr {
                bail!("{path}: KV3 v{} configs array kind is {arr_kind} (expected {expected_arr})", decoded.version());
            }
            items
        }
        Some(kv3::Value::Array(items)) => items,
        other => bail!("{path}: missing {VPCF_CONFIGS}: {other:?}"),
    };
    if configs.is_empty() {
        bail!("{path}: empty {VPCF_CONFIGS}");
    }
    let parent_val = kv3::Value::String(Some(VPCF_PARENT.to_string()));
    for cfg in configs {
        let drivers = match cfg.get(VPCF_DRIVERS) {
            Some(kv3::Value::Typed(arr_kind, KV3_OBJECT, items)) => {
                if *arr_kind != expected_arr {
                    bail!("{path}: KV3 v{} drivers array kind is {arr_kind} (expected {expected_arr})", decoded.version());
                }
                items
            }
            Some(kv3::Value::Array(items)) => items,
            other => bail!("{path}: missing {VPCF_DRIVERS}: {other:?}"),
        };
        let mut found_cp0 = false;
        for driver in drivers {
            let is_cp0 = matches!(driver.get(VPCF_POINT), None | Some(kv3::Value::Plain(kv3::ZERO) | kv3::Value::Int(_, 0)));
            let world_or_custom = driver.get(VPCF_ATTACH_TYPE).and_then(kv3::Value::as_str).is_some_and(|k| {
                k.eq_ignore_ascii_case("PATTACH_WORLDORIGIN") || k.eq_ignore_ascii_case("PATTACH_CUSTOMORIGIN")
            });
            if is_cp0 {
                found_cp0 = true;
                if driver.get(VPCF_ENTITY) != Some(&parent_val) {
                    bail!("{path}: CP0 {VPCF_ENTITY} is {:?} (expected {VPCF_PARENT:?})", driver.get(VPCF_ENTITY));
                }
                let is_hitloc = driver
                    .get(VPCF_ATTACHMENT_NAME)
                    .and_then(kv3::Value::as_str)
                    .is_some_and(|a| a.eq_ignore_ascii_case("attach_hitloc"));
                if is_hitloc {
                    if world_or_custom {
                        bail!("{path}: CP0 attach_hitloc must not be WORLDORIGIN/CUSTOMORIGIN");
                    }
                } else {
                    if driver.get(VPCF_ATTACH_TYPE).is_some() {
                        bail!("{path}: CP0 still has {VPCF_ATTACH_TYPE} = {:?}", driver.get(VPCF_ATTACH_TYPE));
                    }
                    if driver.get(VPCF_ATTACHMENT_NAME).is_some() {
                        bail!("{path}: CP0 still has {VPCF_ATTACHMENT_NAME} = {:?}", driver.get(VPCF_ATTACHMENT_NAME));
                    }
                }
            } else if !world_or_custom {
                if driver.get(VPCF_ENTITY) != Some(&parent_val) {
                    bail!("{path}: secondary entity-bound CP {VPCF_ENTITY} is {:?} (expected {VPCF_PARENT:?})", driver.get(VPCF_ENTITY));
                }
                if let Some(att) = driver.get(VPCF_ATTACHMENT_NAME).and_then(kv3::Value::as_str)
                    && is_on_an_eye(att)
                {
                    bail!("{path}: secondary CP still has {att}");
                }
            }
        }
        if !found_cp0 {
            bail!("{path}: no CP0 driver");
        }
    }
    Ok(())
}

fn is_on_an_eye(attachment: &str) -> bool {
    const EYE: &str = "attach_eye_";
    attachment.get(..EYE.len()).is_some_and(|start| start.eq_ignore_ascii_case(EYE))
}

fn verify_aliased_particles(
    archive: &Archive,
    files: &[dme_core::vpk::NewFile],
    expected_alias_vpcf: &str,
    feet_children: &[&str],
    fallback_bounds: bool,
) -> Result<Vec<u8>> {
    let alias_path = format!("{}_c", dme_core::resource::normal(expected_alias_vpcf));
    if files.is_empty() {
        bail!("must emit aliased root {alias_path}");
    }
    if files[0].0 != alias_path {
        bail!("first output is {}, expected {alias_path}", files[0].0);
    }
    let mut seen = HashSet::new();
    let mut versions = Vec::with_capacity(files.len());
    for (path, data) in files {
        if !seen.insert(path.as_str()) {
            bail!("duplicate output path {path}");
        }
        let compiled = Compiled::parse(data).with_context(|| format!("Compiled::parse failed on {path}"))?;
        let decoded = kv3::decode_block(compiled.data()).with_context(|| format!("kv3::decode_block failed on {path}"))?;
        let encoded = decoded.encode_uncompressed().with_context(|| format!("encode_uncompressed failed on {path}"))?;
        let reread = kv3::decode_block(&encoded).with_context(|| format!("re-decode failed on {path}"))?;
        if reread.value != decoded.value {
            bail!("{path}: KV3 round-trip mismatch");
        }
        if decoded.version() == 5 {
            if compiled.values()? != decoded.value {
                bail!("{path}: v5 Compiled::values mismatch");
            }
        } else if kv3::earlier::read(compiled.data())?.root != decoded.value {
            bail!("{path}: v{} earlier::read mismatch", decoded.version());
        }
        if *path == alias_path {
            verify_root_drivers(&decoded, path)?;
        }
        if fallback_bounds {
            verify_fallback_bounds(&decoded, path)?;
        }
        versions.push(decoded.version());
    }
    for &child in feet_children {
        let child_path = format!("{}_c", dme_core::resource::normal(child));
        if seen.contains(child_path.as_str()) {
            continue;
        }
        let child_bytes = archive
            .read(&child_path)?
            .with_context(|| format!("missing feet child {child_path} in game archive"))?;
        let compiled = Compiled::parse(&child_bytes).with_context(|| format!("Compiled::parse failed on {child_path}"))?;
        let decoded = kv3::decode_block(compiled.data()).with_context(|| format!("kv3::decode_block failed on {child_path}"))?;
        if fallback_bounds {
            verify_fallback_bounds(&decoded, &child_path)?;
        }
    }
    Ok(versions)
}

fn verify_aliased_visuals(
    item: &Item<'_>,
    alias: &str,
    orig_system: &str,
    expected_color: Option<[u8; 3]>,
    label: &str,
) -> Result<()> {
    let alias_norm = dme_core::resource::normal(alias);
    let orig_norm = dme_core::resource::normal(orig_system);
    let creates = item.visuals_of_type("particle_create", true);
    let alias_count = creates
        .iter()
        .filter(|b| {
            b.str("modifier")
                .and_then(|m| std::str::from_utf8(m).ok())
                .is_some_and(|m| dme_core::resource::normal(m) == alias_norm)
        })
        .count();
    if alias_count != 1 {
        bail!("{label}: default {} has {alias_count} particle_create blocks for {alias} (expected 1)", item.id);
    }
    if orig_norm != alias_norm {
        let orig_count = creates
            .iter()
            .filter(|b| {
                b.str("modifier")
                    .and_then(|m| std::str::from_utf8(m).ok())
                    .is_some_and(|m| dme_core::resource::normal(m) == orig_norm)
            })
            .count();
        if orig_count != 0 {
            bail!(
                "{label}: default {} still has {orig_count} unaliased particle_create blocks for {orig_system} (expected 0)",
                item.id
            );
        }
    }
    let cps: Vec<(String, String)> = item
        .visuals_of_type("particle_control_point", true)
        .into_iter()
        .filter(|b| {
            b.str("asset")
                .and_then(|a| std::str::from_utf8(a).ok())
                .is_some_and(|a| dme_core::resource::normal(a) == alias_norm)
        })
        .filter_map(|b| {
            let cp = std::str::from_utf8(b.str("control_point_number")?).ok()?.to_string();
            let pos = std::str::from_utf8(b.str("cp_position")?).ok()?.to_string();
            Some((cp, pos))
        })
        .collect();
    match expected_color {
        Some(rgb) => {
            let expected_rgb = trails::rgb_string(rgb);
            let has_cp15 = cps.iter().any(|(cp, pos)| cp == "15" && pos == &expected_rgb);
            let has_cp16 = cps.iter().any(|(cp, pos)| cp == "16" && pos == "1 0 0");
            if !has_cp15 || !has_cp16 {
                bail!(
                    "{label}: default {} missing CP15={expected_rgb:?} ({has_cp15}) or CP16=\"1 0 0\" ({has_cp16}) for {alias}; got {cps:?}",
                    item.id
                );
            }
        }
        None => {
            if !cps.is_empty() {
                bail!("{label}: fixed-colour default {} unexpectedly has CP overrides for {alias}: {cps:?}", item.id);
            }
        }
    }
    Ok(())
}

fn checked_files(
    archive: &Archive,
    name: &str,
    files: dme_core::Result<Vec<dme_core::vpk::NewFile>>,
    alias: &str,
    feet_children: &[&str],
    fallback_bounds: bool,
) -> dme_core::Result<(Vec<dme_core::vpk::NewFile>, String)> {
    let files = files?;
    let versions = verify_aliased_particles(archive, &files, alias, feet_children, fallback_bounds)
        .map_err(|e| dme_core::Error::format(name, format!("{e:#}")))?;
    let versions: Vec<String> = versions.iter().map(|v| format!("v{v}")).collect();
    let total_bytes: usize = files.iter().map(|(_, data)| data.len()).sum();
    let said = format!("{} file(s) [{}], {total_bytes} B", files.len(), versions.join("+"));
    Ok((files, said))
}

fn particles(dota: &DotaInstall) -> Result<()> {
    use dme_core::kv3::earlier;
    let (archive, bytes) = open_game_archive_and_items(dota)?;
    let paths = archive.paths_in_dir("", Some("vpcf_c"));
    let open = dme_core::vpk::OpenFiles::default();
    let started = Instant::now();
    let (mut same, mut later, mut differ, mut unread) = (0, 0, Vec::new(), Vec::new());
    for path in &paths {
        let bytes = archive.read_keeping_open(path, &open)?.with_context(|| format!("{path} is not in the game's archive"))?;
        let again = Compiled::parse(&bytes).and_then(|compiled| {
            if !earlier::is_earlier(compiled.data()) {
                return Ok(None);
            }
            let written = earlier::read(compiled.data())?.write()?;
            Ok(Some(earlier::unpacked(compiled.data())? == earlier::unpacked(&written)?))
        });
        match again {
            Ok(None) => later += 1,
            Ok(Some(true)) => same += 1,
            Ok(Some(false)) => differ.push(path.clone()),
            Err(error) => unread.push(format!("{path}: {error}")),
        }
    }
    println!(
        "{} particle files in {:.1} s: {same} of an earlier version written again exactly as they were, {} not, {} not read; {later} of the fifth version, not looked at",
        paths.len(),
        started.elapsed().as_secs_f32(),
        differ.len(),
        unread.len()
    );
    for path in differ.iter().take(20) {
        println!("  DIFFERS {path}");
    }
    for line in unread.iter().take(20) {
        println!("  not read: {line}");
    }

    let game = ItemsGame::parse(&bytes)?;
    let names = dme_core::catalog::read_names(&archive);
    let emblems: Vec<&Item<'_>> = game.items().iter().filter(|item| !dme_core::effects::emblem_blocks(&game, item).is_empty()).collect();
    println!("\nEMBLEMS: {} with an effect that shows on a hero", emblems.len());
    let mut failed = differ.len() + unread.len();
    for item in emblems {
        for block in dme_core::effects::emblem_blocks(&game, item) {
            let Some(system) = block.value.as_block().and_then(|block| block.str("modifier")).and_then(|system| std::str::from_utf8(system).ok()) else { continue };
            let path = format!("{}_c", dme_core::resource::normal(system));
            let held = archive.read(&path)?.context("the game does not have it").and_then(|data| Ok(dme_core::effects::held_on_the_hero(&data)?));
            let outcome = match held {
                Ok(None) => "held by the hero, as the game has it".to_string(),
                Ok(Some(file)) => format!("held by the item that creates it: Play gives it to the hero ({} bytes)", file.len()),
                Err(error) => {
                    failed += 1;
                    format!("FAILED: {error:#}")
                }
            };
            println!("  {:>5} {}: {outcome}\n        {path}", item.id, item.name.unwrap_or(item.id));
        }
    }

    let colorable_trails = trails::TRAILS.iter().filter(|t| t.is_colorable()).count();
    println!(
        "\nWALK TRAILS: {} curated trails ({colorable_trails} Prismatic-colorable, {} fixed)",
        trails::TRAILS.len(),
        trails::TRAILS.len() - colorable_trails
    );
    let mut trail_packed_total = 0usize;
    let mut trail_ok = 0usize;
    for trail in trails::TRAILS {
        let outcome = if !trail.is_there(&archive) {
            failed += 1;
            "FAILED: compiled particle file(s) missing".to_string()
        } else {
            match checked_files(&archive, trail.id, trail.files(&archive), &trail.alias_system(), trail.feet_children, trail.fallback_bounds) {
                Ok((files, said)) => {
                    trail_ok += 1;
                    trail_packed_total += files.len();
                    let kind = if trail.is_colorable() { "prismatic" } else { "fixed" };
                    let feet = if trail.feet_children.is_empty() {
                        String::new()
                    } else {
                        format!(", {} feet child", trail.feet_children.len())
                    };
                    format!("ok ({kind}, {said}{feet}) -> {}", files[0].0)
                }
                Err(error) => {
                    failed += 1;
                    format!("FAILED: {error:#}")
                }
            }
        };
        println!("  {:<22} {:<30} {outcome}", trail.id, trail.name);
    }
    println!(
        "WALK TRAILS SUMMARY: {trail_ok}/{} verified ({trail_packed_total} packed .vpcf_c files)",
        trails::TRAILS.len()
    );

    let colorable_fx: Vec<&items::AttachedEffect<'_>> = game
        .attached_effects()
        .iter()
        .filter(|effect| trails::is_colorable_attached_effect(effect))
        .collect();
    println!(
        "\nCOLORABLE HERO EFFECTS: {} entries in attribute_controlled_attached_particles",
        colorable_fx.len()
    );
    let mut fx_ok = 0usize;
    let mut fx_skipped_unoffered = 0usize;
    let mut fx_packed_total = 0usize;
    for effect in &colorable_fx {
        let label = names.get(&format!("Attrib_Particle{}", effect.id));
        let orig_path = format!("{}_c", dme_core::resource::normal(effect.system));
        if !archive.contains(&orig_path) {
            if let Some(name) = label {
                failed += 1;
                println!("  {:>4} {:<30} FAILED: named effect missing {orig_path}", effect.id, name);
            } else {
                fx_skipped_unoffered += 1;
                println!("  {:>4} {:<30} skipped (unnamed & not in archive: {orig_path})", effect.id, "(unnamed)");
            }
            continue;
        }
        let feet_children = trails::hero_fx_feet_children(effect.id);
        let fallback_bounds = !feet_children.is_empty();
        let files = trails::hero_fx_files(&archive, effect);
        let outcome = match checked_files(&archive, effect.system, files, &trails::hero_fx_alias(effect.id), feet_children, fallback_bounds) {
            Ok((files, said)) => {
                fx_ok += 1;
                fx_packed_total += files.len();
                let rgb = trails::default_color_for_attached(effect);
                format!("ok ({said}, rgb={}) -> {}", trails::rgb_string(rgb), files[0].0)
            }
            Err(error) => {
                failed += 1;
                format!("FAILED: {error:#}")
            }
        };
        println!("  {:>4} {:<30} {outcome}", effect.id, label.unwrap_or("(unnamed)"));
    }
    println!(
        "COLORABLE HERO EFFECTS SUMMARY: {fx_ok}/{} verified ({fx_packed_total} packed .vpcf_c files, {fx_skipped_unoffered} unnamed missing from archive)",
        colorable_fx.len()
    );

    if failed > 0 {
        bail!("{failed} files FAILED");
    }
    Ok(())
}

fn sounds(dota: &DotaInstall) -> Result<()> {
    let (archive, bytes) = open_game_archive_and_items(dota)?;
    let paths = archive.paths_in_dir("soundevents/", Some("vsndevts_c"));
    let open = dme_core::vpk::OpenFiles::default();
    let (mut same, mut differ, mut unread) = (0, Vec::new(), Vec::new());
    for path in &paths {
        let bytes = archive.read_keeping_open(path, &open)?.with_context(|| format!("{path} is not in the game's archive"))?;
        let again = Compiled::parse(&bytes).and_then(|compiled| {
            let written = compiled.with_values(&compiled.values()?)?;
            let before = kv3::unpacked(compiled.data())?;
            let after = kv3::unpacked(Compiled::parse(&written)?.data())?;
            Ok((before, after))
        });
        match again {
            Ok((before, after)) => {
                let unpacked_numbers = |numbers: &[u32; 25]| numbers.iter().enumerate().filter(|(field, _)| ![0, 1, 8, 14, 16].contains(field)).map(|(_, number)| *number).collect::<Vec<_>>();
                if unpacked_numbers(&before.0) == unpacked_numbers(&after.0) && before.1 == after.1 && before.2 == after.2 {
                    same += 1;
                } else {
                    differ.push(path.clone());
                }
            }
            Err(error) => unread.push(format!("{path}: {error}")),
        }
    }
    println!("{} files of sound events: {same} written again exactly as they were, {} not, {} not read", paths.len(), differ.len(), unread.len());
    for path in differ.iter().take(20) {
        println!("  DIFFERS {path}");
    }
    for line in unread.iter().take(20) {
        println!("  not read: {line}");
    }

    let started = Instant::now();
    let heroes_sounds = Sounds::read(&archive)?;
    println!("\nThe heroes' files: {} events, read in {:.1} s", heroes_sounds.event_count(), started.elapsed().as_secs_f32());
    let game = ItemsGame::parse(&bytes)?;
    let (mut items, mut done, mut layers_done, mut failed, mut parity_dropped) = (0, 0, 0, 0, 0);
    let mut left: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for item in game.items().iter().filter(|item| !item.heroes.is_empty() && !item.is_default()) {
        let mut swaps = sounds::all_swaps(item);
        let (extra_swaps, layers) = sounds::companion_edits(&swaps, &[]);
        swaps.extend(extra_swaps);
        if swaps.is_empty() && layers.is_empty() {
            continue;
        }
        items += 1;
        match heroes_sounds.files_for_edits(&swaps, &layers) {
            Ok(made) => {
                done += made.done.len();
                layers_done += made.layers_done.len();
                for (swap, why) in made.left {
                    left.entry(why).or_default().push(format!("{} ({}): {} to {}", item.name.unwrap_or(item.id), item.id, swap.from, swap.to));
                }
                for (layer, why) in made.layers_left {
                    left.entry(why).or_default().push(format!("{} ({}): layer {} on {}", item.name.unwrap_or(item.id), item.id, layer.add, layer.on));
                }
                match Sounds::read_for_edits(&archive, &swaps, &layers, item.heroes.iter().copied())
                    .and_then(|targeted| targeted.into_files_for_edits(&swaps, &layers))
                {
                    Ok(targeted_made) if targeted_made.done != made.done || targeted_made.layers_done != made.layers_done => {
                        parity_dropped += made.done.len().saturating_sub(targeted_made.done.len()).max(1);
                        failed += 1;
                        println!(
                            "  FAILED read_for_edits parity {} ({}): full={}/{}, targeted={}/{}",
                            item.name.unwrap_or(item.id),
                            item.id,
                            made.done.len(),
                            made.layers_done.len(),
                            targeted_made.done.len(),
                            targeted_made.layers_done.len()
                        );
                    }
                    Ok(_) => {}
                    Err(error) => {
                        failed += 1;
                        println!("  FAILED read_for_edits {} ({}): {error}", item.name.unwrap_or(item.id), item.id);
                    }
                }
            }
            Err(error) => {
                failed += 1;
                println!("  FAILED {} ({}): {error}", item.name.unwrap_or(item.id), item.id);
            }
        }
    }
    println!(
        "{items} items of heroes change sounds: {done} swaps and {layers_done} layers made (read_for_edits dropped {parity_dropped}), {} left out, {failed} items FAILED",
        left.values().map(Vec::len).sum::<usize>()
    );
    for (why, lines) in &left {
        println!("  {} left out because {why}:", lines.len());
        for line in lines.iter().take(12) {
            println!("    {line}");
        }
    }
    if !differ.is_empty() || failed > 0 {
        bail!("{} files of sound events are not written back as they were, and {failed} items FAILED", differ.len());
    }
    Ok(())
}

fn aseq_check(dota: &DotaInstall) -> Result<()> {
    let (archive, items) = open_game_archive_and_items(dota)?;
    let open = dme_core::vpk::OpenFiles::default();
    let started = Instant::now();
    let mut paths: Vec<String> = Vec::new();
    for dir in ["models/heroes/", "models/items/", "particles/models/heroes/"] {
        paths.extend(archive.paths_in_dir(dir, Some("vmdl_c")));
    }
    paths.sort();
    paths.dedup();
    let (mut ok, mut skipped, mut failed) = (0usize, 0usize, Vec::new());
    for path in &paths {
        let Some(bytes) = archive.read_keeping_open(path, &open)? else { continue };
        match aseq::round_trip_aseq(&bytes) {
            Ok(true) => ok += 1,
            Ok(false) => skipped += 1,
            Err(error) => failed.push(format!("{path}: {error}")),
        }
    }
    println!(
        "{} hero/item models scanned in {:.1} s: {ok} ASEQ round-tripped exact, {skipped} skipped (no ASEQ/v1), {} FAILED",
        paths.len(),
        started.elapsed().as_secs_f32(),
        failed.len()
    );
    for line in failed.iter().take(20) {
        println!("  FAILED {line}");
    }

    let mut align_failed = 0usize;
    let aligned_paths = aseq::aligned_model_paths();
    println!("\nOnline TE_UnitAnimation alignments ({} models):", aligned_paths.len());
    for source in &aligned_paths {
        let compiled = format!("{source}_c");
        let Some(bytes) = archive.read_keeping_open(&compiled, &open)? else {
            println!("  FAILED {source}: missing from archive");
            align_failed += 1;
            continue;
        };
        match aseq::align_model_for_online(source, &bytes) {
            Ok(Some(patched)) => {
                let rt_ok = aseq::round_trip_aseq(&patched).unwrap_or(false);
                let idempotent = matches!(aseq::align_model_for_online(source, &patched), Ok(None));
                let atk = aseq::activity_variants(&patched, "ACT_DOTA_ATTACK").unwrap_or_default();
                let die = aseq::activity_variants(&patched, "ACT_DOTA_DIE").unwrap_or_default();
                let preview: Vec<&str> = if !atk.is_empty() {
                    atk.iter().take(3).map(String::as_str).collect()
                } else {
                    die.iter().take(3).map(String::as_str).collect()
                };
                if !rt_ok || !idempotent {
                    println!("  FAILED {source}: rt_ok={rt_ok}, idempotent={idempotent}");
                    align_failed += 1;
                } else {
                    println!("  ok {source} ({} -> {} B) var[0..3]={preview:?}", bytes.len(), patched.len());
                }
            }
            Ok(None) => {
                println!("  FAILED {source}: alignment rule made no change");
                align_failed += 1;
            }
            Err(error) => {
                println!("  FAILED {source}: {error}");
                align_failed += 1;
            }
        }
    }

    let game = ItemsGame::parse(&items)?;
    let heroes = HeroFiles::read(&archive);
    let hero_model = |hero: &str| heroes.model(hero).map(str::to_string);
    let exists = |model: &str| archive.contains(&format!("{}_c", dme_core::resource::normal(model)));
    let mut bodies_of: BTreeMap<(String, String), Vec<&str>> = BTreeMap::new();
    for item in game.items().iter().filter(|item| !item.heroes.is_empty() && !item.is_default()) {
        for swap in bodies::all_swaps(item) {
            for placed in bodies::placements(&[swap], &hero_model, &exists).0 {
                let ids = bodies_of.entry((dme_core::resource::normal(&placed.at), dme_core::resource::normal(&placed.model))).or_default();
                if !ids.contains(&item.id) {
                    ids.push(item.id);
                }
            }
        }
    }
    let (mut wrong_bodies, mut ordered) = (0usize, 0usize);
    println!("\nRuns and idles of {} bodies beside the heroes' own, place by place:", bodies_of.len());
    for ((own, body), ids) in &bodies_of {
        let (Some(own_file), Some(file)) = (archive.read_keeping_open(&format!("{own}_c"), &open)?, archive.read_keeping_open(&format!("{body}_c"), &open)?) else { continue };
        let file = aseq::align_model_for_online(body, &file)?.unwrap_or(file);
        let before = aseq::wrong_loops(&own_file, &file)?.len();
        let aligned = aseq::align_loops(body, own, &own_file, &file)?;
        if aseq::has_checked_loops(body, own) {
            let settled = matches!(&aligned, Some(file) if aseq::round_trip_aseq(file).unwrap_or(false) && matches!(aseq::align_loops(body, own, &own_file, file), Ok(None)));
            if settled {
                ordered += 1;
            } else {
                println!("  FAILED {body}: its runs and idles were not put in order");
            }
        }
        let wrong = aseq::wrong_loops(&own_file, aligned.as_ref().unwrap_or(&file))?;
        if aligned.is_some() {
            println!("  ordered {body}: {before} places with another state, {} left", wrong.len());
        }
        if !wrong.is_empty() {
            wrong_bodies += 1;
            println!("  {body} ({}):", ids.join(", "));
            for line in wrong {
                println!("    {line}");
            }
        }
    }
    println!("{ordered} of {} checked bodies ordered; {wrong_bodies} bodies have another state somewhere, with a sequence for the hero's own state elsewhere", aseq::CHECKED_LOOPS.len());
    align_failed += aseq::CHECKED_LOOPS.len() - ordered;
    if !failed.is_empty() || align_failed > 0 {
        bail!("{} ASEQ round-trips and {align_failed} alignments FAILED", failed.len());
    }
    Ok(())
}

fn bodies(dota: &DotaInstall) -> Result<()> {
    let (archive, bytes) = open_game_archive_and_items(dota)?;
    let game = ItemsGame::parse(&bytes)?;
    let heroes = HeroFiles::read(&archive);
    let hero_model = |hero: &str| heroes.model(hero).map(str::to_string);
    let exists = |model: &str| archive.contains(&format!("{}_c", dme_core::resource::normal(model)));
    let (mut items, mut done, mut cycles_fixed, mut cycles_failed) = (0, 0, 0, 0);
    let mut left: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    let open = dme_core::vpk::OpenFiles::default();
    for item in game.items().iter().filter(|item| !item.heroes.is_empty() && !item.is_default()) {
        let swaps = bodies::all_swaps(item);
        if swaps.is_empty() {
            continue;
        }
        items += 1;
        for swap in swaps {
            let (placed, not) = bodies::placements(std::slice::from_ref(&swap), &hero_model, &exists);
            for entry in &placed {
                let from = format!("{}_c", dme_core::resource::normal(&entry.model));
                let to = format!("{}_c", dme_core::resource::normal(&entry.at));
                if let Some(data) = archive.read_keeping_open(&from, &open)? {
                    let mut files = vec![(to, data)];
                    match bodies::break_reference_cycles_in_archive(&mut files, &archive, &open) {
                        Ok(n) => cycles_fixed += n,
                        Err(error) => {
                            cycles_failed += 1;
                            println!("  FAILED cycle redirect {} ({}): {error}", item.name.unwrap_or(item.id), item.id);
                        }
                    }
                }
            }
            done += placed.len();
            for (swap, why) in not {
                left.entry(why).or_default().push(format!("{} ({}): {} to {}", item.name.unwrap_or(item.id), item.id, swap.from, swap.model));
            }
        }
    }
    println!("{items} items of heroes swap a body: {done} of their swaps are put in place ({cycles_fixed} self/reverse-referencing models redirected, {cycles_failed} failed), {} left out", left.values().map(Vec::len).sum::<usize>());
    for (why, lines) in &left {
        println!("  {} left out because {why}:", lines.len());
        for line in lines.iter().take(12) {
            println!("    {line}");
        }
    }
    if cycles_failed > 0 {
        bail!("{cycles_failed} self/reverse-referencing body models FAILED to redirect");
    }
    Ok(())
}

fn picture(dota: &DotaInstall, image: &str, out: &Path) -> Result<()> {
    let archive = Archive::open(&dota.game_archive())?;
    let path = if image.ends_with(".vtex_c") { image.to_string() } else { pictures::archive_path(image) };
    let file = archive.read(&path)?.with_context(|| format!("{path} is not in the game's archive"))?;
    let texture = pictures::read_texture(&file)?;
    println!(
        "{path}: {} by {}, format {}{}, {} bytes of pixel data{}",
        texture.width,
        texture.height,
        texture.format,
        if texture.luma_chroma { " (brightness and color differences)" } else { "" },
        texture.data.len(),
        texture.true_size.map(|(width, height)| format!(", the picture in it is {width} by {height}")).unwrap_or_default()
    );
    let picture = pictures::decode(&file)?;
    fsutil::write_atomic(out, &picture.to_png()).with_context(|| format!("writing {}", out.display()))?;
    println!("written to {}", out.display());
    Ok(())
}

fn catalog(dota: &DotaInstall) -> Result<()> {
    let started = Instant::now();
    let archive = Archive::open(&dota.game_archive())?;
    let catalog = Catalog::load(&archive)?;
    println!("catalog read in {} ms", started.elapsed().as_millis());

    let mut kinds: BTreeMap<&str, (usize, usize, Vec<String>)> = BTreeMap::new();
    let mut wanted: BTreeSet<&str> = BTreeSet::new();
    let mut count = |kind: &'static str, name: &str, picture: Option<&String>| {
        let (all, with_picture, without) = kinds.entry(kind).or_default();
        *all += 1;
        match picture {
            Some(_) => *with_picture += 1,
            None if without.len() < 4 => without.push(name.to_string()),
            None => {}
        }
    };
    let mut styled = 0;
    let mut slots = |kind: &'static str, slots: &[dme_core::catalog::Slot], count: &mut dyn FnMut(&'static str, &str, Option<&String>)| {
        for slot in slots {
            let (default, kind, styles) = if slot.is_for_effects() { ("abilities", "effects", "effect styles") } else { ("defaults", kind, "styles") };
            count(default, &slot.default.name, slot.default.picture.as_ref());
            for entry in &slot.items {
                count(kind, &entry.name, entry.picture.as_ref());
                styled += usize::from(!entry.styles.is_empty() && !slot.is_for_effects());
                for style in &entry.styles {
                    count(styles, &format!("{} / {}", entry.name, style.name), style.picture.as_ref());
                }
            }
        }
    };
    for hero in &catalog.heroes {
        count("heroes", &hero.name, hero.picture.as_ref());
        for set in &hero.sets {
            count("sets", &set.name, set.picture.as_ref());
        }
        slots("hero items", &hero.slots, &mut count);
    }
    slots("world items", &catalog.world, &mut count);
    for hero in &catalog.heroes {
        wanted.extend(hero.picture.as_deref());
        wanted.extend(hero.sets.iter().filter_map(|set| set.picture.as_deref()));
    }
    let all_slots = catalog.heroes.iter().flat_map(|hero| &hero.slots).chain(&catalog.world);
    for slot in all_slots {
        wanted.extend(slot.default.picture.as_deref());
        for entry in &slot.items {
            wanted.extend(entry.picture.as_deref());
            wanted.extend(entry.styles.iter().filter_map(|style| style.picture.as_deref()));
        }
    }

    let hero_slots = || catalog.heroes.iter().flat_map(|hero| &hero.slots);
    let for_effects = hero_slots().filter(|slot| slot.is_for_effects()).count();
    let heroes_with_effects = catalog.heroes.iter().filter(|hero| hero.slots.iter().any(|slot| slot.is_for_effects())).count();
    println!(
        "{} heroes with {} slots, {} world slots, {styled} items with styles",
        catalog.heroes.len(),
        hero_slots().count() - for_effects,
        catalog.world.len()
    );
    let effects = || hero_slots().filter(|slot| slot.is_for_effects()).flat_map(|slot| &slot.items);
    println!(
        "{for_effects} slots for the effects of abilities, of {heroes_with_effects} heroes, with {} choices, {} of them with styles",
        effects().count(),
        effects().filter(|entry| !entry.styles.is_empty()).count()
    );
    let hero_effects = hero_slots().map(|slot| slot.effects.len()).max().unwrap_or(0);
    let courier_effects = catalog.world.iter().map(|slot| slot.effects.len()).max().unwrap_or(0);
    let made_for_couriers = catalog.world.iter().flat_map(|slot| &slot.effects).filter(|effect| effect.for_couriers).count();
    let colorable_hero_fx = catalog.hero_effects.iter().filter(|effect| effect.colorable).count();
    let overlays = catalog.world.iter().filter(|slot| slot.group() == dme_core::catalog::Group::HeroOverlays).count();
    println!(
        "{hero_effects} effects to put on what a hero wears, {courier_effects} on a courier; {made_for_couriers} of them are made for couriers; {} whole-hero special effects ({colorable_hero_fx} Prismatic-colorable); {overlays} hero-overlay world slots",
        catalog.hero_effects.len()
    );
    if let Some(why) = &catalog.unread {
        println!("WARNING: a file could not be read, so what is said below of gone and moved files is not complete: {why}");
    }
    let entries = || hero_slots().chain(&catalog.world).flat_map(|slot| &slot.items);
    let with_gap = |gap: Gap| entries().filter(|entry| entry.gaps.contains(&gap)).count();
    let event_gaps = catalog.world.iter().filter(|slot| slot.is_for_an_event()).flat_map(|slot| &slot.items).filter(|entry| entry.gaps.contains(&Gap::Files)).count();
    println!(
        "{} choices name a file the game no longer has, or one such a file is made of ({event_gaps} of them effects of events); {} map effects have checkered fog",
        with_gap(Gap::Files),
        with_gap(Gap::Checkered)
    );
    let owners = std::iter::once((None, catalog.world.as_slice())).chain(catalog.heroes.iter().map(|hero| (Some(hero), hero.slots.as_slice())));
    for (hero, slots) in owners {
        let owner = hero.map_or("World", |hero| hero.name.as_str());
        for slot in slots {
            for entry in slot.items.iter().filter(|entry| !entry.gaps.is_empty()) {
                let sets = hero.map_or(Vec::new(), |hero| hero.sets.iter().filter(|set| set.pieces.iter().any(|piece| piece.slot == slot.id && piece.item == entry.id)).map(|set| set.name.as_str()).collect());
                let in_sets = if sets.is_empty() { String::new() } else { format!(", in the set {}", sets.join(", ")) };
                println!("  {owner} · {}: {} {:?}{in_sets}", slot.name, entry.name, entry.gaps);
            }
        }
    }
    let mut lost_kinds = Counter::default();
    for file in &catalog.lost_files {
        lost_kinds.add(file.rsplit('.').next().unwrap_or_default().as_bytes());
    }
    println!("{} files they name are gone from the game:", catalog.lost_files.len());
    lost_kinds.print("of the kinds");
    for file in &catalog.lost_files {
        println!("  {file}");
    }
    println!("{} files they name are in another folder than the one named, and go in the package under the name they are asked for by:", catalog.moved_files.len());
    for (named, there) in &catalog.moved_files {
        println!("  {named}  <-  {there}");
    }
    for hero in &catalog.heroes {
        for slot in hero.slots.iter().filter(|slot| !slot.shared_with.is_empty()) {
            let others: Vec<&str> = slot.shared_with.iter().map(|other| other.name.as_str()).collect();
            println!("{}'s {} has a default item ({}) that it shares with: {}", hero.name, slot.name, slot.default.id, others.join(", "));
        }
    }
    let names: Vec<&str> = catalog.heroes.iter().map(|hero| hero.name.as_str()).collect();
    println!("heroes: {} ... {}", names.iter().take(6).copied().collect::<Vec<_>>().join(", "), names.last().copied().unwrap_or_default());
    let world: Vec<String> = catalog.world.iter().map(|slot| format!("{} ({})", slot.name, slot.items.len())).collect();
    println!("world: {}", world.join(", "));

    let mut slot_names: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    let mut twice = Vec::new();
    for hero in &catalog.heroes {
        let mut seen = BTreeSet::new();
        for slot in &hero.slots {
            if !slot.is_for_effects() {
                *slot_names.entry((&slot.id, &slot.name)).or_default() += 1;
            }
            if !seen.insert(slot.name.as_str()) {
                twice.push(format!("{} has two called {}", hero.name, slot.name));
            }
        }
    }
    let listed: Vec<String> = slot_names.iter().map(|((id, name), heroes)| format!("{id} is {name:?} ({heroes})")).collect();
    println!("\nhero slots: {}", listed.join(", "));
    println!("slot names a hero has twice: {}", if twice.is_empty() { "none".to_string() } else { twice.join("; ") });

    let mut rare: Vec<[usize; 3]> = vec![[0; 3]; catalog.rarities.len() + 1];
    let mut tally = |rarity: Option<usize>, kind: usize| rare[rarity.unwrap_or(catalog.rarities.len())][kind] += 1;
    for slot in catalog.heroes.iter().flat_map(|hero| &hero.slots).chain(&catalog.world) {
        let kind = if slot.is_for_effects() { 2 } else { 0 };
        slot.items.iter().for_each(|entry| tally(entry.rarity, kind));
    }
    catalog.heroes.iter().flat_map(|hero| &hero.sets).for_each(|set| tally(set.rarity, 1));
    println!("\n{:<12} {:>7} {:>7} {:>8}   colour", "rarity", "items", "sets", "effects");
    for (place, [items, sets, effects]) in rare.iter().enumerate() {
        let (name, colour) = match catalog.rarities.get(place) {
            Some(rarity) => (rarity.name.as_str(), format!("#{:02x}{:02x}{:02x}", rarity.color[0], rarity.color[1], rarity.color[2])),
            None => ("(none)", String::new()),
        };
        println!("{name:<12} {items:>7} {sets:>7} {effects:>8}   {colour}");
    }

    println!("\n{:<12} {:>7} {:>13}   examples without one", "", "listed", "with picture");
    for (kind, (all, with_picture, without)) in &kinds {
        println!("{kind:<12} {all:>7} {with_picture:>13}   {}", without.join("; "));
    }

    let wanted: Vec<&str> = wanted.into_iter().collect();
    let started = Instant::now();
    let next = AtomicUsize::new(0);
    let results = Mutex::new((Counter::default(), Counter::default(), Vec::new()));
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                let open = dme_core::vpk::OpenFiles::default();
                while let Some(path) = wanted.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let outcome = archive.read_keeping_open(path, &open).map_err(anyhow::Error::from).and_then(|file| {
                        let file = file.context("the file is not in the archive")?;
                        let texture = pictures::read_texture(&file)?;
                        let stored = format!("format {}{}", texture.format, if texture.luma_chroma { " as brightness and color differences" } else { "" });
                        let picture = pictures::decode(&file).map_err(|error| anyhow::anyhow!("{stored}: {error}"))?;
                        Ok((stored, picture.width, picture.height))
                    });
                    let mut results = results.lock().unwrap_or_else(PoisonError::into_inner);
                    match outcome {
                        Ok((stored, width, height)) => {
                            results.0.add(stored.as_bytes());
                            results.1.add(format!("{width}x{height}").as_bytes());
                        }
                        Err(error) => results.2.push(format!("{path}: {error}")),
                    }
                }
            });
        }
    });
    let (formats, sizes, mut failures) = results.into_inner().unwrap_or_else(PoisonError::into_inner);
    failures.sort();
    println!(
        "\n{} different pictures read in {:.1} s: {} could not be read",
        wanted.len(),
        started.elapsed().as_secs_f32(),
        failures.len()
    );
    formats.print("how the pictures are stored");
    sizes.print_top("their sizes", 12);
    let mut reasons = Counter::default();
    for failure in &failures {
        reasons.add(failure.rsplit(": ").next().unwrap_or_default().as_bytes());
    }
    if !failures.is_empty() {
        reasons.print("why pictures could not be read");
        for failure in failures.iter().take(12) {
            println!("  {failure}");
        }
    }
    Ok(())
}

fn find(vpk: &Path, text: &str, limit: usize) -> Result<()> {
    let archive = Archive::open(vpk)?;
    let found = find_matches(&archive, text);
    for (path, size, part) in found.iter().take(limit) {
        println!("{size:>10}  {part}  {path}");
    }
    let parts: BTreeSet<&str> = found.iter().map(|(.., part)| part.as_str()).collect();
    println!("{} of {} files in {} have {text:?} in their path", found.len(), archive.len(), vpk.display());
    println!("they are in these parts of the archive: {}", parts.into_iter().collect::<Vec<_>>().join(" "));
    Ok(())
}

fn find_matches(archive: &Archive, text: &str) -> Vec<(String, usize, String)> {
    let needle = text.to_ascii_lowercase().replace('\\', "/");
    let part = |entry: &dme_core::vpk::Entry| if entry.is_embedded() { "dir".to_string() } else { format!("{:03}", entry.archive_index()) };
    let mut found: Vec<(String, usize, String)> = archive
        .entries()
        .iter()
        .filter_map(|entry| {
            let path = archive.path_of(entry);
            let mut normalized = path.to_ascii_lowercase();
            if normalized.contains('\\') {
                normalized = normalized.replace('\\', "/");
            }
            normalized.contains(&needle).then(|| (path, entry.size(), part(entry)))
        })
        .collect();
    found.sort();
    found
}

fn builds(dota: &DotaInstall, file: &Path, hero: Option<&str>) -> Result<()> {
    use dme_core::builds::{Build, Builds, GameTexts, POINT_LEVELS, item_picture, skill_picture, win_rate};
    use dme_core::draft::Rank;

    let bytes = fsutil::read(file).with_context(|| format!("{} could not be read", file.display()))?;
    let builds = Builds::parse(&bytes)?;
    let archive = Archive::open(&dota.game_archive())?;
    let texts = GameTexts::read(&archive);
    let has = |path: &str| archive.contains(path);

    let (mut items, mut skills, mut strangers) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    let mut count = 0;
    for (id, of_hero) in builds.all() {
        count += of_hero.len();
        let own: Vec<&str> = texts.talents(id).iter().map(|talent| talent.id.as_str()).collect();
        for build in of_hero {
            items.extend(build.start.iter().chain(&build.items).map(|bought| bought.item.as_str()));
            strangers.extend(build.talents.iter().filter(|taken| build.share(taken.matches) >= 5.0 && !own.iter().any(|talent| talent.eq_ignore_ascii_case(&taken.talent))).map(|taken| format!("{id}: {}", taken.talent)));
        }
    }
    let is_talent = |skill: &str| skill.to_ascii_lowercase().starts_with("special_bonus");
    skills.extend(builds.all_orders().flat_map(|(_, order)| order.skills.iter().map(String::as_str)).filter(|skill| !is_talent(skill)));
    items.extend(builds.all_against().map(|(_, item, _)| item));
    items.extend(builds.all_pro_builds().flat_map(|(_, pro)| pro.items.iter().map(|item| item.item.as_str())));
    let mut out_of_tier = BTreeSet::new();
    for (_, neutral) in builds.all_neutral_builds() {
        for taken in &neutral.tiers {
            let game = texts.neutral_tiers().iter().find(|tier| tier.tier == taken.tier);
            for (name, _) in taken.trinkets.iter().chain(&taken.enhancements) {
                items.insert(name.as_str());
                if !game.is_some_and(|game| game.trinkets.iter().chain(&game.enhancements).any(|known| known.eq_ignore_ascii_case(name))) {
                    out_of_tier.insert(format!("tier {}: {name}", taken.tier));
                }
            }
        }
    }
    let heroes: Vec<&str> = builds.all().map(|(id, _)| id).collect();
    println!("{count} builds of {} heroes, patch {}, naming {} items and {} skills", heroes.len(), builds.patch, items.len(), skills.len());
    let (orders, against) = (builds.all_orders().count(), builds.all_against().count());
    println!("{orders} orders of skills and {against} items bought more often against a hero, from {} single matches", builds.sampled);
    let (mut with_pros, mut bottles, mut pro_items) = (BTreeSet::new(), BTreeSet::new(), 0);
    for (id, of_hero) in builds.all() {
        for build in of_hero {
            for pro in builds.pro_core(id, build, &texts) {
                with_pros.insert(format!("{id} {}", build.role.name()));
                pro_items += 1;
                if pro.item == "item_bottle" {
                    bottles.insert(format!("{id} {}", build.role.name()));
                }
            }
        }
    }
    println!(
        "what pros buy: {} roles of heroes, from {} pro matches of {}; it adds {pro_items} items to the core of {} builds' roles; a Bottle to: {}",
        builds.all_pro_builds().count(),
        builds.pro_matches,
        builds.pro_source,
        with_pros.len(),
        bottles.into_iter().collect::<Vec<_>>().join(", ")
    );
    let every_role = builds.all_neutral_builds().filter(|(_, neutral)| neutral.role.is_none()).count();
    println!(
        "neutral items: {} roles of {} heroes, {every_role} of them of every role, from {} pro matches of patch {}, from {}; the game has {} tiers ({})",
        builds.all_neutral_builds().count() - every_role,
        builds.all_neutral_builds().map(|(id, _)| id).collect::<BTreeSet<_>>().len(),
        builds.neutral_matches,
        builds.neutral_patch,
        builds.neutral_source,
        texts.neutral_tiers().len(),
        texts.neutral_tiers().iter().map(|tier| format!("{} at minute {}: {} trinkets, {} enhancements", tier.tier, tier.minute, tier.trinkets.len(), tier.enhancements.len())).collect::<Vec<_>>().join("; ")
    );
    let (all, known) = (&builds, &texts);
    let no_order: BTreeSet<String> = all.all().flat_map(|(id, of_hero)| of_hero.iter().filter(move |build| all.order(id, build.role).is_none()).map(move |build| format!("{id} {}", build.role.name()))).collect();
    let odd_points: BTreeSet<String> = builds
        .all_orders()
        .flat_map(|(id, order)| order.skills.iter().filter(move |skill| is_talent(skill) && !known.talents(id).iter().any(|talent| talent.id.eq_ignore_ascii_case(skill))).map(move |skill| format!("{id}: {skill}")))
        .collect();
    let list = |what: &str, missing: Vec<String>| {
        println!("{what}: {}{}", missing.len(), if missing.is_empty() { String::new() } else { format!(" ({})", missing.join(", ")) });
    };
    list("items the game has no name for", items.iter().filter(|item| !texts.names(item)).map(|item| item.to_string()).collect());
    list("items the game has no picture for", items.iter().filter(|item| !has(&item_picture(item))).map(|item| item.to_string()).collect());
    list("skills the game has no name for", skills.iter().filter(|skill| !texts.names(skill)).map(|skill| skill.to_string()).collect());
    list("skills the game has no picture for", skills.iter().filter(|skill| !has(&skill_picture(skill))).map(|skill| skill.to_string()).collect());
    list("heroes the game lists fewer than eight talents for", heroes.iter().filter(|id| texts.talents(id).len() != 8).map(|id| id.to_string()).collect());
    let unsaid: Vec<String> = heroes.iter().flat_map(|id| texts.talents(id).iter().filter(|talent| talent.text.contains('?')).map(move |talent| format!("{id}: {} = {:?}", talent.id, talent.text))).collect();
    list("talents with an amount the game's files do not give", unsaid);
    list("talents that are taken and are not among the hero's eight", strangers.into_iter().collect());
    list("roles with a build and no order of skills", no_order.into_iter().collect());
    list("neutral items the game does not have in their tier, left out", out_of_tier.into_iter().collect());
    list("points of an order in a talent that is not among the hero's eight", odd_points.into_iter().collect());

    let Some(hero) = hero else { return Ok(()) };
    let id = items::hero_id(hero);
    println!();
    for (place, talent) in texts.talents(&id).iter().enumerate() {
        println!("level {} {}: {} ({})", 10 + 5 * (place / 2), if place % 2 == 0 { "right" } else { "left " }, talent.text, talent.id);
    }
    for rank in [Rank::Herald, Rank::Crusader, Rank::Legend, Rank::Divine] {
        for role in builds.roles(&id, rank) {
            let Some(build) = builds.of(&id, rank, role) else { continue };
            println!("\n{} and the rank above it, {}: {} matches", rank.name(), role.name(), build.matches);
            let bought = |items: &[&dme_core::builds::Bought]| -> String {
                let said = |item: &&dme_core::builds::Bought| format!("{}{} {:.0}% (wins {:.0}%, minute {})", texts.item_name(&item.item), if item.copies > 1 { format!(" x{}", item.copies) } else { String::new() }, build.share(item.matches), win_rate(item.matches, item.wins).unwrap_or_default(), item.minute);
                items.iter().map(said).collect::<Vec<_>>().join("; ")
            };
            let start = build.starting(&texts);
            println!("  start ({} gold): {}", Build::starting_cost(&start, &texts), bought(&start.iter().collect::<Vec<_>>()));
            println!("  start, everything enough players start with: {}", bought(&build.start.iter().collect::<Vec<_>>()));
            println!("  core: {}", bought(&build.core(&texts)));
            let pros: Vec<String> = builds.pro_core(&id, build, &texts).iter().map(|pro| format!("{} {:.0}% (minute {})", texts.item_name(&pro.item), pro.share, pro.minute)).collect();
            if !pros.is_empty() {
                println!("  core, by most pros in the role: {}", pros.join("; "));
            }
            println!("  others: {}", bought(&builds.others(&id, build, &texts, &[]).iter().map(|other| other.item).collect::<Vec<_>>()));
        }
    }
    for role in dme_core::draft::Role::ALL {
        let Some((neutral, tiers)) = builds.neutral_tiers(&id, role, &texts) else { continue };
        let said = |taken: &[(&str, f32)]| taken.iter().map(|(name, share)| format!("{} {share:.0}%", texts.item_name(name))).collect::<Vec<_>>().join(", ");
        let tiers: Vec<String> = tiers.iter().map(|tier| format!("tier {} (minute {}, {} pros, {} kept their trinket): {}; {}", tier.tier, tier.minute, tier.reached, tier.kept, said(&tier.trinkets), said(&tier.enhancements))).collect();
        let of = neutral.role.map_or_else(|| "every role".to_string(), |role| role.name().to_string());
        println!("\nneutral items, {}, of {of}, from {} pros: {}", role.name(), neutral.players, tiers.join(" | "));
    }
    for role in dme_core::draft::Role::ALL {
        let Some(order) = builds.order(&id, role) else { continue };
        let points: Vec<String> = order.skills.iter().zip(POINT_LEVELS).map(|(skill, level)| format!("{level} {}", texts.skill_name(skill))).collect();
        println!("\nskill points, {}, from {} matches: {}", role.name(), order.matches, points.join("; "));
    }
    let mut against: Vec<(&str, f32)> = builds.all_against().filter(|(enemy, _, _)| enemy.eq_ignore_ascii_case(&id)).map(|(_, item, times)| (item, times)).collect();
    against.sort_by(|a, b| b.1.total_cmp(&a.1));
    println!("\nbought more often against it: {}", against.iter().map(|(item, times)| format!("{} x{times:.2}", texts.item_name(item))).collect::<Vec<_>>().join("; "));
    Ok(())
}

fn name(dota: &DotaInstall, token: &str, file: &str) -> Result<()> {
    let bytes = Archive::open(&dota.game_archive())?
        .read(file)?
        .with_context(|| format!("{file} is not in the game's archive"))?;
    let names = dme_core::names::Names::parse(&bytes);
    match names.get(token) {
        Some(text) => println!("{token} = {text:?}"),
        None => {
            let found = names.search(token.trim_start_matches('#'));
            for (token, text) in found.iter().take(60) {
                println!("{token} = {text:?}");
            }
            println!("{} of the {} names of {file} have {token:?} in their token", found.len(), names.len());
        }
    }
    Ok(())
}

fn styles(dota: &DotaInstall) -> Result<()> {
    let bytes = read_items_game(dota)?;
    let game = ItemsGame::parse(&bytes)?;
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();

    let mut key_patterns = Counter::default();
    let mut style_keys = Counter::default();
    let mut modifier_style_values = Counter::default();
    let mut modifier_keys = Counter::default();
    let mut styled_modifier_types = Counter::default();
    let (mut with_styles, mut modifier_style_out_of_range) = (0, 0);
    let mut odd = Vec::new();
    for item in game.items() {
        let Some(visuals) = item.block.block("visuals") else { continue };
        let Some(styles) = visuals.block("styles") else { continue };
        with_styles += 1;
        let keys: Vec<String> = styles.pairs().map(|p| text(p.key)).collect();
        let in_order = keys.iter().enumerate().all(|(i, key)| *key == i.to_string());
        key_patterns.add(if in_order { format!("{} in order", keys.len()) } else { keys.join(",") }.as_bytes());
        if !in_order && odd.len() < 6 {
            odd.push(format!("{} {:?}: {}", item.id, item.name.unwrap_or("?"), keys.join(",")));
        }
        for style in styles.pairs().filter_map(|p| p.value.as_block()) {
            for pair in style.pairs() {
                style_keys.add(pair.key);
            }
        }
        for pair in visuals.pairs() {
            let Some(modifier) = pair.value.as_block() else { continue };
            if pair.key.eq_ignore_ascii_case(b"styles") {
                continue;
            }
            for inner in modifier.pairs() {
                modifier_keys.add(inner.key);
            }
            if let Some(style) = modifier.str("style") {
                modifier_style_values.add(style);
                styled_modifier_types.add(modifier.str("type").unwrap_or(b"(no type)"));
                if !keys.iter().any(|key| key.parse::<u32>().ok() == text(style).parse::<u32>().ok()) {
                    modifier_style_out_of_range += 1;
                }
            }
        }
    }
    println!("{with_styles} items have styles");
    key_patterns.print("names of the style blocks");
    for line in odd {
        println!("  odd: {line}");
    }
    style_keys.print("keys inside a style block");
    modifier_keys.print("keys of the other blocks in visuals (items with styles only)");
    modifier_style_values.print("values of \"style\" on those blocks");
    styled_modifier_types.print("types of the blocks that carry a \"style\"");
    println!("\nblocks whose \"style\" names no style block: {modifier_style_out_of_range}");
    Ok(())
}

fn try_all(dota: &DotaInstall) -> Result<()> {
    let (archive, bytes) = open_game_archive_and_items(dota)?;
    let game = ItemsGame::parse(&bytes)?;
    let heroes = game.heroes();
    let heroes_sounds = Sounds::read(&archive)?;
    let hero_files = HeroFiles::read(&archive);
    let unit_files = UnitFiles::read(&archive);
    let made = Made { archive: &archive, sounds: &heroes_sounds, heroes: &hero_files, units: &unit_files };
    let mut failed = 0;

    let in_every_style = |pick: Pick, item: &Item<'_>| -> Vec<Vec<Pick>> {
        (0..item.styles_to_choose().len().max(1) as u32).map(|style| vec![pick.clone().styled(style)]).collect()
    };
    let mut slots: BTreeMap<&str, Vec<Vec<Pick>>> = BTreeMap::new();
    let (mut hero_slots, mut world_slots) = (0, 0);
    for hero in &heroes {
        for (slot, default) in game.hero_slots(hero) {
            hero_slots += 1;
            if slot.eq_ignore_ascii_case(apply::PERSONA_SELECTOR) {
                continue;
            }
            let candidates = slots.entry(default.id).or_default();
            for item in game.items_for(Some(hero), slot) {
                candidates.extend(in_every_style(Pick::hero(hero, slot, item.id), item));
            }
        }
    }
    for &slot in game.world_slots() {
        let Some(default) = game.default_item(None, slot) else { continue };
        world_slots += 1;
        let candidates = slots.entry(default.id).or_default();
        for item in game.items_for(None, slot) {
            candidates.extend(in_every_style(Pick::world(slot, item.id), item));
        }
    }
    let slots: Vec<Vec<Vec<Pick>>> = slots.into_values().collect();
    let picks = slots.iter().flatten().count();
    let styled = slots.iter().flatten().flatten().filter(|pick| pick.style > 0).count();
    println!("SINGLE ITEMS: {hero_slots} hero slots and {world_slots} world slots");
    println!("{picks} picks, {styled} of them for a style other than the first");
    failed += run_rounds(&game, &bytes, &made, &in_rounds(&slots)).report(dota, &archive);

    let mut personas: Vec<Vec<Vec<Pick>>> = Vec::new();
    for hero in &heroes {
        let chosen = game.items_for(Some(hero), apply::PERSONA_SELECTOR);
        let Some(first) = chosen.first() else { continue };
        let mut candidates: Vec<Vec<Pick>> = chosen.iter().flat_map(|item| in_every_style(Pick::hero(hero, apply::PERSONA_SELECTOR, item.id), item)).collect();
        let persona = Pick::hero(hero, apply::PERSONA_SELECTOR, first.id);
        for (slot, _) in game.hero_slots(hero).into_iter().filter(|(slot, _)| !items::persona_of(slot).is_empty() && items::effects_slot(slot).is_none()) {
            for item in game.items_for(Some(hero), slot) {
                candidates.push(vec![persona.clone(), Pick::hero(hero, slot, item.id)]);
            }
        }
        personas.push(candidates);
    }
    println!("\nPERSONAS ON THE HERO'S OWN ITEMS: {} heroes, {} picks", personas.len(), personas.iter().flatten().count());
    failed += run_rounds(&game, &bytes, &made, &in_rounds(&personas)).report(dota, &archive);

    let mut reasons = Counter::default();
    let (mut sets, mut styled_sets, mut empty_sets) = (0, 0, 0);
    let mut per_hero: Vec<Vec<Vec<Pick>>> = Vec::new();
    for hero in &heroes {
        let mut candidates = Vec::new();
        for set in game.sets_for(hero) {
            sets += 1;
            let styles = game.set_items(set).iter().flatten().map(|item| item.styles_to_choose().len()).max().unwrap_or(0).max(1);
            styled_sets += usize::from(styles > 1);
            for style in 0..styles as u32 {
                let found = apply::set_picks(&game, hero, set.key, style)?;
                if style == 0 {
                    empty_sets += usize::from(found.picks.is_empty());
                    for skipped in &found.skipped {
                        reasons.add(skipped.reason.as_bytes());
                    }
                }
                candidates.push(found.picks);
            }
        }
        per_hero.push(candidates);
    }
    println!("\nSETS: {sets} sets of {} heroes", heroes.len());
    println!("{styled_sets} have pieces with styles; {empty_sets} have no piece that can be shown");
    failed += run_rounds(&game, &bytes, &made, &in_rounds(&per_hero)).report(dota, &archive);
    reasons.print("set pieces left out, by reason");

    let mut effect_slots: Vec<Vec<Vec<Pick>>> = Vec::new();
    let mut carriers: Vec<BTreeMap<&str, (Vec<Pick>, String)>> = Vec::new();
    let (mut effect_heroes, mut in_no_style) = (0, Vec::new());
    for hero in &heroes {
        let mut of_hero: BTreeMap<&str, (Vec<Pick>, String)> = BTreeMap::new();
        for slot in game.effects_slots(hero) {
            let Some(effects) = items::effects_slot(&slot) else { continue };
            let mut candidates = Vec::new();
            for item in game.items_for(Some(hero), &slot) {
                if item.effects_picked(effects.number, item.first_effects_style(effects.number)).is_empty() {
                    in_no_style.push(format!("{}.{slot}={}", items::hero_short_name(hero), item.id));
                    continue;
                }
                let styles: Vec<u32> = item.effects_styles(effects.number).iter().map(|style| style.index).collect();
                let (Some(carrier), Some(worn)) = (game.carrier(hero, item), game.slot(item)) else { continue };
                for style in if styles.is_empty() { vec![0] } else { styles } {
                    let pick = Pick::hero(hero, &slot, item.id).styled(style);
                    of_hero.entry(carrier.id).or_insert_with(|| (Vec::new(), worn.clone())).0.push(pick.clone());
                    candidates.push(vec![pick]);
                }
            }
            effect_slots.push(candidates);
        }
        effect_heroes += usize::from(!of_hero.is_empty());
        carriers.push(of_hero);
    }
    let picks = effect_slots.iter().flatten().count();
    let styled = effect_slots.iter().flatten().flatten().filter(|pick| pick.style > 0).count();
    println!("\nABILITY EFFECTS: {} slots of {effect_heroes} heroes", effect_slots.len());
    println!("{picks} picks, {styled} of them for a style other than the first");
    println!("left out, for having effects in none of their styles: {}", in_no_style.len());
    for line in in_no_style.iter().take(8) {
        println!("  {line}");
    }
    failed += run_rounds(&game, &bytes, &made, &in_rounds(&effect_slots)).report(dota, &archive);

    let mut pairs: Vec<Vec<Vec<Pick>>> = Vec::new();
    for (hero, of_hero) in heroes.iter().zip(&carriers) {
        let mut of_this_hero = Vec::new();
        for (effects, worn) in of_hero.values() {
            let looks = game.items_for(Some(hero), worn);
            for turn in 0..looks.len().max(effects.len()).min(looks.len() * effects.len()) {
                let look = Pick::hero(hero, worn, looks[turn % looks.len()].id);
                of_this_hero.push(vec![look, effects[turn % effects.len()].clone()]);
            }
        }
        pairs.push(of_this_hero);
    }
    println!("\nABILITY EFFECTS WITH AN ITEM WORN WHERE THEY RIDE: {} pairs", pairs.iter().flatten().count());
    failed += run_rounds(&game, &bytes, &made, &in_rounds(&pairs)).report(dota, &archive);

    let catalog = Catalog::load(&archive)?;
    let mut gem_slots: BTreeMap<&str, Vec<Vec<Pick>>> = BTreeMap::new();
    let owners = catalog.heroes.iter().map(|hero| (Some(hero.id.as_str()), hero.slots.as_slice())).chain([(None, catalog.world.as_slice())]);
    for (hero, slots) in owners {
        let taking: Vec<&dme_core::catalog::Slot> = slots.iter().filter(|slot| !slot.is_for_effects() && !slot.is_for_an_event() && !slot.effects.is_empty()).collect();
        for (place, slot) in taking.iter().enumerate() {
            let pick = |entry: &dme_core::catalog::Entry| match hero {
                Some(hero) => Pick::hero(hero, &slot.id, &entry.id).styled(entry.first_style()),
                None => Pick::world(&slot.id, &entry.id).styled(entry.first_style()),
            };
            let mut candidates = Vec::new();
            for (turn, effect) in slot.effects.iter().enumerate().filter(|(turn, _)| turn % taking.len() == place) {
                let entry = &slot.items[turn % slot.items.len()];
                candidates.push(vec![pick(entry).with_effect(Some(effect.id))]);
            }
            if !candidates.is_empty() {
                gem_slots.entry(slot.default.id.as_str()).or_default().extend(candidates);
            }
        }
    }
    let gem_slots: Vec<Vec<Vec<Pick>>> = gem_slots.into_values().collect();
    println!("\nEFFECTS PUT ON ITEMS: {} slots, {} picks", gem_slots.len(), gem_slots.iter().flatten().count());
    failed += run_rounds(&game, &bytes, &made, &in_rounds(&gem_slots)).report(dota, &archive);

    let mut extras = Vec::new();
    let mut persona_taunts = Vec::new();
    for (owner, slots) in catalog.heroes.iter().map(|h| (Some(h.id.as_str()), h.slots.as_slice())).chain([(None, catalog.world.as_slice())]) {
        for slot in slots.iter().filter(|s| items::supplementary(owner, &s.id)) {
            let choices: Vec<Vec<Pick>> = slot.items.iter().map(|entry| vec![match owner {
                Some(hero) => Pick::hero(hero, &slot.id, &entry.id),
                None => Pick::world(&slot.id, &entry.id),
            }]).collect();
            if items::persona_of(&slot.id).is_empty() {
                extras.push(choices);
            } else {
                persona_taunts.push(choices);
            }
        }
    }
    let mut rounds = in_rounds(&extras);
    rounds.extend(in_rounds(&persona_taunts));
    println!("\nTAUNTS AND EXTRA WORLD PICKS: {} picks", rounds.iter().map(Vec::len).sum::<usize>());
    failed += run_rounds(&game, &bytes, &made, &rounds).report(dota, &archive);

    let mut event_slots: Vec<Vec<Vec<Pick>>> = Vec::new();
    for slot in catalog.world.iter().filter(|slot| slot.is_for_an_event()) {
        let mut candidates = Vec::new();
        for entry in &slot.items {
            let levels: Vec<u32> = if entry.styles.is_empty() { vec![0] } else { entry.styles.iter().map(|style| style.index).collect() };
            candidates.extend(levels.into_iter().map(|level| vec![Pick::world(&slot.id, &entry.id).styled(level)]));
        }
        event_slots.push(candidates);
    }
    println!("\nEFFECTS OF EVENTS: {} kinds, {} picks", event_slots.len(), event_slots.iter().flatten().count());
    failed += run_rounds(&game, &bytes, &made, &in_rounds(&event_slots)).report(dota, &archive);

    let ability_rounds = in_rounds(&effect_slots);
    let longest = event_slots.iter().map(Vec::len).max().unwrap_or(0);
    let together: Vec<Vec<Vec<Pick>>> = (0..longest)
        .map(|round| {
            let events = event_slots.iter().filter(|candidates| !candidates.is_empty()).map(|candidates| candidates[round % candidates.len()].clone());
            ability_rounds.get(round % ability_rounds.len().max(1)).into_iter().flatten().cloned().chain(events).collect()
        })
        .collect();
    println!("\nABILITY EFFECTS WITH THE EFFECTS OF EVENTS: {} rounds", together.len());
    failed += run_rounds(&game, &bytes, &made, &together).report(dota, &archive);

    let mut socket_slots: BTreeMap<&str, Vec<Vec<Pick>>> = BTreeMap::new();
    let (mut most, mut held) = (0, 0);
    for hero in &heroes {
        for (slot, default) in game.hero_slots(hero) {
            for item in game.items_for(Some(hero), slot).into_iter().filter(|item| !item.static_sockets().is_empty()) {
                let candidates = socket_slots.entry(default.id).or_default();
                most = most.max(item.static_sockets().len());
                held += item.static_sockets().len();
                candidates.push(vec![Pick::hero(hero, slot, item.id)]);
            }
        }
    }
    let socket_slots: Vec<Vec<Vec<Pick>>> = socket_slots.into_values().collect();
    println!("\nITEMS THAT COME WITH A GEM: {} picks", socket_slots.iter().flatten().count());
    println!("{held} gems in those items, at most {most} in one");
    failed += run_rounds(&game, &bytes, &made, &in_rounds(&socket_slots)).report(dota, &archive);

    let live = |hero: &str, slot: &str| hero_files.has_slot(hero, slot);
    let carriers = apply::emblem_carriers(&game, &[], &live);
    let emblems: Vec<&str> = catalog.world.iter().filter(|slot| slot.is_for_an_emblem()).flat_map(|slot| &slot.items).map(|entry| entry.id.as_str()).collect();
    println!("\nEMBLEMS: {} emblems", emblems.len());
    let always = carriers.iter().filter(|carrier| carrier.always_worn()).count();
    println!("{} of {} heroes have a default item to carry one; {always} of them wear it whatever the player owns", carriers.len(), heroes.len());
    let mut carrying = Counter::default();
    for carrier in &carriers {
        carrying.add(format!("{}{}", carrier.slot, if carrier.always_worn() { "" } else { " (has items to pick)" }).as_bytes());
    }
    carrying.print("the slots whose default item carries it");
    let without: Vec<&str> = heroes.iter().filter(|hero| !carriers.iter().any(|carrier| carrier.hero == **hero)).map(|hero| items::hero_short_name(hero)).collect();
    println!("heroes with nothing to carry one: {}", if without.is_empty() { "none".to_string() } else { without.join(", ") });
    let unsure: Vec<String> =
        carriers.iter().filter(|carrier| !carrier.always_worn()).map(|carrier| format!("{} ({}, {} items)", items::hero_short_name(carrier.hero), carrier.slot, carrier.others)).collect();
    println!("heroes that show it only while a slot with items to pick is on its default: {}", if unsure.is_empty() { "none".to_string() } else { unsure.join(", ") });
    let started = Instant::now();
    let mut outcome = Outcome { rounds: emblems.len(), ..Outcome::default() };
    let mut given_to_the_hero = 0;
    for id in &emblems {
        match apply::patch_for(&game, &bytes, &[Pick::world(dme_core::effects::EMBLEM_SLOT, id)], &live, &apply::EffectsFor::Every) {
            Ok(patched) => {
                for file in patched.changes.iter().flat_map(|change| &change.files) {
                    let path = format!("{}_c", dme_core::resource::normal(file));
                    let held = archive.read(&path)?.map(|data| dme_core::effects::held_on_the_hero(&data));
                    match held {
                        Some(Ok(Some(_))) => given_to_the_hero += 1,
                        Some(Err(error)) => outcome.failures.push(format!("emblem={id}: {path}: {error}")),
                        Some(Ok(None)) | None => {}
                    }
                }
                outcome.changes.extend(patched.changes);
            }
            Err(error) => outcome.failures.push(format!("emblem={id}: {error}")),
        }
    }
    println!("{given_to_the_hero} of the emblems' effects are held by the item that creates them, and are given to the hero");
    outcome.seconds = started.elapsed().as_secs_f32();
    failed += outcome.report(dota, &archive);

    let has_particles = !archive.paths_in_dir("particles/", Some("vpcf_c")).is_empty();
    let hero_model = |hero: &str| hero_files.model(hero).map(str::to_string);
    let unit_model = |unit: &str| unit_files.model(unit).map(str::to_string);
    let apply_picks = |picks: &[Pick]| {
        let mut prepared = apply::prepare_for(&game, &bytes, picks, &live, &apply::EffectsFor::Every)?;
        let bodies_placed = prepared.place_models_and_bodies(&game, &hero_model, &unit_model, &|_| true)?;
        let (patched, _) = prepared.finish(&game, &bytes, false)?;
        Ok::<_, dme_core::Error>((patched, bodies_placed.len()))
    };
    let seasonal_fx = catalog
        .hero_effects
        .iter()
        .find(|e| e.id == 826)
        .or_else(|| catalog.hero_effects.iter().find(|e| !e.for_couriers))
        .map(|e| e.id);
    let courier_fx = catalog
        .hero_effects
        .iter()
        .find(|e| e.id == 15)
        .or_else(|| catalog.hero_effects.iter().find(|e| e.colorable))
        .map(|e| e.id);
    let mut sample_fx: Vec<(u32, u32)> = Vec::new();
    if let Some(id) = seasonal_fx {
        sample_fx.push((id, 0));
    }
    if let Some(id) = courier_fx {
        sample_fx.push((id, 0));
        sample_fx.push((id, 1));
    }
    if !sample_fx.is_empty() {
        let mut hero_fx_per_hero: Vec<Vec<Vec<Pick>>> = Vec::new();
        for hero in &heroes {
            let mut candidates = Vec::new();
            let first_set = game
                .sets_for(hero)
                .into_iter()
                .find_map(|set| apply::set_picks(&game, hero, set.key, 0).ok().filter(|s| !s.picks.is_empty()));
            let first_persona = game.items_for(Some(hero), apply::PERSONA_SELECTOR).into_iter().next();
            for &(fx_id, fx_style) in &sample_fx {
                let fx = Pick::hero(hero, apply::HERO_EFFECT_SLOT, &fx_id.to_string()).styled(fx_style);
                candidates.push(vec![fx.clone()]);
                if let Some(ref set) = first_set {
                    let mut picks = set.picks.clone();
                    picks.push(fx.clone());
                    candidates.push(picks);
                }
                if let Some(persona) = first_persona {
                    candidates.push(vec![Pick::hero(hero, apply::PERSONA_SELECTOR, persona.id), fx]);
                }
            }
            hero_fx_per_hero.push(candidates);
        }
        let sample_labels: Vec<String> = sample_fx
            .iter()
            .map(|&(id, style)| if style == 0 { id.to_string() } else { format!("{id}:{style}") })
            .collect();
        println!(
            "\nHERO EFFECTS ({}): {} combinations across {} heroes",
            sample_labels.join(", "),
            hero_fx_per_hero.iter().flatten().count(),
            heroes.len()
        );
        failed += run_rounds(&game, &bytes, &made, &in_rounds(&hero_fx_per_hero)).report(dota, &archive);

        let mut fx_check_failures = Vec::new();
        if let (Some(hero), Some(fx_id)) = (heroes.first().copied(), courier_fx)
            && let Some(attached) = game.attached_effect(fx_id)
        {
            let alias = trails::hero_fx_alias(fx_id);
            for style in [0u32, 1, 3] {
                let pick = Pick::hero(hero, apply::HERO_EFFECT_SLOT, &fx_id.to_string()).styled(style);
                let label = format!("{}.hero_effect={fx_id}:{style}", items::hero_short_name(hero));
                let check = (|| -> Result<()> {
                    let (patched, _) = apply_picks(&[pick])?;
                    let carrier_id = patched
                        .changes
                        .first()
                        .map(|c| c.default_id.as_str())
                        .context("no change produced for hero_effect")?;
                    let after = ItemsGame::parse_fast(&patched.bytes)?;
                    let carrier = after.item(carrier_id).with_context(|| format!("missing carrier {carrier_id}"))?;
                    let expected_color = trails::color_for_attached(attached, style);
                    verify_aliased_visuals(carrier, &alias, attached.system, expected_color, &label)
                })();
                if let Err(error) = check {
                    fx_check_failures.push(format!("{label}: {error:#}"));
                }
            }
            if has_particles {
                let feet = trails::hero_fx_feet_children(fx_id);
                if let Err(error) = trails::hero_fx_files(&archive, attached)
                    .map_err(anyhow::Error::from)
                    .and_then(|files| verify_aliased_particles(&archive, &files, &alias, feet, !feet.is_empty()).map(|_| ()))
                {
                    fx_check_failures.push(format!("hero_fx_files({fx_id}): {error:#}"));
                }
            }
        }
        if let (Some(hero), Some(fx_id)) = (heroes.first().copied(), seasonal_fx) {
            let invalid = Pick::hero(hero, apply::HERO_EFFECT_SLOT, &fx_id.to_string()).styled(1);
            if apply::prepare_for(&game, &bytes, &[invalid], &live, &apply::EffectsFor::Every).is_ok() {
                fx_check_failures.push(format!(
                    "{}.hero_effect={fx_id}:1 unexpectedly succeeded on fixed-colour effect",
                    items::hero_short_name(hero)
                ));
            }
        }
        for line in &fx_check_failures {
            println!("  FAILED {line}");
        }
        failed += fx_check_failures.len();
    }

    let sample_emblem = emblems.first().map(|&id| Pick::world(dme_core::effects::EMBLEM_SLOT, id));
    let sample_event = catalog
        .world
        .iter()
        .filter(|slot| slot.is_for_an_event())
        .find_map(|slot| slot.items.first().map(|entry| Pick::world(&slot.id, &entry.id).styled(entry.first_style())));
    let sample_hero_fx = heroes.first().and_then(|&hero| {
        sample_fx
            .last()
            .map(|&(fx_id, fx_style)| Pick::hero(hero, apply::HERO_EFFECT_SLOT, &fx_id.to_string()).styled(fx_style))
    });
    let started = Instant::now();
    let mut trail_outcome = Outcome { rounds: trails::TRAILS.len(), ..Outcome::default() };
    let mut trail_files_patched = 0usize;
    let check_carrier_id = carriers.first().map(|c| c.default.id);
    for trail in trails::TRAILS {
        let alias = trail.alias_system();
        if has_particles {
            if !trail.is_there(&archive) {
                trail_outcome.failures.push(format!("trail={}: missing compiled particle(s)", trail.id));
            } else {
                match trail.files(&archive) {
                    Ok(files) => {
                        trail_files_patched += files.len();
                        if let Err(error) = verify_aliased_particles(
                            &archive,
                            &files,
                            &alias,
                            trail.feet_children,
                            trail.fallback_bounds,
                        ) {
                            trail_outcome.failures.push(format!("trail={}: {error:#}", trail.id));
                        }
                    }
                    Err(error) => trail_outcome.failures.push(format!("trail={}: files() failed: {error}", trail.id)),
                }
            }
        }
        let styles_to_test: &[u32] = if trail.is_colorable() { &[0, 1] } else { &[0] };
        for &style in styles_to_test {
            let trail_pick = Pick::world(trails::SLOT, trail.id).styled(style);
            let label = if style == 0 {
                format!("trail={}", trail.id)
            } else {
                format!("trail={}:{style}", trail.id)
            };
            match apply_picks(std::slice::from_ref(&trail_pick)) {
                Ok((patched, bodies_placed)) => {
                    trail_outcome.placed += patched.placed.len();
                    trail_outcome.bodies += bodies_placed;
                    match ItemsGame::parse_fast(&patched.bytes) {
                        Ok(after) => {
                            if let Some(cid) = check_carrier_id {
                                if let Some(carrier_item) = after.item(cid) {
                                    if let Err(error) = verify_aliased_visuals(
                                        carrier_item,
                                        &alias,
                                        trail.system,
                                        trail.color_for_style(style),
                                        &label,
                                    ) {
                                        trail_outcome.failures.push(format!("{error:#}"));
                                    }
                                } else {
                                    trail_outcome.failures.push(format!("{label}: carrier {cid} missing from patched items_game"));
                                }
                            }
                            if trail.id == "tb_footprints"
                                && let Some(tb_default) = game.default_item(Some("npc_dota_hero_terrorblade"), "ambient_effects")
                            {
                                if let Some(tb_item) = after.item(tb_default.id) {
                                    if let Err(error) = verify_aliased_visuals(
                                        tb_item,
                                        &alias,
                                        trail.system,
                                        trail.color_for_style(style),
                                        &format!("{label} (TB {} dedup)", tb_default.id),
                                    ) {
                                        trail_outcome.failures.push(format!("{error:#}"));
                                    }
                                } else {
                                    trail_outcome.failures.push(format!("{label}: Terrorblade default {} missing", tb_default.id));
                                }
                            }
                        }
                        Err(error) => trail_outcome.failures.push(format!("{label}: parse_fast failed: {error}")),
                    }
                    if style == 0 {
                        trail_outcome.changes.extend(patched.changes);
                    }
                }
                Err(error) => trail_outcome.failures.push(format!("{label} (solo): {error}")),
            }
        }
        if !trail.is_colorable() {
            let invalid = Pick::world(trails::SLOT, trail.id).styled(1);
            if apply::prepare_for(&game, &bytes, &[invalid], &live, &apply::EffectsFor::Every).is_ok() {
                trail_outcome.failures.push(format!("trail={}:1 unexpectedly succeeded on fixed-colour trail", trail.id));
            }
        }
        let stacked_style = u32::from(trail.is_colorable());
        let mut stacked = vec![Pick::world(trails::SLOT, trail.id).styled(stacked_style)];
        stacked.extend(sample_emblem.clone());
        stacked.extend(sample_event.clone());
        stacked.extend(sample_hero_fx.clone());
        if stacked.len() > 1
            && let Err(error) = apply_picks(&stacked)
        {
            trail_outcome.failures.push(format!("trail={} (stacked): {error}", trail.id));
        }
    }
    println!("\nWALK TRAILS: {} trails ({trail_files_patched} patched .vpcf_c files round-tripped)", trails::TRAILS.len());
    trail_outcome.seconds = started.elapsed().as_secs_f32();
    failed += trail_outcome.report(dota, &archive);

    println!("\nTREES: {} kinds", trees::KINDS.len());
    let mut listed = |name: &str, offered: bool, files: dme_core::Result<Vec<dme_core::vpk::NewFile>>| match files {
        Ok(files) => {
            let size: usize = files.iter().map(|(_, data)| data.len()).sum();
            let names: Vec<&str> = files.iter().map(|(path, _)| path.rsplit('/').next().unwrap_or(path).trim_end_matches(".vmat_c")).collect();
            println!("{name}: {} files, {} KB, in the place of {}", files.len(), size / 1024, names.join(", "));
        }
        Err(error) if offered => {
            println!("  FAILED {name}: {error}");
            failed += 1;
        }
        Err(error) => println!("  not offered: {name}: {error}"),
    };
    for kind in trees::KINDS {
        listed(kind.name, kind.is_there(&archive), kind.files(&archive));
    }
    let looks: Vec<&Item<'_>> = game.items().iter().filter(|item| map_effect::material(&game, item).is_some()).collect();
    println!("\nLOOKS FOR THE MAP: {} items", looks.len());
    for item in looks {
        let offered = map_effect::is_there(&game, &archive, item);
        listed(&format!("{} ({})", item.name.unwrap_or(item.id), item.id), offered, map_effect::files(&game, &archive, item));
    }
    if failed > 0 {
        bail!("{failed} picks FAILED");
    }
    Ok(())
}

fn in_rounds(slots: &[Vec<Vec<Pick>>]) -> Vec<Vec<Vec<Pick>>> {
    let longest = slots.iter().map(Vec::len).max().unwrap_or(0);
    (0..longest).map(|round| slots.iter().filter_map(|candidates| candidates.get(round)).cloned().collect()).collect()
}

#[derive(Default)]
struct Outcome {
    rounds: usize,
    seconds: f32,
    changes: Vec<Change>,
    failures: Vec<String>,
    placed: usize,
    sounds: usize,
    bodies: usize,
    vmdl_baked: usize,
    preloads: usize,
}

struct Made<'m> {
    archive: &'m Archive,
    sounds: &'m Sounds,
    heroes: &'m HeroFiles,
    units: &'m UnitFiles,
}

fn run_rounds<'a>(game: &ItemsGame<'a>, bytes: &'a [u8], made: &Made<'_>, rounds: &[Vec<Vec<Pick>>]) -> Outcome {
    let started = Instant::now();
    let next = AtomicUsize::new(0);
    let outcome = Mutex::new(Outcome::default());
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                let open = dme_core::vpk::OpenFiles::default();
                while let Some(round) = rounds.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let patch = |picks: &[Pick]| {
                        let live = |hero: &str, slot: &str| made.heroes.has_slot(hero, slot);
                        let mut prepared = apply::prepare_for(game, bytes, picks, &live, &apply::EffectsFor::Every)?;
                        let hero_model = |hero: &str| made.heroes.model(hero).map(str::to_string);
                        let unit_model = |unit: &str| made.units.model(unit).map(str::to_string);
                        let bodies = prepared.place_models_and_bodies(game, &hero_model, &unit_model, &|_| true)?;
                        let body_patches = prepared.take_body_patches();
                        let preload_particles = std::mem::take(&mut prepared.preload_particles);
                        let (patched, mut swaps) = prepared.finish(game, bytes, true)?;
                        let mut vmdl_baked = 0usize;
                        for (hero, (bgs, skin)) in body_patches {
                            let Some(model_path) = made.heroes.model(&hero) else { continue };
                            let target_norm = dme_core::resource::normal(model_path);
                            let source_path = bodies
                                .iter()
                                .chain(&patched.placed)
                                .find(|p| dme_core::resource::normal(&p.at) == target_norm)
                                .map(|p| format!("{}_c", dme_core::resource::normal(&p.model)))
                                .unwrap_or_else(|| format!("{target_norm}_c"));
                            if let Some(vmdl_bytes) = made.archive.read_keeping_open(&source_path, &open)?
                                && bodies::patch_vmdl_data(&vmdl_bytes, &bgs, skin)?.is_some()
                            {
                                vmdl_baked += 1;
                            }
                        }
                        let mut preloads = 0usize;
                        for (_hero, _vpcf, vmdls) in &preload_particles {
                            if !vmdls.is_empty() {
                                let _ = bodies::build_preload_vpcf(vmdls)?;
                                preloads += 1;
                            }
                        }
                        let (extra_swaps, layers) = sounds::companion_edits(&swaps, &patched.changes);
                        swaps.extend(extra_swaps);
                        let made_sounds = made.sounds.files_for_edits(&swaps, &layers)?;
                        let sounds = made_sounds.done.len() + made_sounds.layers_done.len();
                        let (placed, bodies) = (patched.placed.len(), bodies.len());
                        Ok::<_, dme_core::Error>(Outcome { changes: patched.changes, placed, sounds, bodies, vmdl_baked, preloads, ..Outcome::default() })
                    };
                    let tried = patch(&round.concat()).unwrap_or_else(|together| {
                        let mut tried = Outcome::default();
                        for candidate in round {
                            match patch(candidate) {
                                Ok(one) => tried.add(one),
                                Err(error) => {
                                    let written: Vec<String> = candidate.iter().map(crate::written).collect();
                                    tried.failures.push(format!("{}: {error}", written.join(" ")));
                                }
                            }
                        }
                        if tried.failures.is_empty() {
                            tried.failures.push(format!("{} picks that are fine one at a time fail together: {together}", round.len()));
                        }
                        tried
                    });
                    outcome.lock().unwrap_or_else(PoisonError::into_inner).add(tried);
                }
            });
        }
    });
    let mut outcome = outcome.into_inner().unwrap_or_else(PoisonError::into_inner);
    outcome.rounds = rounds.len();
    outcome.seconds = started.elapsed().as_secs_f32();
    outcome.failures.sort();
    outcome
}

impl Outcome {
    fn add(&mut self, other: Outcome) {
        self.changes.extend(other.changes);
        self.failures.extend(other.failures);
        self.placed += other.placed;
        self.sounds += other.sounds;
        self.bodies += other.bodies;
        self.vmdl_baked += other.vmdl_baked;
        self.preloads += other.preloads;
    }

    fn report(&self, dota: &DotaInstall, archive: &Archive) -> usize {
        println!(
            "{} rounds in {:.1} s: {} default items rewritten, {} models put where the default's own is, {} bodies where the hero's own is, {} body .vmdl_c baked, {} preload .vpcf_c built, {} heroes' sounds made like the picked items', {} picks FAILED",
            self.rounds,
            self.seconds,
            self.changes.len(),
            self.placed,
            self.bodies,
            self.vmdl_baked,
            self.preloads,
            self.sounds,
            self.failures.len()
        );
        for line in self.failures.iter().take(25) {
            println!("  FAILED {line}");
        }

        let mut models: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
        let mut others: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
        for change in &self.changes {
            let missing = engine::missing_files(dota, archive, std::slice::from_ref(change));
            for model in missing.models {
                models.entry(model).or_default().insert(&change.item_id);
            }
            for file in missing.others {
                others.entry(file).or_default().insert(&change.item_id);
            }
        }
        let items = |files: &BTreeMap<String, BTreeSet<&str>>| files.values().flatten().collect::<BTreeSet<_>>().len();
        println!("models the game lacks: {} (the engine refuses the {} items made of them)", models.len(), items(&models));
        for (model, items) in models.iter().take(12) {
            println!("  {model}   item {}", items.iter().copied().collect::<Vec<_>>().join(", "));
        }
        let mut kinds = Counter::default();
        for file in others.keys() {
            kinds.add(file.rsplit('.').next().unwrap_or_default().as_bytes());
        }
        println!("other files the game lacks: {} (named by {} items; their effects will not show)", others.len(), items(&others));
        if !others.is_empty() {
            kinds.print("those files by kind");
            for (file, items) in &others {
                println!("  {file}   item {}", items.iter().copied().take(4).collect::<Vec<_>>().join(", "));
            }
        }
        self.failures.len()
    }
}

fn read_items_game(dota: &DotaInstall) -> Result<Vec<u8>> {
    open_game_archive_and_items(dota).map(|(_, bytes)| bytes)
}

fn item(vpk: &Path, id: &str) -> Result<()> {
    let archive = Archive::open(vpk)?;
    let bytes = read_items_game_from(&archive, &vpk.display().to_string())?;
    let game = ItemsGame::parse(&bytes)?;
    let item = game.item(id).with_context(|| format!("there is no item {id}"))?;
    let block = item.block;
    println!("\"{id}\"\n{{{}}}", String::from_utf8_lossy(&bytes[block.start()..block.end()]));
    println!("slot in effect: {}", game.slot(item).as_deref().unwrap_or("(none)"));
    println!("world slot: {}", game.world_slot(item).as_deref().unwrap_or("(none)"));
    println!("base item: {}", if game.is_base(item) { "yes" } else { "no" });
    println!("styles: {}", item.styles().len());
    Ok(())
}

fn keys(dota: &DotaInstall) -> Result<()> {
    let bytes = read_items_game(dota)?;
    let started = Instant::now();
    let game = ItemsGame::parse(&bytes)?;
    println!("parsed {} items and {} sets in {} ms", game.items().len(), game.sets().len(), started.elapsed().as_millis());

    let mut default_keys = Counter::default();
    let mut default_visuals = Counter::default();
    let mut default_slots: HashSet<(&str, Option<String>)> = HashSet::new();
    for item in game.items().iter().filter(|i| i.is_default()) {
        for pair in item.block.pairs() {
            default_keys.add(pair.key);
        }
        count_visuals(item.block, &mut default_visuals);
        for &hero in &item.heroes {
            default_slots.insert((hero, game.slot(item)));
        }
    }

    let mut set_item_keys = Counter::default();
    let mut set_item_visuals = Counter::default();
    let mut static_attributes = Counter::default();
    let mut prefabs = Counter::default();
    let (mut set_items, mut no_default_slot) = (0, Vec::new());
    for set in game.sets() {
        for item in game.set_items(set).into_iter().flatten() {
            set_items += 1;
            prefabs.add(item.prefab.unwrap_or("(none)").as_bytes());
            for pair in item.block.pairs() {
                set_item_keys.add(pair.key);
            }
            count_visuals(item.block, &mut set_item_visuals);
            if let Some(attributes) = item.block.block("static_attributes") {
                for pair in attributes.pairs() {
                    static_attributes.add(pair.key);
                }
            }
            let slot = game.slot(item);
            for &hero in &item.heroes {
                if !default_slots.contains(&(hero, slot.clone())) {
                    no_default_slot.push(format!("{} / {} / slot {:?} / hero {hero}", set.key, item.name.unwrap_or("?"), slot));
                }
            }
        }
    }

    default_keys.print("keys of default items");
    default_visuals.print("visuals of default items");
    println!("\n{set_items} items are in sets");
    prefabs.print("prefabs of set items");
    set_item_keys.print("keys of set items");
    set_item_visuals.print("visuals of set items");
    static_attributes.print("static_attributes of set items");
    println!("\nset items with no default item in the same slot: {}", no_default_slot.len());
    for line in no_default_slot {
        println!("  {line}");
    }
    Ok(())
}

fn copied_keys(dota: &DotaInstall) -> Result<()> {
    let bytes = read_items_game(dota)?;
    let game = ItemsGame::parse(&bytes)?;
    let listed = |list: &[&str], key: &[u8]| list.iter().any(|known| key.eq_ignore_ascii_case(known.as_bytes()));

    let mut slots: Vec<(Option<&str>, String)> = Vec::new();
    for hero in game.heroes() {
        slots.extend(game.hero_slots(hero).into_iter().map(|(slot, _)| (Some(hero), slot.to_string())));
    }
    slots.extend(game.world_slots().iter().map(|slot| (None, slot.to_ascii_lowercase())));

    let (mut looks, mut undecided, mut kept) = (Counter::default(), Counter::default(), Counter::default());
    let mut examples: BTreeMap<String, String> = BTreeMap::new();
    let mut seen = HashSet::new();
    for (hero, slot) in &slots {
        let Some(default) = game.default_item(*hero, slot) else { continue };
        for pair in default.block.pairs().filter(|pair| !listed(apply::LOOKS, pair.key)) {
            kept.add(pair.key);
        }
        for item in game.items_for(*hero, slot) {
            if !seen.insert(item.id) {
                continue;
            }
            for pair in item.block.pairs().filter(|pair| !listed(apply::NOT_COPIED, pair.key)) {
                if listed(apply::LOOKS, pair.key) {
                    looks.add(pair.key);
                } else {
                    undecided.add(pair.key);
                    let key = String::from_utf8_lossy(pair.key).to_ascii_lowercase();
                    let value = pair.value.as_str().map_or("{...}".into(), |value| String::from_utf8_lossy(value).into_owned());
                    examples.entry(key).or_insert_with(|| format!("item {}: {value}", item.id));
                }
            }
        }
    }
    println!("{} items can be picked", seen.len());
    looks.print("keys copied because they are looks");
    undecided.print("keys copied that are on neither list");
    for (key, example) in &examples {
        println!("  {key:<40} {example}");
    }
    kept.print("keys default items keep (unless the picked item has the key too)");
    Ok(())
}

fn count_visuals(item: dme_core::kv::Block<'_>, counter: &mut Counter) {
    let Some(visuals) = item.block("visuals") else { return };
    for pair in visuals.pairs() {
        match pair.value.as_block() {
            Some(modifier) if pair.key.starts_with(b"asset_modifier") => {
                let kind = modifier.str("type").unwrap_or(b"(no type)");
                counter.add(&[b"asset_modifier: ", kind].concat());
            }
            _ => counter.add(pair.key),
        }
    }
}

#[derive(Default)]
struct Counter(std::collections::HashMap<String, usize>);

impl Counter {
    fn add(&mut self, key: &[u8]) {
        *self.0.entry(String::from_utf8_lossy(key).to_ascii_lowercase()).or_default() += 1;
    }

    fn print(&self, title: &str) {
        self.print_top(title, usize::MAX);
    }

    fn print_top(&self, title: &str, most: usize) {
        let mut rows: Vec<(&String, &usize)> = self.0.iter().collect();
        rows.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        println!("\n{title}:");
        let line: Vec<String> = rows.iter().take(most).map(|(key, count)| format!("{key}={count}")).collect();
        let more = if rows.len() > most { format!(", and {} more", rows.len() - most) } else { String::new() };
        println!("  {}{more}", line.join(", "));
    }
}

fn check_vpk(file: &Path) -> Result<()> {
    let started = Instant::now();
    let archive = Archive::open(file)?;
    println!("{}", file.display());
    println!("  version {}, {} files, opened in {} ms", archive.version(), archive.len(), started.elapsed().as_millis());
    match archive.verify_checksums() {
        None => println!("  no checksum section"),
        Some(sums) => {
            let word = |ok: bool| if ok { "matches" } else { "DOES NOT MATCH" };
            println!("  checksum of the file list:        {}", word(sums.tree));
            println!("  checksum of the archive section:  {}", word(sums.archive_section));
            println!("  checksum of the whole file:       {}", word(sums.whole_file));
            if !sums.all_ok() {
                bail!("the checksums do not match what the spec says they cover");
            }
            if archive.is_external_unsigned_package() {
                archive.verify_package()?;
                println!("  numbered files and entry CRCs:    match");
            } else {
                println!("  checked directory only");
            }
        }
    }
    Ok(())
}

fn check_signatures(dota: &DotaInstall) -> Result<()> {
    let path = dota.signatures();
    let bytes = fsutil::read(&path).with_context(|| format!("reading {}", path.display()))?;
    let sig = Signatures::parse(&bytes)?;
    let folder = path.parent().context("dota.signatures has no parent folder")?;

    let (mut ok, mut wrong, mut missing) = (0, 0, 0);
    for line in sig.valve_lines() {
        let file = resolve(folder, line.path);
        match fsutil::read(&file) {
            Err(_) => {
                missing += 1;
                println!("  missing:   {}", line.path);
            }
            Ok(contents) if signatures::matches(&line, &contents) => ok += 1,
            Ok(_) => {
                wrong += 1;
                println!("  different: {}", line.path);
            }
        }
    }
    println!("Valve's declarations: {ok} match the file on disk, {wrong} differ, {missing} name a file that is not there");
    println!("Lines after DIGEST: {}", sig.extra.lines().count());
    for line in sig.extra_lines() {
        let state = match fsutil::read(&resolve(folder, line.path)) {
            Ok(contents) if signatures::matches(&line, &contents) => "matches the file on disk",
            Ok(_) => "differs from the file on disk",
            Err(_) => "names a file that is not there",
        };
        println!("  {}: {state}", line.path);
    }
    Ok(())
}

fn resolve(signatures_folder: &Path, declared: &str) -> PathBuf {
    let mut path = signatures_folder.to_path_buf();
    for part in declared.split(['\\', '/']) {
        match part {
            "" | "." | "..." => {}
            ".." => {
                path.pop();
            }
            name => path.push(name),
        }
    }
    path.components().filter(|c| !matches!(c, Component::CurDir)).collect()
}

fn extract(vpk: &Path, path: &str, out: &Path) -> Result<()> {
    let started = Instant::now();
    let archive = Archive::open(vpk)?;
    let opened = started.elapsed();
    let entry = archive.find(path).with_context(|| format!("{path} is not in {}", vpk.display()))?;
    let contents = archive.read_entry(entry)?;
    let read = started.elapsed() - opened;
    fsutil::write_atomic(out, &contents).with_context(|| format!("writing {}", out.display()))?;
    let stored = if entry.is_embedded() {
        "the directory file".to_string()
    } else {
        format!("data file {:03}", entry.archive_index())
    };
    println!(
        "{path}: {} bytes from {stored}, written to {} (archive opened in {} ms, file read in {} ms)",
        contents.len(),
        out.display(),
        opened.as_millis(),
        read.as_millis()
    );
    Ok(())
}

fn values(vpk: &Path, path: &str, member: Option<&str>) -> Result<()> {
    use dme_core::kv3::{Value, earlier};
    let archive = Archive::open(vpk)?;
    let contents = archive.read(path)?.with_context(|| format!("{path} is not in {}", vpk.display()))?;
    let compiled = Compiled::parse(&contents)?;
    let root = if earlier::is_earlier(compiled.data()) { earlier::read(compiled.data())?.root } else { compiled.values()? };
    fn short(value: &Value) -> Option<String> {
        Some(match value {
            Value::Plain(1) => "null".to_string(),
            Value::Plain(13) | Value::Bool(true) => "true".to_string(),
            Value::Plain(14) | Value::Bool(false) => "false".to_string(),
            Value::Plain(15 | 17) => "0".to_string(),
            Value::Plain(16 | 18) => "1".to_string(),
            Value::Plain(kind) => format!("(kind {kind})"),
            Value::Int(_, number) => number.to_string(),
            Value::Double(number) => number.to_string(),
            Value::String(text) => format!("{:?}", text.as_deref().unwrap_or_default()),
            Value::Marked(mark, inner) => format!("{} (mark {mark})", short(inner)?),
            Value::Array(items) | Value::Typed(_, _, items) | Value::TypedMarked(_, _, _, items)
                if items.iter().all(|item| !matches!(item, Value::Object(_) | Value::Array(_) | Value::Typed(..) | Value::TypedMarked(..))) =>
            {
                format!("[{}]", items.iter().filter_map(short).collect::<Vec<_>>().join(", "))
            }
            _ => return None,
        })
    }
    fn show(value: &Value, depth: usize) {
        let pad = "  ".repeat(depth);
        match value {
            Value::Object(members) => {
                for (name, value) in members {
                    match short(value) {
                        Some(text) => println!("{pad}{name}: {text}"),
                        None => {
                            println!("{pad}{name}:");
                            show(value, depth + 1);
                        }
                    }
                }
            }
            Value::Array(items) | Value::Typed(_, _, items) | Value::TypedMarked(_, _, _, items) => {
                for (index, item) in items.iter().enumerate() {
                    match short(item) {
                        Some(text) => println!("{pad}[{index}] {text}"),
                        None => {
                            println!("{pad}[{index}]");
                            show(item, depth + 1);
                        }
                    }
                }
            }
            other => println!("{pad}{}", short(other).unwrap_or_default()),
        }
    }
    match member {
        Some(name) => show(root.get(name).with_context(|| format!("{path} has no member {name}"))?, 0),
        None => show(&root, 0),
    }
    Ok(())
}

fn compare(dota: &DotaInstall, package: &Path) -> Result<()> {
    let vanilla_bytes = read_items_game(dota)?;
    let modded_archive = Archive::open(package)?;
    let modded_bytes = read_items_game_from(&modded_archive, &package.display().to_string())?;
    let vanilla = ItemsGame::parse(&vanilla_bytes)?;
    let modded = ItemsGame::parse(&modded_bytes)?;
    println!(
        "game: {} bytes, {} items; package: {} bytes, {} items",
        vanilla_bytes.len(),
        vanilla.items().len(),
        modded_bytes.len(),
        modded.items().len()
    );

    let text = |bytes: &[u8], block: dme_core::kv::Block<'_>| bytes[block.start()..block.end()].to_vec();
    let mut changed = Vec::new();
    for before in vanilla.items() {
        match modded.item(before.id) {
            None => println!("  item {} is missing from the package", before.id),
            Some(after) if text(&vanilla_bytes, before.block) != text(&modded_bytes, after.block) => {
                println!(
                    "  item {:<6} {:<34} model {} -> {}",
                    before.id,
                    before.name.unwrap_or("?"),
                    before.model.unwrap_or("(none)"),
                    after.model.unwrap_or("(none)")
                );
                changed.push((before.block, after.block));
            }
            Some(_) => {}
        }
    }
    for after in modded.items().iter().filter(|item| vanilla.item(item.id).is_none()) {
        println!("  item {} exists only in the package", after.id);
    }

    let without = |bytes: &[u8], mut blocks: Vec<dme_core::kv::Block<'_>>| {
        blocks.sort_by_key(|block| block.start());
        let mut rest = Vec::with_capacity(bytes.len());
        let mut at = 0;
        for block in blocks {
            rest.extend_from_slice(&bytes[at..block.start()]);
            at = block.end();
        }
        rest.extend_from_slice(&bytes[at..]);
        rest
    };
    let same = without(&vanilla_bytes, changed.iter().map(|pair| pair.0).collect())
        == without(&modded_bytes, changed.iter().map(|pair| pair.1).collect());
    println!("{} items differ; everything else is {}", changed.len(), if same { "identical byte for byte" } else { "DIFFERENT" });
    if !same {
        bail!("the package differs from the game outside the listed items");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use dme_core::vpk::{self, PackFile};

    use super::*;

    #[test]
    fn a_key_that_is_there_is_never_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let mut deep = dir.path().to_path_buf();
        while deep.as_os_str().len() < 260 {
            deep.push("a folder with a long name");
        }
        fsutil::create_dir_all(&deep).unwrap();
        for key in [dir.path().join("release.key"), deep.join("release.key"), deep.join("release."), deep.join("release ")] {
            assert!(!crate::path_exists(&key), "{key:?} before it is there");
            fsutil::write_atomic(&key, b"not a real key").unwrap();
            let error = update_key(&key).unwrap_err().to_string();
            assert!(error.contains("is there already"), "{key:?}: {error}");
            assert_eq!(fsutil::read(&key).unwrap(), b"not a real key");
        }
        let unknown = dir.path().join("release\0.key");
        assert!(fsutil::long_path(&unknown).try_exists().is_err());
        for path in [dir.path().to_path_buf(), unknown] {
            assert!(update_key(&path).unwrap_err().to_string().contains("is there already"), "{path:?}");
        }
    }

    #[test]
    fn a_release_to_try_updates_out_with_needs_no_key() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("Dota2ModEnjoyer.exe");
        std::fs::write(&app, b"the new app").unwrap();
        let out = dir.path().join("update.json");
        release(&app, &app.to_string_lossy(), Some("9.9.9".to_string()), None, None, None, &out, true).unwrap();
        let manifest = Manifest::parse(&std::fs::read(&out).unwrap()).unwrap();
        assert_eq!(manifest.version, "9.9.9");
        assert!(manifest.check_file(b"the new app").is_ok());
        if !update::PUBLIC_KEY.is_empty() {
            assert!(release(&app, "https://example.org/Dota2ModEnjoyer.exe", None, None, None, None, &out, false).is_err());
        }
    }

    #[test]
    fn release_reads_utf8_notes_with_quotes_and_bom_from_notes_file() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("Dota2ModEnjoyer.exe");
        std::fs::write(&app, b"the new app").unwrap();
        let notes_file = dir.path().join("notes.txt");
        let text = "\u{feff}First 1.0.0 release with \"Back to normal Dota\" fix.\n";
        std::fs::write(&notes_file, text.as_bytes()).unwrap();
        let out = dir.path().join("update.json");
        release(&app, &app.to_string_lossy(), Some("1.0.0".to_string()), None, None, Some(&notes_file), &out, true).unwrap();
        let manifest = Manifest::parse(&std::fs::read(&out).unwrap()).unwrap();
        assert_eq!(manifest.notes.as_deref(), Some("First 1.0.0 release with \"Back to normal Dota\" fix."));
    }

    #[test]
    fn find_matches_queries_with_slashes_anywhere_in_the_path() {
        let packed = vpk::build(&[
            PackFile { path: "resource/localization/items_english.txt", data: b"en" },
            PackFile { path: "resource/localization/items_russian.txt", data: b"ru" },
            PackFile { path: "scripts/items/items_game.txt", data: b"ig" },
        ])
        .unwrap();
        let archive = Archive::from_bytes(PathBuf::from("pak01_dir.vpk"), packed).unwrap();
        let hits: Vec<String> = find_matches(&archive, "localization/items_").into_iter().map(|(p, ..)| p).collect();
        assert_eq!(hits, ["resource/localization/items_english.txt", "resource/localization/items_russian.txt"]);
        let backslashes: Vec<String> = find_matches(&archive, r"Localization\Items_English").into_iter().map(|(p, ..)| p).collect();
        assert_eq!(backslashes, ["resource/localization/items_english.txt"]);
    }

    const PERSONA_WITHOUT_ROOM: &str = r#""items_game" { "items" {
        "1" { "name" "Pudge's Hook" "prefab" "default_item" "item_slot" "weapon" "used_by_heroes" { "npc_dota_hero_pudge" "1" } }
        "5" { "name" "Pudge's Persona" "prefab" "default_item" "item_slot" "persona_selector" "used_by_heroes" { "npc_dota_hero_pudge" "1" } }
        "6" { "name" "Pudge Persona Weapon" "prefab" "default_item" "item_slot" "weapon_persona_1" "used_by_heroes" { "npc_dota_hero_pudge" "1" } }
        "8" { "name" "Pudge Persona Costume" "prefab" "default_item" "item_slot" "armor_persona_1" "used_by_heroes" { "npc_dota_hero_pudge" "1" } }
        "20" { "name" "The Toy Butcher" "prefab" "wearable" "item_slot" "persona_selector" "used_by_heroes" { "npc_dota_hero_pudge" "1" }
            "visuals" { "asset_modifier" { "type" "persona" "persona" "1" } } }
    } }"#;

    fn try_all_on(items_game: &str) -> Result<()> {
        on_a_game(items_game, &[], try_all)
    }

    fn on_a_game(items_game: &str, others: &[(&str, &[u8])], check: fn(&DotaInstall) -> Result<()>) -> Result<()> {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("game");
        std::fs::create_dir_all(game.join("bin").join("win64")).unwrap();
        std::fs::create_dir_all(game.join("dota")).unwrap();
        std::fs::write(game.join("bin").join("win64").join("dota2.exe"), b"").unwrap();
        let mut files = vec![PackFile { path: engine::ITEMS_GAME, data: items_game.as_bytes() }];
        files.extend(others.iter().map(|&(path, data)| PackFile { path, data }));
        std::fs::write(game.join("dota").join("pak01_dir.vpk"), vpk::build(&files).unwrap()).unwrap();
        check(&DotaInstall::at(dir.path()).unwrap())
    }

    fn compiled_with(tag: &[u8; 4], block: &[u8]) -> Vec<u8> {
        let mut file = Vec::new();
        file.extend_from_slice(&(28 + block.len() as u32).to_le_bytes());
        file.extend_from_slice(&[12, 0, 1, 0]);
        file.extend_from_slice(&8u32.to_le_bytes());
        file.extend_from_slice(&1u32.to_le_bytes());
        file.extend_from_slice(tag);
        file.extend_from_slice(&8u32.to_le_bytes());
        file.extend_from_slice(&(block.len() as u32).to_le_bytes());
        file.extend_from_slice(block);
        file
    }

    #[test]
    fn try_all_fails_where_a_look_for_the_map_that_is_offered_does() {
        const LOOK: &str = r#""items_game" { "player_loadout_slots" { "0" "map_effect" } "items" {
            "18380" { "name" "Graphic" "prefab" "map_effect" "item_slot" "map_effect"
                "visuals" { "asset_modifier" { "type" "map_effect" "asset" "map_shader" "modifier" "materials/dev/graphic.vmat" } } }
        } }"#;
        let damaged = compiled_with(b"DATA", b"\x043VK");
        let own = ("materials/dev/deferred_post_process.vmat_c", b"own".as_slice());
        let mist = ("materials/models/effects/mist_00_color_psd_e168b78b.vtex_c", b"mist".as_slice());
        let error = on_a_game(LOOK, &[own, mist, ("materials/dev/graphic.vmat_c", &damaged)], try_all).unwrap_err();
        assert_eq!(error.to_string(), "1 picks FAILED");
        on_a_game(LOOK, &[own, mist, ("materials/dev/graphic.vmat_c", b"whole")], try_all).unwrap();
        on_a_game(LOOK, &[own, mist], try_all).unwrap();
    }

    #[test]
    fn a_body_that_is_not_put_in_order_counts_once() {
        const BODY: &str = r#""items_game" { "items" {
            "7" { "name" "Other Body" "prefab" "wearable" "item_slot" "head" "used_by_heroes" { "npc_dota_hero_antimage" "1" }
                "visuals" { "asset_modifier" { "type" "entity_model" "asset" "npc_dota_hero_antimage" "modifier" "models/heroes/antimage_female/antimage_female.vmdl" } } }
        } }"#;
        let hero = br#""DOTAHeroes" { "npc_dota_hero_antimage" { "Model" "models/heroes/antimage/antimage.vmdl" } }"#;
        let model = compiled_with(b"DATA", b"");
        let error = on_a_game(
            BODY,
            &[
                ("scripts/npc/heroes/npc_dota_hero_antimage.txt", hero),
                ("models/heroes/antimage/antimage.vmdl_c", &model),
                ("models/heroes/antimage_female/antimage_female.vmdl_c", &model),
            ],
            aseq_check,
        )
        .unwrap_err();
        let all = aseq::aligned_model_paths().len() + aseq::CHECKED_LOOPS.len();
        assert_eq!(error.to_string(), format!("0 ASEQ round-trips and {all} alignments FAILED"));
    }

    #[test]
    fn an_eye_is_told_by_its_name_whatever_letters_that_has() {
        assert!(is_on_an_eye("attach_eye_l") && is_on_an_eye("Attach_Eye_R"));
        assert!(!is_on_an_eye("attach_eye") && !is_on_an_eye("attach_hitloc"));
        assert!(!is_on_an_eye("attach_eye\u{e9}l"), "a letter of two bytes across the end of the prefix");
    }

    #[test]
    fn try_all_fails_where_a_pick_fails() {
        assert!(try_all_on(&PERSONA_WITHOUT_ROOM.replace("armor_persona_1", "weapon_persona_2")).is_ok());
        assert!(try_all_on(PERSONA_WITHOUT_ROOM).is_err(), "a pick FAILED, and try-all said all was well");
    }

    #[test]
    fn a_default_item_that_shows_an_effect_wrong_is_refused() {
        const ALIAS: &str = "particles/dme_trails/new.vpcf";
        let create = |file: &str| format!(r#""asset_modifier" {{ "type" "particle_create" "modifier" "{file}" }}"#);
        let point = |number: u32, position: &str| {
            format!(r#""asset_modifier" {{ "type" "particle_control_point" "asset" "{ALIAS}" "control_point_number" "{number}" "cp_position" "{position}" }}"#)
        };
        let check = |blocks: &[&String], color| {
            let blocks: String = blocks.iter().map(|block| block.as_str()).collect();
            let text = format!(r#""items_game" {{ "items" {{ "1" {{ "visuals" {{ {blocks} }} }} }} }}"#);
            let game = ItemsGame::parse(text.as_bytes()).unwrap();
            verify_aliased_visuals(game.item("1").unwrap(), ALIAS, "particles/old.vpcf", color, "trail").map_err(|error| error.to_string())
        };
        let (new, old, orange, on) = (create(ALIAS), create("particles/old.vpcf"), point(15, "255 120 50"), point(16, "1 0 0"));
        let color = Some([255, 120, 50]);
        check(&[&new, &orange, &on], color).unwrap();
        check(&[&new], None).unwrap();
        for (blocks, color, wanted) in [
            (vec![&orange, &on], color, "has 0 particle_create blocks"),
            (vec![&new, &new, &orange, &on], color, "has 2 particle_create blocks"),
            (vec![&new, &old, &orange, &on], color, "still has 1 unaliased"),
            (vec![&new, &point(15, "50 171 220"), &on], color, "(false) or CP16=\"1 0 0\" (true)"),
            (vec![&new, &orange], color, "(true) or CP16=\"1 0 0\" (false)"),
            (vec![&new, &orange, &on], None, "unexpectedly has CP overrides"),
        ] {
            let error = check(&blocks, color).unwrap_err();
            assert!(error.contains(wanted), "{wanted}: {error}");
        }
    }
}
