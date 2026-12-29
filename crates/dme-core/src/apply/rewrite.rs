use std::borrow::Cow;
use std::ops::Range;

use crate::effects;
use crate::error::{Error, Result};
use crate::items::{self, AttachedEffect, Item};
pub(crate) use crate::items::{as_str as as_text, number_of as parse_number};
use crate::kv::{Block, Pair, Value};
use crate::resource;

use super::{Effects, LOOKS, NOT_COPIED};

const FILE_ENDINGS: &[&str] = &[".vmdl", ".vpcf", ".vmap"];

const CREATES: &[u8] = b"particle_create";

pub(super) const SKIP_MODEL_COMBINE: &str = "skip_model_combine";

const STRIPPED_MODIFIER_TYPES: &[&str] = &[
    "portrait_background_model",
    "pet",
    "hex_model",
    "model_skin_remap",
    "custom_kill_effect",
    "mvp_map_override",
    "rubick_arcana",
    "rubick_arcana_follower",
    "particle_snapshot",
];

fn is_nonexistent_particle(path: &str) -> bool {
    resource::normal_cow(path).starts_with("particles/reftononexistentsystem/")
}

pub(super) fn is_stripped_visual(block: Block<'_>) -> bool {
    let Some(kind) = block.str("type") else { return false };
    if listed(STRIPPED_MODIFIER_TYPES, kind) {
        return true;
    }
    if is(kind, "particle")
        && (block.str("asset").and_then(as_text).is_some_and(is_nonexistent_particle)
            || block.str("modifier").and_then(as_text).is_some_and(is_nonexistent_particle))
    {
        return true;
    }
    is(kind, "particle_create")
        && block.str("asset").is_some_and(|asset| ends_with_ascii_ci(asset.trim_ascii(), b".vmdl"))
}

type Comparison = fn(&u32, &u32) -> bool;
const COMPARISONS: &[(&str, Comparison)] = &[("==", u32::eq), ("!=", u32::ne), (">=", u32::ge), ("<=", u32::le), (">", u32::gt), ("<", u32::lt)];

fn eval_arcana_rule(rule: &[u8], active_level: u32) -> Option<bool> {
    let text = std::str::from_utf8(rule).ok()?.trim();
    let rest = text
        .get(.."arcana_level".len())
        .filter(|head| head.eq_ignore_ascii_case("arcana_level"))
        .map(|_| text["arcana_level".len()..].trim_start())?;
    let (compare, rhs) = COMPARISONS.iter().find_map(|(sign, compare)| Some((compare, rest.strip_prefix(sign)?)))?;
    Some(compare(&active_level, &rhs.trim().parse().ok()?))
}

fn resolved_arcana_auto_style(item: &Item<'_>, active_level: u32) -> Option<u32> {
    let styles = item.styles();
    if styles.is_empty() {
        return None;
    }
    let mut matched = None;
    for s in &styles {
        let rule = s.block.str(items::AUTO_STYLE_RULE)?;
        if eval_arcana_rule(rule, active_level)? && matched.is_none() {
            matched = Some(s.index);
        }
    }
    matched.or_else(|| Some(styles[0].index))
}

fn chosen_arcana_level<'a>(blocks: impl Iterator<Item = Block<'a>>, active_level: u32) -> Option<u32> {
    blocks
        .filter_map(|block| block.str("required_arcana_level").and_then(parse_number))
        .filter(|&level| level <= active_level)
        .max()
}

pub(super) type Part<'a> = (&'a [u8], Cow<'a, [u8]>);

pub(super) struct Rewritten<'a> {
    pub parts: Vec<Part<'a>>,
    pub model: Option<&'a [u8]>,
}

pub(super) fn as_written<'a>(src: &'a [u8], default: &Item<'a>) -> Rewritten<'a> {
    let parts = default.block.pairs().map(|pair| (pair.key, Cow::Borrowed(&src[pair.start..pair.end]))).collect();
    Rewritten { parts, model: default.model.map(str::as_bytes) }
}

pub(super) fn without_looks<'a>(src: &'a [u8], default: &Item<'a>) -> Rewritten<'a> {
    let mut parts: Vec<Part<'a>> = default
        .block
        .pairs()
        .filter(|pair| !listed(LOOKS, pair.key))
        .map(|pair| (pair.key, Cow::Borrowed(&src[pair.start..pair.end])))
        .collect();
    let skip = [Cow::Owned(string_pair(SKIP_MODEL_COMBINE, b"1"))];
    parts.push((b"visuals".as_slice(), Cow::Owned(new_block_pair(src, default.block, "visuals", &skip))));
    Rewritten { parts, model: None }
}

pub(super) fn with_looks<'a>(src: &'a [u8], default: Block<'a>, item: &Item<'a>, style: u32, slot: &str, arcana_level: u32) -> Result<Rewritten<'a>> {
    let auto_style = item.switches_styles_itself();
    let resolved_auto = if auto_style { resolved_arcana_auto_style(item, arcana_level) } else { None };
    let (effective_style, should_bake) = match resolved_auto {
        Some(resolved) => (resolved, true),
        None => (style, !auto_style && (style > 0 || !item.styles().is_empty())),
    };
    let baked = if should_bake { Some(bake_style(src, item, effective_style, arcana_level)?) } else { None };

    let mut copied: Vec<Part<'a>> = Vec::new();
    let mut has_visuals = false;
    for pair in item.block.pairs().filter(|pair| !listed(NOT_COPIED, pair.key)) {
        if is(pair.key, "visuals") {
            has_visuals = true;
            let text = match &baked {
                Some(baked) => Cow::Owned(baked.visuals.clone()),
                None => match pair.value {
                    Value::Block(visuals) => Cow::Owned(sanitize_visuals_pair(src, &pair, visuals, auto_style, arcana_level)),
                    Value::Str(_) => Cow::Borrowed(&src[pair.start..pair.end]),
                },
            };
            copied.push((pair.key, text));
            continue;
        }
        let text = match &baked {
            Some(Baked { model: Some(model), .. }) if is(pair.key, "model_player") => {
                Cow::Owned(string_pair("model_player", model))
            }
            Some(Baked { icon: Some(icon), .. }) if is(pair.key, "image_inventory") => {
                Cow::Owned(string_pair("image_inventory", icon))
            }
            _ => Cow::Borrowed(&src[pair.start..pair.end]),
        };
        copied.push((pair.key, text));
    }
    if !has_visuals {
        let skip = [Cow::Owned(string_pair(SKIP_MODEL_COMBINE, b"1"))];
        copied.push((b"visuals".as_slice(), Cow::Owned(new_block_pair(src, default, "visuals", &skip))));
    }
    let style_model = baked.as_ref().and_then(|baked| baked.model);
    if let Some(model) = style_model.or(item.model.map(str::as_bytes))
        && !copied.iter().any(|(key, _)| is(key, "model_player"))
    {
        copied.push((b"model_player".as_slice(), Cow::Owned(string_pair("model_player", model))));
    }

    let kept = default
        .pairs()
        .filter(|pair| !listed(LOOKS, pair.key))
        .filter(|pair| !copied.iter().any(|(key, _)| key.eq_ignore_ascii_case(pair.key)));
    let mut parts: Vec<Part<'a>> = kept
        .map(|pair| match pair.value {
            Value::Str(named) if is(pair.key, "item_slot") && !named.eq_ignore_ascii_case(slot.as_bytes()) => {
                (pair.key, Cow::Owned(string_pair("item_slot", slot.as_bytes())))
            }
            _ => (pair.key, Cow::Borrowed(&src[pair.start..pair.end])),
        })
        .collect();
    parts.extend(copied);

    Ok(Rewritten { parts, model: style_model.or(item.model.map(str::as_bytes)) })
}

pub(super) struct Visual {
    pub text: Vec<u8>,
    pub mark: Option<u32>,
    replaces: Option<(Vec<u8>, Vec<u8>)>,
    system: Option<Vec<u8>>,
    creates: bool,
    pub kind: Option<Vec<u8>>,
}

impl Visual {
    pub(super) fn new(pair: &Pair<'_>, text: Vec<u8>) -> Visual {
        let block = pair.value.as_block();
        let value = |key: &str| block.and_then(|block| block.str(key));
        let kind = value("type").map(<[u8]>::to_ascii_lowercase);
        let replaces = match (&kind, value("asset")) {
            (Some(kind), Some(asset)) if !asset.is_empty() => {
                if kind == b"activity" {
                    value("modifier")
                        .map(<[u8]>::trim_ascii)
                        .filter(|modifier| !modifier.is_empty())
                        .map(|modifier| {
                            let mut what = asset.to_ascii_lowercase();
                            what.push(b'\0');
                            what.extend(modifier.iter().map(u8::to_ascii_lowercase));
                            (kind.clone(), what)
                        })
                } else {
                    let mut what = asset.to_ascii_lowercase();
                    if let Some(number) = value("control_point_number") {
                        what.push(b'#');
                        what.extend_from_slice(number.trim_ascii());
                    }
                    Some((kind.clone(), what))
                }
            }
            _ => None,
        };
        let creates = kind.as_ref().is_some_and(|kind| kind == CREATES);
        let brings = creates || kind.as_ref().is_some_and(|kind| kind == b"particle");
        let system = value("modifier").filter(|_| brings).map(<[u8]>::to_vec);
        Visual { text, mark: value(items::EFFECTS_MARK).and_then(parse_number), replaces, system, creates, kind }
    }

    fn made(text: Vec<u8>) -> Visual {
        let read = Block::document(&text).pairs().next().map(|pair| Visual::new(&pair, Vec::new()));
        let read = read.unwrap_or(Visual { text: Vec::new(), mark: None, replaces: None, system: None, creates: false, kind: None });
        Visual { text, ..read }
    }
}

pub(super) struct Visuals {
    at: Option<usize>,
    old: Option<Vec<u8>>,
    pub shown: Vec<Visual>,
}

impl Visuals {
    pub(super) fn of(parts: &[Part<'_>]) -> Result<Visuals> {
        let at = parts.iter().position(|(key, _)| is(key, "visuals"));
        let old: Option<Vec<u8>> = at.map(|at| parts[at].1.to_vec());
        let shown = match &old {
            Some(text) => {
                let block = Block::document(text).pairs().next().and_then(|pair| pair.value.as_block());
                let block = block.ok_or_else(|| Error::format("the item database", "an item's visuals are not a block"))?;
                block.pairs().map(|inner| Visual::new(&inner, text[inner.start..inner.end].to_vec())).collect()
            }
            None => Vec::new(),
        };
        Ok(Visuals { at, old, shown })
    }

    pub(super) fn add(&mut self, new: Visual) {
        if new.replaces.is_some() {
            self.shown.retain(|old| old.replaces != new.replaces);
        }
        self.shown.push(new);
    }

    pub(super) fn put_back<'a>(self, src: &'a [u8], default: Block<'a>, parts: &mut Vec<Part<'a>>) -> usize {
        if self.at.is_none() && self.shown.is_empty() {
            return 0;
        }
        let texts: Vec<Cow<'_, [u8]>> = self.shown.iter().map(|visual| Cow::Borrowed(visual.text.as_slice())).collect();
        let was = self.old.as_deref().and_then(|text| {
            let pair = Block::document(text).pairs().next()?;
            Some((text, pair, pair.value.as_block()?))
        });
        let visuals = match was {
            Some((text, pair, block)) => rewrite_pair(text, &pair, block, &texts),
            None => new_block_pair(src, default, "visuals", &texts),
        };
        match self.at {
            Some(at) => parts[at].1 = Cow::Owned(visuals),
            None => parts.push((b"visuals".as_slice(), Cow::Owned(visuals))),
        }
        self.shown.len()
    }
}

pub(super) struct Added {
    pub text: Vec<u8>,
    pub blocks: usize,
}

pub(super) fn add_effects(src: &[u8], layout: &Layout<'_>, visuals: &mut Visuals, effects: &[Effects<'_, '_>], arcana_level: u32) -> Result<Vec<Added>> {
    let mut added = Vec::new();
    for one in effects {
        let (incoming, states) = if one.item.switches_styles_itself() {
            effects_of_states(src, layout, one.item, one.number, &visuals.shown)
        } else {
            let blocks = one.item.effects_in_style(one.number, one.style);
            let eligible: Vec<Pair<'_>> = blocks
                .into_iter()
                .filter(|pair| !pair.value.as_block().is_some_and(is_stripped_visual))
                .collect();
            let chosen_arcana = chosen_arcana_level(eligible.iter().filter_map(|p| p.value.as_block()), arcana_level);
            let incoming = eligible.iter().filter_map(|pair| {
                let block = pair.value.as_block();
                let req_arcana = block.and_then(|b| b.str("required_arcana_level")).and_then(parse_number);
                if let Some(req) = req_arcana
                    && chosen_arcana != Some(req)
                {
                    return None;
                }
                let strip_style = block.is_some_and(|b| b.str("style").and_then(parse_number).is_some_and(|style| style > 0));
                let strip_arcana = req_arcana.is_some();
                let text = match block {
                    Some(b) if strip_style && strip_arcana => without_keys(src, pair, b, &["style", "required_arcana_level"]),
                    Some(b) if strip_style => without_key(src, pair, b, "style"),
                    Some(b) if strip_arcana => without_key(src, pair, b, "required_arcana_level"),
                    _ => src[pair.start..pair.end].to_vec(),
                };
                Some(Visual::new(pair, text))
            });
            (incoming.collect(), None)
        };
        if incoming.is_empty() {
            let name = one.item.name.unwrap_or(one.item.id);
            return Err(Error::NotFound(format!("{name} has no ability effects for the {} slot in style {}", one.slot, one.style)));
        }
        visuals
            .shown
            .retain(|old| old.mark != Some(one.number) && !incoming.iter().any(|new| new.replaces.is_some() && new.replaces == old.replaces));
        let texts: Vec<&[u8]> = incoming.iter().map(|new| new.text.as_slice()).collect();
        added.push(Added { text: texts.join(b"\n".as_slice()), blocks: 0 });
        visuals.shown.extend(incoming);
        visuals.shown.extend(states);
    }
    Ok(added)
}

fn effects_of_states(src: &[u8], layout: &Layout<'_>, item: &Item<'_>, number: u32, shown: &[Visual]) -> (Vec<Visual>, Option<Visual>) {
    let blocks: Vec<Pair<'_>> = item
        .effects_for(number)
        .into_iter()
        .filter(|pair| !pair.value.as_block().is_some_and(is_stripped_visual))
        .collect();
    let state_of = |pair: &Pair<'_>| pair.value.as_block().and_then(|block| block.str("style")).and_then(parse_number);
    let what = |pair: &Pair<'_>| {
        let fields = pair.value.as_block().into_iter().flat_map(|block| block.pairs()).filter(|inner| !is(inner.key, "style"));
        let mut fields: Vec<(Vec<u8>, Vec<u8>)> = fields
            .map(|inner| {
                let value = match inner.value {
                    Value::Str(text) => text.trim_ascii().to_ascii_lowercase(),
                    Value::Block(_) => src[inner.start..inner.end].to_vec(),
                };
                (inner.key.to_ascii_lowercase(), value)
            })
            .collect();
        fields.sort();
        fields
    };
    let replaces = |pair: &Pair<'_>| Visual::new(pair, Vec::new()).replaces;
    let states: Vec<u32> = item.styles().iter().map(|style| style.index).collect();
    let in_every_state = |pair: &Pair<'_>| {
        let mine = what(pair);
        states.iter().all(|&state| blocks.iter().any(|other| state_of(other).is_none_or(|marked| marked == state) && what(other) == mine))
    };
    let alone = |pair: &Pair<'_>| {
        let visual = Visual::new(pair, Vec::new());
        visual.kind.as_deref() != Some(b"activity")
            && visual.replaces.is_some()
            && blocks.iter().all(|other| replaces(other) != visual.replaces || what(other) == what(pair))
    };
    let keeps_its_mark = |pair: &Pair<'_>| state_of(pair).is_some() && !in_every_state(pair) && !alone(pair);

    let theirs = shown.iter().find_map(|visual| rules_of_states(&visual.text));
    let ours = rules_of(item);
    let go_through = blocks.iter().any(keeps_its_mark) && theirs.as_ref().is_none_or(|theirs| *theirs == ours);
    let first = states.first().copied().unwrap_or(0);
    let (mut incoming, mut taken) = (Vec::new(), Vec::new());
    for pair in &blocks {
        if keeps_its_mark(pair) {
            if go_through {
                incoming.push(Visual::new(pair, src[pair.start..pair.end].to_vec()));
                continue;
            }
            if state_of(pair) != Some(first) {
                continue;
            }
        }
        let mine = what(pair);
        if taken.contains(&mine) {
            continue;
        }
        taken.push(mine);
        incoming.push(Visual::new(pair, written_without(src, pair, "style")));
    }
    let states = (go_through && theirs.is_none()).then(|| states_pair(layout, item));
    (incoming, states)
}

fn rules_of(item: &Item<'_>) -> Vec<Vec<u8>> {
    item.styles().iter().map(|style| rule_text(style.block.str(items::AUTO_STYLE_RULE))).collect()
}

fn rules_of_states(text: &[u8]) -> Option<Vec<Vec<u8>>> {
    let pair = Block::document(text).pairs().next().filter(|pair| is(pair.key, "styles"))?;
    let styles = pair.value.as_block()?;
    Some(styles.pairs().map(|style| rule_text(style.value.as_block().and_then(|block| block.str(items::AUTO_STYLE_RULE)))).collect())
}

fn rule_text(rule: Option<&[u8]>) -> Vec<u8> {
    rule.unwrap_or_default().iter().filter(|byte| !byte.is_ascii_whitespace()).map(u8::to_ascii_lowercase).collect()
}

fn states_pair(layout: &Layout<'_>, item: &Item<'_>) -> Visual {
    let line = [layout.newline, &layout.pair_indent, b"\t".as_slice()].concat();
    let inner = [line.as_slice(), b"\t"].concat();
    let state = |style: &items::Style<'_>| {
        let rule = style.block.str(items::AUTO_STYLE_RULE).map(|rule| string_pair(items::AUTO_STYLE_RULE, rule));
        block_pair(&style.index.to_string(), &inner, rule.as_slice())
    };
    let states: Vec<Vec<u8>> = item.styles().iter().map(state).collect();
    Visual::made(block_pair("styles", &line, &states))
}

pub(super) fn gem_blocks(layout: &Layout<'_>, visuals: &Visuals, effect: &AttachedEffect<'_>) -> Vec<Visual> {
    let comes_with_it = |visual: &Visual| visual.creates && visual.system.as_deref().is_some_and(|system| system.eq_ignore_ascii_case(effect.system.as_bytes()));
    if visuals.shown.iter().any(comes_with_it) {
        return Vec::new();
    }
    vec![made_block(layout, &[("type", CREATES), ("modifier", effect.system.as_bytes())])]
}

pub(crate) fn trail_blocks(
    layout: &Layout<'_>,
    existing: &mut Visuals,
    alias_system: &str,
    orig_system: &str,
    color: Option<[u8; 3]>,
) -> Vec<Visual> {
    let alias_norm = resource::normal(alias_system);
    let orig_norm = resource::normal(orig_system);
    let creates = |visual: &Visual, wanted: &str| {
        visual.creates && visual.system.as_deref().and_then(as_text).is_some_and(|known| resource::normal_cow(known) == wanted)
    };
    if orig_norm != alias_norm {
        existing.shown.retain(|visual| !creates(visual, &orig_norm));
    }
    let already_creates_alias = existing.shown.iter().any(|visual| creates(visual, &alias_norm));
    let mut out = Vec::with_capacity(3);
    if !already_creates_alias {
        out.push(made_block(layout, &[("type", CREATES), ("modifier", alias_system.as_bytes())]));
    }
    if let Some(rgb) = color {
        let rgb_text = crate::trails::rgb_string(rgb);
        out.push(made_block(
            layout,
            &[
                ("type", b"particle_control_point"),
                ("asset", alias_system.as_bytes()),
                ("control_point_number", b"15"),
                ("cp_position", rgb_text.as_bytes()),
            ],
        ));
        out.push(made_block(
            layout,
            &[
                ("type", b"particle_control_point"),
                ("asset", alias_system.as_bytes()),
                ("control_point_number", b"16"),
                ("cp_position", b"1 0 0"),
            ],
        ));
    }
    out
}

pub(super) fn event_visuals(src: &[u8], layout: &Layout<'_>, blocks: &[Pair<'_>]) -> Vec<Visual> {
    let mut out = Vec::with_capacity(blocks.len());
    for pair in blocks {
        let text = if effects::is_synthetic_pair(pair) {
            format_event_block(layout, pair, None)
        } else {
            written_without(src, pair, "criteria")
        };
        out.push(Visual::new(pair, text));
        if let Some(block) = pair.value.as_block()
            && let Some(mirror) = effects::mirrored_asset(block)
            && !blocks_target_asset(blocks, mirror)
        {
            out.push(Visual::made(format_event_block(layout, pair, Some(mirror))));
        }
    }
    out
}

pub(super) fn event_texts(src: &[u8], blocks: &[Pair<'_>]) -> Vec<Vec<u8>> {
    let default_layout = Layout { newline: b"\n", pair_indent: b"\t\t\t".to_vec(), closing_indent: b"\t\t" };
    event_visuals(src, &default_layout, blocks).into_iter().map(|visual| visual.text).collect()
}

fn blocks_target_asset(blocks: &[Pair<'_>], wanted: &str) -> bool {
    blocks.iter().any(|pair| {
        pair.value
            .as_block()
            .and_then(|block| block.str("asset"))
            .and_then(as_text)
            .is_some_and(|asset| resource::normal_cow(asset).as_ref() == wanted)
    })
}

fn format_event_block(layout: &Layout<'_>, pair: &Pair<'_>, override_asset: Option<&str>) -> Vec<u8> {
    let mut fields: Vec<(&str, &[u8])> = Vec::new();
    if let Some(block) = pair.value.as_block() {
        for inner in block.pairs() {
            if is(inner.key, "criteria") {
                continue;
            }
            if let (Ok(key), Value::Str(val)) = (std::str::from_utf8(inner.key), inner.value) {
                let value = if let Some(asset) = override_asset
                    && key.eq_ignore_ascii_case("asset")
                {
                    asset.as_bytes()
                } else {
                    val
                };
                fields.push((key, value));
            }
        }
    }
    made_pair(layout, "asset_modifier", &fields)
}

pub(super) fn written_without(src: &[u8], pair: &Pair<'_>, key: &str) -> Vec<u8> {
    match pair.value.as_block().filter(|block| block.get(key).is_some()) {
        Some(block) => without_key(src, pair, block, key),
        None => src[pair.start..pair.end].to_vec(),
    }
}

pub(super) fn made_block(layout: &Layout<'_>, fields: &[(&str, &[u8])]) -> Visual {
    Visual::made(made_pair(layout, "asset_modifier", fields))
}

fn made_pair(layout: &Layout<'_>, key: &str, fields: &[(&str, &[u8])]) -> Vec<u8> {
    let line = [layout.newline, &layout.pair_indent, b"\t".as_slice()].concat();
    let fields: Vec<Vec<u8>> = fields.iter().map(|(key, value)| string_pair(key, value)).collect();
    block_pair(key, &line, &fields)
}

pub(super) fn put_in_sockets<'a>(src: &'a [u8], default: Block<'a>, parts: &mut Vec<Part<'a>>, held: &[Vec<u8>]) -> usize {
    const KEY: &str = "static_attributes";
    let new = held.iter().map(|socket| Cow::Borrowed(socket.as_slice()));
    let Some(at) = parts.iter().position(|(key, _)| is(key, KEY)) else {
        if !held.is_empty() {
            parts.push((KEY.as_bytes(), Cow::Owned(new_block_pair(src, default, KEY, &new.collect::<Vec<_>>()))));
        }
        return held.len();
    };
    let text = parts[at].1.to_vec();
    let read = Block::document(&text).pairs().next().and_then(|pair| Some((pair, pair.value.as_block()?)));
    let Some((pair, block)) = read else { return 0 };
    let is_a_socket = |inner: &Pair<'_>| items::socket_number(inner.key).is_some();
    if held.is_empty() && !block.pairs().any(|inner| is_a_socket(&inner)) {
        return 0;
    }
    let kept = block.pairs().filter(|inner| !is_a_socket(inner)).map(|inner| Cow::Borrowed(&text[inner.start..inner.end]));
    let texts: Vec<Cow<'_, [u8]>> = kept.chain(new).collect();
    parts[at].1 = Cow::Owned(rewrite_pair(&text, &pair, block, &texts));
    held.len()
}

fn arcana_level_in(visuals: Block<'_>, style: Option<u32>, active_level: u32) -> Option<u32> {
    let applies = |pair: &Pair<'_>, block: Block<'_>| {
        style.is_none_or(|style| !is(pair.key, "styles") && block.str("style").and_then(parse_number).is_none_or(|s| s == style))
    };
    let blocks = visuals.pairs().filter_map(|pair| pair.value.as_block().filter(|&block| !is_stripped_visual(block) && applies(&pair, block)));
    chosen_arcana_level(blocks, active_level)
}

fn shown_effect<'a>(src: &'a [u8], pair: &Pair<'_>, effect: Block<'_>, style: Option<u32>, chosen: Option<u32>) -> Option<Cow<'a, [u8]>> {
    let mark = |key| effect.str(key).and_then(parse_number);
    let (for_style, for_level) = (style.and(mark("style")), mark("required_arcana_level"));
    if (for_style.is_some() && for_style != style) || (for_level.is_some() && for_level != chosen) {
        return None;
    }
    Some(match (for_style.is_some(), for_level.is_some()) {
        (true, true) => Cow::Owned(without_keys(src, pair, effect, &["style", "required_arcana_level"])),
        (true, false) => Cow::Owned(without_key(src, pair, effect, "style")),
        (false, true) => Cow::Owned(without_key(src, pair, effect, "required_arcana_level")),
        (false, false) => Cow::Borrowed(&src[pair.start..pair.end]),
    })
}

struct Baked<'a> {
    visuals: Vec<u8>,
    model: Option<&'a [u8]>,
    icon: Option<&'a [u8]>,
}

fn bake_style<'a>(src: &'a [u8], item: &Item<'a>, style: u32, arcana_level: u32) -> Result<Baked<'a>> {
    let name = item.name.unwrap_or(item.id);
    let no_style = || Error::NotFound(format!("{name} has no style {style}"));
    let chosen = item.styles().into_iter().find(|s| s.index == style).ok_or_else(no_style)?.block;
    let (visuals_pair, visuals) = item
        .block
        .pairs()
        .find_map(|pair| Some((pair, pair.value.as_block().filter(|_| is(pair.key, "visuals"))?)))
        .ok_or_else(no_style)?;

    let chosen_arcana = arcana_level_in(visuals, Some(style), arcana_level);
    let skin = chosen.str("skin");
    let entity_scale_flying = chosen.str("entity_scale_flying");
    let body_groups = chosen.block("body_groups");
    let mut parts: Vec<Cow<'_, [u8]>> = Vec::new();
    let mut skin_written = false;
    let mut scale_flying_written = false;
    let mut body_groups_written = false;
    let mut skip_written = false;
    let make_body_groups = |bg: Block<'a>| {
        let entries: Vec<Cow<'a, [u8]>> = bg.pairs().map(|p| Cow::Borrowed(&src[p.start..p.end])).collect();
        new_block_pair(src, visuals, "body_groups", &entries)
    };
    for pair in visuals.pairs() {
        let as_written = Cow::Borrowed(&src[pair.start..pair.end]);
        match pair.value {
            Value::Block(_) if is(pair.key, "styles") => {}
            Value::Block(_) if body_groups.is_some() && is(pair.key, "body_groups") => {
                if !body_groups_written
                    && let Some(bg) = body_groups
                {
                    parts.push(Cow::Owned(make_body_groups(bg)));
                    body_groups_written = true;
                }
            }
            Value::Block(effect) if is_stripped_visual(effect) => {}
            Value::Block(effect) => parts.extend(shown_effect(src, &pair, effect, Some(style), chosen_arcana)),
            Value::Str(_) if is(pair.key, SKIP_MODEL_COMBINE) => {
                if !skip_written {
                    parts.push(Cow::Owned(string_pair(SKIP_MODEL_COMBINE, b"1")));
                    skip_written = true;
                }
            }
            Value::Str(_) if entity_scale_flying.is_some() && is(pair.key, "entity_scale_flying") => {
                if !scale_flying_written
                    && let Some(scale) = entity_scale_flying
                {
                    parts.push(Cow::Owned(string_pair("entity_scale_flying", scale)));
                    scale_flying_written = true;
                }
            }
            Value::Str(_) => match skin.filter(|_| is(pair.key, "skin")) {
                Some(skin) => {
                    parts.push(Cow::Owned(string_pair("skin", skin)));
                    skin_written = true;
                }
                None => parts.push(as_written),
            },
        }
    }
    if let Some(bg) = body_groups
        && !body_groups_written
    {
        parts.push(Cow::Owned(make_body_groups(bg)));
    }
    if let Some(scale) = entity_scale_flying
        && !scale_flying_written
    {
        parts.insert(0, Cow::Owned(string_pair("entity_scale_flying", scale)));
    }
    if let Some(skin) = skin
        && !skin_written
    {
        parts.insert(0, Cow::Owned(string_pair("skin", skin)));
    }
    if !skip_written {
        parts.insert(0, Cow::Owned(string_pair(SKIP_MODEL_COMBINE, b"1")));
    }

    let icon = chosen.str("alternate_icon").and_then(|index| {
        let index = std::str::from_utf8(index).ok()?;
        visuals.block("alternate_icons")?.block(index)?.str("icon_path")
    });
    Ok(Baked {
        visuals: rewrite_pair(src, &visuals_pair, visuals, &parts),
        model: chosen.str("model_player"),
        icon,
    })
}

fn sanitize_visuals_pair(src: &[u8], pair: &Pair<'_>, visuals: Block<'_>, auto_style: bool, arcana_level: u32) -> Vec<u8> {
    let has_hero_model_change = visuals.pairs().any(|inner| {
        inner
            .value
            .as_block()
            .and_then(|b| b.str("type"))
            .is_some_and(|t| t.eq_ignore_ascii_case(b"hero_model_change"))
    });
    let malformed_styles = if !auto_style && !has_hero_model_change { visuals.block("styles") } else { None };
    let style = malformed_styles.map(|_| 0);
    let style_zero_skin = malformed_styles.and_then(|styles| styles.block("0")).and_then(|s0| s0.str("skin"));

    let chosen_arcana = arcana_level_in(visuals, style, arcana_level);

    let mut parts: Vec<Cow<'_, [u8]>> = Vec::new();
    let mut skip_written = false;
    let mut skin_written = false;
    for inner in visuals.pairs() {
        match inner.value {
            Value::Block(_) if style.is_some() && is(inner.key, "styles") => {}
            Value::Block(effect) if is_stripped_visual(effect) => {}
            Value::Block(effect) => parts.extend(shown_effect(src, &inner, effect, style, chosen_arcana)),
            Value::Str(_) if is(inner.key, SKIP_MODEL_COMBINE) => {
                if !skip_written {
                    parts.push(Cow::Owned(string_pair(SKIP_MODEL_COMBINE, b"1")));
                    skip_written = true;
                }
            }
            Value::Str(_) if style_zero_skin.is_some() && is(inner.key, "skin") => {
                if !skin_written
                    && let Some(skin) = style_zero_skin
                {
                    parts.push(Cow::Owned(string_pair("skin", skin)));
                    skin_written = true;
                }
            }
            _ => parts.push(Cow::Borrowed(&src[inner.start..inner.end])),
        }
    }
    if let Some(skin) = style_zero_skin
        && !skin_written
    {
        parts.insert(0, Cow::Owned(string_pair("skin", skin)));
    }
    if !skip_written {
        parts.insert(0, Cow::Owned(string_pair(SKIP_MODEL_COMBINE, b"1")));
    }
    rewrite_pair(src, pair, visuals, &parts)
}

pub(super) fn with_skip_model_combine(src: &[u8], item_block: Block<'_>) -> Option<Vec<u8>> {
    if let Some(vis_pair) = item_block.pairs().find(|pair| is(pair.key, "visuals")) {
        let vis_block = vis_pair.value.as_block()?;
        let mut new_parts: Vec<Cow<'_, [u8]>> = Vec::new();
        let mut skip_count = 0usize;
        let mut already_one = false;
        for inner in vis_block.pairs() {
            if is(inner.key, SKIP_MODEL_COMBINE) {
                skip_count += 1;
                if skip_count == 1 {
                    already_one = inner.value.as_str().is_some_and(|val| val.trim_ascii() == b"1");
                    if already_one {
                        new_parts.push(Cow::Borrowed(&src[inner.start..inner.end]));
                    } else {
                        new_parts.push(Cow::Owned(string_pair(SKIP_MODEL_COMBINE, b"1")));
                    }
                }
            } else {
                new_parts.push(Cow::Borrowed(&src[inner.start..inner.end]));
            }
        }
        if skip_count == 1 && already_one {
            return None;
        }
        if skip_count == 0 {
            new_parts.insert(0, Cow::Owned(string_pair(SKIP_MODEL_COMBINE, b"1")));
        }
        return Some(with_pair(src, item_block, &vis_pair, vis_block, &new_parts));
    }

    let mut parts: Vec<Cow<'_, [u8]>> = item_block.pairs().map(|pair| Cow::Borrowed(&src[pair.start..pair.end])).collect();
    let skip = [Cow::Owned(string_pair(SKIP_MODEL_COMBINE, b"1"))];
    parts.push(Cow::Owned(new_block_pair(src, item_block, "visuals", &skip)));
    Some(write_block(src, item_block, &parts))
}

pub(super) fn with_particle_create(src: &[u8], item_block: Block<'_>, system: &str) -> Option<Vec<u8>> {
    let layout = Layout::of(src, item_block);
    let system_norm = resource::normal(system);
    let entry = made_pair(&layout, "asset_modifier", &[("type", CREATES), ("modifier", system.as_bytes())]);

    if let Some(vis_pair) = item_block.pairs().find(|pair| is(pair.key, "visuals")) {
        let vis_block = vis_pair.value.as_block()?;
        let already = vis_block.pairs().filter_map(|p| p.value.as_block()).any(|block| {
            block.str("type").is_some_and(|t| t.trim_ascii().eq_ignore_ascii_case(CREATES))
                && block
                    .str("modifier")
                    .and_then(as_text)
                    .is_some_and(|m| resource::normal_cow(m).as_ref() == system_norm)
        });
        if already {
            return None;
        }
        let mut new_parts: Vec<Cow<'_, [u8]>> = vis_block.pairs().map(|inner| Cow::Borrowed(&src[inner.start..inner.end])).collect();
        new_parts.push(Cow::Owned(entry));
        return Some(with_pair(src, item_block, &vis_pair, vis_block, &new_parts));
    }

    let mut parts: Vec<Cow<'_, [u8]>> = item_block.pairs().map(|pair| Cow::Borrowed(&src[pair.start..pair.end])).collect();
    let vis_entries = [Cow::Owned(entry)];
    parts.push(Cow::Owned(new_block_pair(src, item_block, "visuals", &vis_entries)));
    Some(write_block(src, item_block, &parts))
}

fn with_pair(src: &[u8], item_block: Block<'_>, pair: &Pair<'_>, block: Block<'_>, parts: &[Cow<'_, [u8]>]) -> Vec<u8> {
    [&src[item_block.start()..pair.start], &rewrite_pair(src, pair, block, parts), &src[pair.end..item_block.end()]].concat()
}

pub(super) fn without_key(src: &[u8], pair: &Pair<'_>, effect: Block<'_>, key: &str) -> Vec<u8> {
    without_keys(src, pair, effect, &[key])
}

pub(super) fn without_keys(src: &[u8], pair: &Pair<'_>, effect: Block<'_>, keys: &[&str]) -> Vec<u8> {
    let parts: Vec<Cow<'_, [u8]>> = effect
        .pairs()
        .filter(|inner| !keys.iter().any(|key| is(inner.key, key)))
        .map(|inner| Cow::Borrowed(&src[inner.start..inner.end]))
        .collect();
    rewrite_pair(src, pair, effect, &parts)
}

pub(crate) fn replace_key(src: &[u8], pair: &Pair<'_>, block: Block<'_>, key: &str, new_value: &[u8]) -> Vec<u8> {
    let parts: Vec<Cow<'_, [u8]>> = block
        .pairs()
        .map(|inner| {
            if is(inner.key, key) {
                Cow::Owned(string_pair(key, new_value))
            } else {
                Cow::Borrowed(&src[inner.start..inner.end])
            }
        })
        .collect();
    rewrite_pair(src, pair, block, &parts)
}

pub(crate) fn rewrite_pair(src: &[u8], pair: &Pair<'_>, block: Block<'_>, parts: &[Cow<'_, [u8]>]) -> Vec<u8> {
    let mut text = src[pair.start..block.start()].to_vec();
    text.extend_from_slice(&write_block(src, block, parts));
    text.push(b'}');
    text
}

pub(super) struct Layout<'s> {
    newline: &'static [u8],
    pair_indent: Vec<u8>,
    closing_indent: &'s [u8],
}

impl<'s> Layout<'s> {
    pub(super) fn of(src: &'s [u8], block: Block<'_>) -> Layout<'s> {
        let closing_indent = indent_before(src, block.end());
        Layout {
            newline: if src[block.start()..block.end()].contains(&b'\r') { b"\r\n" } else { b"\n" },
            pair_indent: match block.pairs().next() {
                Some(first) => indent_before(src, first.start).to_vec(),
                None => [closing_indent, b"\t".as_slice()].concat(),
            },
            closing_indent,
        }
    }
}

pub(super) fn write_block(src: &[u8], block: Block<'_>, parts: &[Cow<'_, [u8]>]) -> Vec<u8> {
    let layout = Layout::of(src, block);
    let mut out = Vec::new();
    for part in parts {
        out.extend_from_slice(layout.newline);
        out.extend_from_slice(&layout.pair_indent);
        out.extend_from_slice(part);
    }
    out.extend_from_slice(layout.newline);
    out.extend_from_slice(layout.closing_indent);
    out
}

fn new_block_pair(src: &[u8], within: Block<'_>, key: &str, parts: &[Cow<'_, [u8]>]) -> Vec<u8> {
    let layout = Layout::of(src, within);
    block_pair(key, &[layout.newline, &layout.pair_indent].concat(), parts)
}

fn block_pair(key: &str, line: &[u8], parts: &[impl AsRef<[u8]>]) -> Vec<u8> {
    let mut text = [b"\"", key.as_bytes(), b"\"", line, b"{"].concat();
    for part in parts {
        text.extend_from_slice(line);
        text.push(b'\t');
        text.extend_from_slice(part.as_ref());
    }
    text.extend_from_slice(line);
    text.push(b'}');
    text
}

pub(super) fn string_pair(key: &str, value: &[u8]) -> Vec<u8> {
    [b"\"", key.as_bytes(), b"\"\t\t\"", value, b"\""].concat()
}

pub(super) fn is(key: &[u8], name: &str) -> bool {
    key.eq_ignore_ascii_case(name.as_bytes())
}

pub(super) fn listed(list: &[&str], key: &[u8]) -> bool {
    list.iter().any(|known| is(key, known))
}

#[inline]
pub(crate) fn ends_with_ascii_ci(bytes: &[u8], suffix: &[u8]) -> bool {
    bytes.len() >= suffix.len() && bytes[bytes.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
}

fn indent_before(src: &[u8], at: usize) -> &[u8] {
    let line_start = src[..at].iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
    let indent = &src[line_start..at];
    if indent.iter().all(|&b| b == b' ' || b == b'\t') { indent } else { &[] }
}

pub(super) fn referenced_files(content: &[u8]) -> Vec<String> {
    let mut files = Vec::new();
    Block::document(content).for_each_string(&mut |_, value| {
        if FILE_ENDINGS.iter().any(|ending| ends_with_ascii_ci(value, ending.as_bytes()))
            && let Ok(path) = std::str::from_utf8(value)
        {
            files.push(path.to_string());
        }
    });
    files.sort();
    files.dedup();
    files
}

pub(crate) fn splice(src: &[u8], mut edits: Vec<(Range<usize>, Vec<u8>)>) -> Result<Vec<u8>> {
    edits.sort_by_key(|(range, _)| range.start);
    let mut out = Vec::with_capacity(src.len() + edits.iter().map(|(_, new)| new.len()).sum::<usize>());
    let mut at = 0;
    for (range, new) in &edits {
        if range.start < at || range.end > src.len() {
            return Err(Error::Refused("two picks would rewrite the same item".to_string()));
        }
        out.extend_from_slice(&src[at..range.start]);
        out.extend_from_slice(new);
        at = range.end;
    }
    out.extend_from_slice(&src[at..]);
    Ok(out)
}
