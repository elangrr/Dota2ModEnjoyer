use crate::error::{Error, Result};
use crate::kv3::{self, Value};
use crate::resource;

const WHAT: &str = "a compiled model's ASEQ block";

struct ActivityRule {
    activity: &'static str,
    front: &'static [&'static str],
}

struct ModelRule {
    model_path: &'static str,
    activities: &'static [ActivityRule],
}

const RULES: &[ModelRule] = &[
    ModelRule {
        model_path: "models/items/razor/razor_arcana/razor_arcana.vmdl",
        activities: &[
            ActivityRule {
                activity: "ACT_DOTA_ATTACK",
                front: &["razr_arc_attack_left_far", "razr_arc_static_link_attack_multi_far"],
            },
            ActivityRule {
                activity: "ACT_DOTA_RUN",
                front: &["razr_arc_sh_v2_run", "razr_arc_sh_v2_static_link_run_attack_multi"],
            },
            ActivityRule {
                activity: "ACT_DOTA_IDLE",
                front: &["razr_arc_sh_v2_idle", "razr_arc_sh_v2_static_link_idle_multi"],
            },
        ],
    },
    ModelRule {
        model_path: "models/heroes/dragon_knight_persona/dk_persona_base.vmdl",
        activities: &[ActivityRule {
            activity: "ACT_DOTA_ATTACK",
            front: &[
                "dk_persona_attack_chop",
                "dk_persona_attack_rightswipe_simple",
                "dk_persona_attack_leftswipe_simple",
            ],
        }],
    },
    ModelRule {
        model_path: "models/heroes/crystal_maiden/crystal_maiden_arcana.vmdl",
        activities: &[
            ActivityRule {
                activity: "ACT_DOTA_ATTACK",
                front: &["arcana_attack2_anim", "wardstaff_arcana_attack2_anim"],
            },
            ActivityRule {
                activity: "ACT_DOTA_ATTACK2",
                front: &["arcana_attack1_anim", "wardstaff_arcana_attack1_anim"],
            },
        ],
    },
    ModelRule {
        model_path: "models/heroes/phantom_assassin/pa_arcana.vmdl",
        activities: &[
            ActivityRule {
                activity: "ACT_DOTA_ATTACK",
                front: &["arcana_attack1", "arcana_attack2", "arcana_attack3", "arcana_attack4_anim"],
            },
            ActivityRule {
                activity: "ACT_DOTA_CAST_ABILITY_2",
                front: &["arcana_cast2_phantomstrike_anim"],
            },
        ],
    },
    ModelRule {
        model_path: "models/items/tidehunter/tidehunter_carnival/tidehunter_carnival_head.vmdl",
        activities: &[ActivityRule {
            activity: "ACT_DOTA_ATTACK",
            front: &[
                "tidehunter_carnival_attack_1",
                "tidehunter_carnival_attack_2",
                "tidehunter_carnival_attack_offhand",
            ],
        }],
    },
    ModelRule {
        model_path: "models/items/windrunner/windrunner_arcana/wr_arcana_base.vmdl",
        activities: &[ActivityRule {
            activity: "ACT_DOTA_ATTACK",
            front: &["wr_arc_attack", "focusfire_arc_attack_multi"],
        }],
    },
    ModelRule {
        model_path: "models/items/windrunner/windrunner_arcana/wr_arcana_zinogre_mail.vmdl",
        activities: &[ActivityRule {
            activity: "ACT_DOTA_ATTACK",
            front: &["wr_arc_attack", "focusfire_arc_attack_multi"],
        }],
    },
    ModelRule {
        model_path: "models/items/rubick/rubick_arcana/rubick_arcana_base.vmdl",
        activities: &[ActivityRule {
            activity: "ACT_DOTA_DIE",
            front: &["rbck_arc_die_front", "rbck_arc_die_overkill_back"],
        }],
    },
    ModelRule {
        model_path: "models/heroes/pudge_cute/pudge_cute.vmdl",
        activities: &[ActivityRule {
            activity: "ACT_DOTA_DIE",
            front: &["pudge_cute_die", "pudge_cute_overkilled", "pudge_cute_die_b"],
        }],
    },
    ModelRule {
        model_path: "models/heroes/zeus/zeus_arcana.vmdl",
        activities: &[
            ActivityRule {
                activity: "ACT_DOTA_RUN",
                front: &[
                    "zeus_run_arcana",
                    "zeus_run_haste_arcana",
                    "zeus_run_injured_arcana",
                    "zeus_run_arcana_versus",
                    "zeus_lightning_run_arcana",
                    "zeus_lightning_run_haste",
                    "zeus_lightning_run_injured_arcana",
                ],
            },
            ActivityRule {
                activity: "ACT_DOTA_IDLE",
                front: &[
                    "zeus_idle_alt_arcana",
                    "zeus_idle_injured_arcana",
                    "zeus_lightning_idle_arcana",
                    "zeus_lightning_idle_arcana_injured",
                ],
            },
        ],
    },
];

pub fn aligned_model_paths() -> Vec<&'static str> {
    RULES.iter().map(|r| r.model_path).collect()
}

fn rule_for_path(source_path: &str) -> Option<&'static ModelRule> {
    let norm = resource::normal_cow(source_path);
    let key = norm.strip_suffix("_c").unwrap_or(norm.as_ref());
    RULES.iter().find(|r| r.model_path == key)
}

fn s1_seq_descs_mut(root: &mut Value) -> Option<&mut Vec<Value>> {
    root.get_mut("m_localS1SeqDescArray")?.as_array_mut()
}

fn s1_seq_descs(root: &Value) -> Option<&[Value]> {
    root.get("m_localS1SeqDescArray")?.as_array()
}

fn seq_name(seq: &Value) -> Option<&str> {
    seq.get("m_sName").and_then(Value::as_str)
}

fn seq_has_activity(seq: &Value, activity: &str) -> bool {
    activities(seq).any(|name| name.eq_ignore_ascii_case(activity))
}

fn activities(seq: &Value) -> impl Iterator<Item = &str> {
    let entries = seq.get("m_activityArray").and_then(Value::as_array).unwrap_or_default();
    entries.iter().filter_map(|entry| entry.get("m_name").and_then(Value::as_str))
}

fn apply_activity_rule(seqs: &mut [Value], rule: &ActivityRule) -> bool {
    let is_loop = LOOPS.contains(&rule.activity);
    let is_first = |seq: &Value| activities(seq).next().is_some_and(|first| first.eq_ignore_ascii_case(rule.activity));
    let is_there_once = |wanted: &&str| {
        let mut named = seqs.iter().filter(|seq| seq_name(seq).is_some_and(|name| name.eq_ignore_ascii_case(wanted)));
        named.next().is_some_and(is_first) && named.next().is_none()
    };
    if is_loop && !rule.front.iter().all(is_there_once) {
        return false;
    }
    let act_slots: Vec<usize> = seqs
        .iter()
        .enumerate()
        .filter_map(|(idx, seq)| if is_loop { is_first(seq) } else { seq_has_activity(seq, rule.activity) }.then_some(idx))
        .collect();
    if act_slots.len() < 2 {
        return false;
    }

    let mut desired: Vec<usize> = Vec::with_capacity(act_slots.len());
    for wanted in rule.front {
        if let Some(&slot) = act_slots.iter().find(|&&slot| {
            !desired.contains(&slot)
                && seq_name(&seqs[slot]).is_some_and(|name| name.eq_ignore_ascii_case(wanted))
        }) {
            desired.push(slot);
        }
    }
    for &slot in &act_slots {
        if !desired.contains(&slot) {
            desired.push(slot);
        }
    }
    if desired == act_slots {
        return false;
    }

    let reordered: Vec<Value> = desired.iter().map(|&slot| seqs[slot].clone()).collect();
    for (&target_slot, value) in act_slots.iter().zip(reordered) {
        seqs[target_slot] = value;
    }
    true
}

pub fn align_model_for_online(source_path: &str, bytes: &[u8]) -> Result<Option<Vec<u8>>> {
    let Some(rule) = rule_for_path(source_path) else {
        return Ok(None);
    };
    let Some(aseq_bytes) = resource::block(bytes, b"ASEQ")? else {
        return Ok(None);
    };
    let mut block = kv3::decode_block(aseq_bytes)?;
    let Some(seqs) = s1_seq_descs_mut(&mut block.value) else {
        return Ok(None);
    };
    let mut changed = false;
    for act_rule in rule.activities {
        if apply_activity_rule(seqs, act_rule) {
            changed = true;
        }
    }
    if !changed {
        return Ok(None);
    }
    let new_aseq = block.encode_uncompressed()?;
    let patched = resource::replace_block(bytes, b"ASEQ", &new_aseq)?;
    Ok(Some(patched))
}

pub fn activity_variants(bytes: &[u8], activity: &str) -> Result<Vec<String>> {
    Ok(sequences(bytes)?
        .iter()
        .filter(|seq| seq_has_activity(seq, activity))
        .map(|seq| seq_name(seq).unwrap_or_default().to_string())
        .collect())
}

const LOOPS: [&str; 2] = ["ACT_DOTA_RUN", "ACT_DOTA_IDLE"];

#[derive(Clone, Debug, PartialEq)]
struct Loop {
    name: String,
    state: Vec<String>,
    weight: u64,
    looping: bool,
    blend: bool,
    slot: usize,
}

fn loops_of(seqs: &[Value], activity: &str) -> Option<Vec<Loop>> {
    let named = |entry: &Value| entry.get("m_name").and_then(Value::as_str).filter(|name| !name.trim().is_empty()).map(str::to_ascii_lowercase);
    let mut found = Vec::new();
    for (slot, seq) in seqs.iter().enumerate() {
        let entries = seq.get("m_activityArray")?.as_array()?;
        let Some(first) = entries.first() else { continue };
        if !named(first)?.eq_ignore_ascii_case(activity) {
            continue;
        }
        let mut state = entries[1..].iter().map(named).collect::<Option<Vec<String>>>()?;
        state.sort();
        let sides = seq.get("m_fetch")?.get("m_nGroupSize")?.as_array()?;
        found.push(Loop {
            name: seq_name(seq).filter(|name| !name.trim().is_empty())?.to_string(),
            state,
            weight: first.get("m_nWeight")?.as_u64()?,
            looping: match seq.get("m_flags")?.get("m_bLooping")? {
                Value::Bool(looping) => *looping,
                Value::Plain(kv3::kind::TRUE) => true,
                Value::Plain(kv3::kind::FALSE) => false,
                _ => return None,
            },
            blend: sides.is_empty() || sides.iter().any(|side| side.as_u64() != Some(1)),
            slot,
        });
    }
    Some(found)
}

fn sequences(bytes: &[u8]) -> Result<Vec<Value>> {
    let Some(aseq_bytes) = resource::block(bytes, b"ASEQ")? else {
        return Ok(Vec::new());
    };
    Ok(s1_seq_descs(&kv3::decode_block(aseq_bytes)?.value).unwrap_or_default().to_vec())
}

pub fn has_checked_loops(source_path: &str, at: &str) -> bool {
    CHECKED_LOOPS.contains(&(resource::normal_cow(source_path).as_ref(), resource::normal_cow(at).as_ref()))
}

pub const CHECKED_LOOPS: &[(&str, &str)] = &[
    ("models/heroes/antimage_female/antimage_female.vmdl", "models/heroes/antimage/antimage.vmdl"),
    ("models/items/antimage_female/mh_antimage_kirin/antimage_female_kirin.vmdl", "models/heroes/antimage/antimage.vmdl"),
    ("models/items/antimage_female/mh_antimage_kirin/antimage_female_kirin_rainbow.vmdl", "models/heroes/antimage/antimage.vmdl"),
    ("models/items/axe/axe_carnival/axe_carnival_base.vmdl", "models/heroes/axe/axe.vmdl"),
    ("models/heroes/crystal_maiden/crystal_maiden_arcana.vmdl", "models/heroes/crystal_maiden/crystal_maiden.vmdl"),
    ("models/heroes/dragon_knight_persona/dk_persona_base.vmdl", "models/heroes/dragon_knight/dragon_knight.vmdl"),
    ("models/items/drow/drow_arcana/drow_arcana.vmdl", "models/heroes/drow/drow_base.vmdl"),
    ("models/heroes/invoker_kid/invoker_kid.vmdl", "models/heroes/invoker/invoker.vmdl"),
    ("models/heroes/juggernaut/juggernaut_arcana.vmdl", "models/heroes/juggernaut/juggernaut.vmdl"),
    ("models/items/lifestealer/ls_carnival/ls_carnival_body.vmdl", "models/heroes/life_stealer/life_stealer.vmdl"),
    ("models/items/lifestealer/ls_carnival/ls_carnival_body_alt.vmdl", "models/heroes/life_stealer/life_stealer.vmdl"),
    ("models/items/lone_druid/true_form/wolf_hunter_true_form/wolf_hunter_true_form.vmdl", "models/heroes/lone_druid/true_form.vmdl"),
    ("models/items/ogre_magi/ogre_arcana/ogre_magi_arcana.vmdl", "models/heroes/ogre_magi/ogre_magi.vmdl"),
    ("models/items/oracle/oracle_carnival/oracle_carnival_base_body.vmdl", "models/heroes/oracle/oracle.vmdl"),
    ("models/items/pudge/arcana/pudge_arcana_base.vmdl", "models/heroes/pudge/pudge.vmdl"),
    ("models/items/queenofpain/queenofpain_arcana/queenofpain_arcana.vmdl", "models/heroes/queenofpain/queenofpain.vmdl"),
    ("models/items/rubick/rubick_arcana/rubick_arcana_base.vmdl", "models/heroes/rubick/rubick.vmdl"),
    ("models/items/skywrath_mage/skywrath_arcana/skywrath_arcana.vmdl", "models/heroes/skywrath_mage/skywrath_mage.vmdl"),
    ("models/items/spectre/spectre_arcana/spectre_arcana_base.vmdl", "models/heroes/spectre/spectre.vmdl"),
    ("models/items/terrorblade/dreadhunt_demon/dreadhunt_demon.vmdl", "models/heroes/terrorblade/demon.vmdl"),
    ("models/items/terrorblade/tb_samurai_samurai_demon/tb_samurai_samurai_demon.vmdl", "models/heroes/terrorblade/demon.vmdl"),
    ("models/items/terrorblade/terrorblade_ultimate_depravity_ability/terrorblade_ultimate_depravity_ability.vmdl", "models/heroes/terrorblade/demon.vmdl"),
    ("models/items/tidehunter/tidehunter_carnival/tidehunter_carnival_head.vmdl", "models/heroes/tidehunter/tidehunter.vmdl"),
];

fn loop_order(own: &[Loop], body: &[Loop]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..body.len()).collect();
    let places = if own.len() > body.len() { body.len().saturating_sub(1) } else { own.len() };
    let mut wrong: Vec<usize> = (0..places).filter(|&place| !body[place].blend && body[place].state != own[place].state).collect();
    loop {
        let mut free: Vec<bool> = (0..body.len()).map(|seq| !body[seq].blend && (seq >= own.len() || wrong.contains(&seq))).collect();
        let mut taken: Vec<(usize, usize)> = Vec::with_capacity(wrong.len());
        let left_out = wrong.iter().position(|&place| {
            let asked = &own[place];
            let best = (0..body.len())
                .filter(|&seq| free[seq] && body[seq].state == asked.state && (body[seq].looping || !asked.looping) && !asked.blend)
                .max_by_key(|&seq| (body[seq].name.eq_ignore_ascii_case(&asked.name), body[seq].weight, std::cmp::Reverse(seq)));
            if let Some(seq) = best {
                free[seq] = false;
                taken.push((place, seq));
            }
            best.is_none()
        });
        if let Some(index) = left_out {
            wrong.remove(index);
            continue;
        }
        for &(place, seq) in &taken {
            order[place] = seq;
        }
        let mut rest = (0..body.len()).filter(|&seq| free[seq]);
        for slot in (own.len()..body.len()).filter(|&slot| !body[slot].blend) {
            order[slot] = rest.next().unwrap_or(slot);
        }
        return order;
    }
}

pub fn align_loops(source_path: &str, at: &str, own: &[u8], body: &[u8]) -> Result<Option<Vec<u8>>> {
    if !has_checked_loops(source_path, at) {
        return Ok(None);
    }
    let Some(aseq_bytes) = resource::block(body, b"ASEQ")? else {
        return Ok(None);
    };
    let own = sequences(own)?;
    let mut block = kv3::decode_block(aseq_bytes)?;
    let Some(seqs) = s1_seq_descs_mut(&mut block.value) else {
        return Ok(None);
    };
    let mut changed = false;
    for activity in LOOPS {
        let (Some(asked), Some(listed)) = (loops_of(&own, activity), loops_of(seqs, activity)) else { continue };
        let order = loop_order(&asked, &listed);
        let moved: Vec<Value> = order.iter().map(|&from| seqs[listed[from].slot].clone()).collect();
        for ((to, seq), from) in listed.iter().zip(moved).zip(&order) {
            changed |= listed[*from].slot != to.slot;
            seqs[to.slot] = seq;
        }
    }
    if !changed {
        return Ok(None);
    }
    resource::replace_block(body, b"ASEQ", &block.encode_uncompressed()?).map(Some)
}

pub fn wrong_loops(own: &[u8], body: &[u8]) -> Result<Vec<String>> {
    let mut wrong = Vec::new();
    let (own, body) = (sequences(own)?, sequences(body)?);
    for activity in LOOPS {
        let whole = |seqs| loops_of(seqs, activity).ok_or_else(|| Error::format(WHAT, format!("its list of {activity} cannot be read whole")));
        let body = whole(&body)?;
        for (place, asked) in whole(&own)?.into_iter().enumerate() {
            let Some(plays) = body.get(place).or(body.last()) else { break };
            if plays.state != asked.state
                && let Some(right) = body.iter().find(|has| has.state == asked.state)
            {
                wrong.push(format!("{activity} {place}: the hero's own has {} {:?}, the body {} {:?}; {} has the same state", asked.name, asked.state, plays.name, plays.state, right.name));
            }
        }
    }
    Ok(wrong)
}

pub fn round_trip_aseq(bytes: &[u8]) -> Result<bool> {
    let Some(aseq_bytes) = resource::block(bytes, b"ASEQ")? else {
        return Ok(false);
    };
    if aseq_bytes.len() >= 4
        && (&aseq_bytes[..4] == b"VKV\x03" || (aseq_bytes[0] == 1 && &aseq_bytes[1..4] == b"3VK"))
    {
        return Ok(false);
    }
    let before = kv3::decode_block(aseq_bytes)?;
    let encoded = before.encode_uncompressed()?;
    let rebuilt = resource::replace_block(bytes, b"ASEQ", &encoded)?;
    let after_bytes = resource::block(&rebuilt, b"ASEQ")?
        .ok_or_else(|| Error::format(WHAT, "ASEQ block disappeared after replace_block"))?;
    let after = kv3::decode_block(after_bytes)?;
    if after.version() != before.version() || after.format_guid() != before.format_guid() {
        return Err(Error::format(WHAT, "ASEQ version or format GUID changed during round-trip"));
    }
    if after.value != before.value {
        return Err(Error::format(WHAT, "ASEQ decoded values differed after round-trip"));
    }
    if before.version() == 5 {
        let (orig_nums, orig_first, orig_second) = kv3::unpacked(aseq_bytes)?;
        let (new_nums, new_first, new_second) = kv3::unpacked(after_bytes)?;
        let strip_comp = |nums: &[u32; 25]| -> Vec<u32> {
            nums.iter()
                .enumerate()
                .filter(|(i, _)| ![0, 1, 8, 14, 16].contains(i))
                .map(|(_, &n)| n)
                .collect()
        };
        if strip_comp(&orig_nums) != strip_comp(&new_nums) || orig_first != new_first || orig_second != new_second {
            return Err(Error::format(WHAT, "KV3 v5 unpacked ASEQ header or streams differed after round-trip"));
        }
    } else {
        let (mut orig_hdr, orig_buf) = kv3::earlier::unpacked(aseq_bytes)?;
        let (mut new_hdr, new_buf) = kv3::earlier::unpacked(after_bytes)?;
        orig_hdr[20..28].fill(0);
        new_hdr[20..28].fill(0);
        if orig_hdr != new_hdr || orig_buf != new_buf {
            return Err(Error::format(WHAT, "KV3 v2-v4 unpacked ASEQ header or buffer differed after round-trip"));
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kv3::{earlier, tests::{object, text}};

    fn synthetic_vmdl(aseq_block: &[u8]) -> Vec<u8> {
        let anim = b"SYNTH_ANIM_BYTES";
        let rerl = [8u32.to_le_bytes(), 0u32.to_le_bytes()].concat();
        let data = kv3::encode_block_uncompressed([0x33; 16], &object(&[("m_name", text("hero"))])).unwrap();
        crate::resource::tests::build_multi_block_file(&[
            (b"ANIM", 16, anim),
            (b"ASEQ", 16, aseq_block),
            (b"RERL", 4, &rerl),
            (b"DATA", 16, &data),
        ])
    }

    fn make_seq(name: &str, acts: &[&str], fetch_refs: &[i64]) -> Value {
        let act_vals: Vec<Value> = acts
            .iter()
            .map(|a| object(&[("m_name", text(a)), ("m_nWeight", Value::Int(11, 1))]))
            .collect();
        let refs: Vec<Value> = fetch_refs.iter().map(|&r| Value::Int(11, r)).collect();
        object(&[
            ("m_sName", text(name)),
            ("m_flags", object(&[("m_bLooping", Value::Bool(true))])),
            ("m_fetch", object(&[("m_localReferenceArray", Value::Typed(25, 11, refs)), ("m_nGroupSize", Value::Typed(25, 11, vec![Value::Int(11, 1), Value::Int(11, 1)]))])),
            ("m_activityArray", Value::Typed(24, 9, act_vals)),
        ])
    }

    fn make_aseq_root(names: &[&str], seqs: Vec<Value>) -> Value {
        let name_vals: Vec<Value> = names.iter().map(|n| text(n)).collect();
        object(&[
            ("m_sName", text("test_group")),
            ("m_localSequenceNameArray", Value::Typed(24, 6, name_vals)),
            ("m_localS1SeqDescArray", Value::Typed(24, 9, seqs)),
        ])
    }

    #[test]
    fn razor_alignment_reorders_attack_variants_preserves_modifiers_and_name_table() {
        let seqs = vec![
            make_seq("bind_pose", &[], &[0]),
            make_seq("razr_arc_sh_v2_attack_left", &["ACT_DOTA_ATTACK", "arcana_melee"], &[1]),
            make_seq("razr_arc_sh_v2_attack_left_fast", &["ACT_DOTA_ATTACK", "fast", "arcana_melee"], &[2]),
            make_seq("razr_arc_idle", &["ACT_DOTA_IDLE"], &[3]),
            make_seq("razr_arc_attack_left_far", &["ACT_DOTA_ATTACK", "arcana_ranged"], &[4, 5]),
            make_seq("razr_arc_static_link_attack_multi_far", &["ACT_DOTA_ATTACK", "arcana_ranged", "static_link"], &[6, 7]),
        ];
        let local_names = ["bind_pose", "a", "b", "idle", "@far_short", "@far_long", "@sl_0", "@sl_1"];
        let root = make_aseq_root(&local_names, seqs);
        let aseq_block = kv3::encode_block_uncompressed([0xAB; 16], &root).unwrap();
        let vmdl = synthetic_vmdl(&aseq_block);

        assert!(round_trip_aseq(&vmdl).unwrap());
        assert_eq!(
            activity_variants(&vmdl, "ACT_DOTA_ATTACK").unwrap(),
            vec![
                "razr_arc_sh_v2_attack_left",
                "razr_arc_sh_v2_attack_left_fast",
                "razr_arc_attack_left_far",
                "razr_arc_static_link_attack_multi_far",
            ]
        );

        let patched = align_model_for_online(
            r"Models\Items\Razor\Razor_Arcana\Razor_Arcana.VMDL_C",
            &vmdl,
        )
        .unwrap()
        .expect("razor arcana must be aligned");

        assert_eq!(
            activity_variants(&patched, "ACT_DOTA_ATTACK").unwrap(),
            vec![
                "razr_arc_attack_left_far",
                "razr_arc_static_link_attack_multi_far",
                "razr_arc_sh_v2_attack_left",
                "razr_arc_sh_v2_attack_left_fast",
            ]
        );
        let decoded = kv3::decode_block(resource::block(&patched, b"ASEQ").unwrap().unwrap()).unwrap();
        assert_eq!(decoded.format_guid(), [0xAB; 16]);
        assert_eq!(decoded.value.get("m_localSequenceNameArray"), root.get("m_localSequenceNameArray"));
        let after_seqs = s1_seq_descs(&decoded.value).unwrap();
        assert_eq!(seq_name(&after_seqs[0]), Some("bind_pose"));
        assert_eq!(seq_name(&after_seqs[3]), Some("razr_arc_idle"));
        assert!(seq_has_activity(&after_seqs[1], "arcana_ranged"));
        assert!(seq_has_activity(&after_seqs[2], "arcana_ranged"));
        assert!(seq_has_activity(&after_seqs[2], "static_link"));
        assert!(seq_has_activity(&after_seqs[4], "arcana_melee"));

        assert_eq!(
            align_model_for_online("models/items/razor/razor_arcana/razor_arcana.vmdl", &patched).unwrap(),
            None
        );
        assert_eq!(align_model_for_online("models/heroes/axe/axe.vmdl", &vmdl).unwrap(), None);
        assert_eq!(resource::block(&patched, b"ANIM").unwrap(), resource::block(&vmdl, b"ANIM").unwrap());
        assert_eq!(resource::block(&patched, b"DATA").unwrap(), resource::block(&vmdl, b"DATA").unwrap());
    }

    fn model_of(seqs: &[(&str, &[&str])]) -> Vec<u8> {
        let names: Vec<&str> = seqs.iter().map(|(name, _)| *name).collect();
        let seqs = seqs.iter().enumerate().map(|(i, (name, acts))| make_seq(name, acts, &[i as i64])).collect();
        synthetic_vmdl(&kv3::encode_block_uncompressed([0xEF; 16], &make_aseq_root(&names, seqs)).unwrap())
    }

    #[test]
    fn razor_arcana_runs_forward_where_the_server_asks_for_his_plain_run() {
        let own = model_of(&[
            ("run_anim", &["ACT_DOTA_RUN"]),
            ("static_link_run_attack_multi", &["ACT_DOTA_RUN", "attacking_run"]),
            ("razor_idle_anim", &["ACT_DOTA_IDLE"]),
            ("static_link_idle_multi", &["ACT_DOTA_IDLE", "static_link"]),
        ]);
        let arcana = model_of(&[
            ("razr_arc_sh_v2_idle", &["ACT_DOTA_IDLE"]),
            ("razr_arc_sh_v2_idle_agg", &["ACT_DOTA_IDLE", "aggressive"]),
            ("razr_arc_sh_v2_static_link_run_attack_multi", &["ACT_DOTA_RUN", "attacking_run", "static_link"]),
            ("razr_arc_sh_v2_static_link_run_attack_multi_run_fast", &["ACT_DOTA_RUN", "attacking_run", "static_link", "run_fast"]),
            ("razr_arc_sh_v2_static_link_idle_multi", &["ACT_DOTA_IDLE", "static_link"]),
            ("razr_arc_sh_v2_run", &["ACT_DOTA_RUN"]),
            ("razr_arc_sh_v2_run_inj", &["ACT_DOTA_RUN", "injured"]),
        ]);
        let wrong = wrong_loops(&own, &arcana).unwrap();
        assert_eq!(wrong.len(), 2, "{wrong:?}");
        assert!(wrong[0].contains("the body razr_arc_sh_v2_static_link_run_attack_multi"), "{wrong:?}");

        let patched = align_model_for_online("models/items/razor/razor_arcana/razor_arcana.vmdl", &arcana).unwrap().expect("aligned");
        assert_eq!(wrong_loops(&own, &patched).unwrap(), Vec::<String>::new());
        assert_eq!(
            activity_variants(&patched, "ACT_DOTA_RUN").unwrap(),
            [
                "razr_arc_sh_v2_run",
                "razr_arc_sh_v2_static_link_run_attack_multi",
                "razr_arc_sh_v2_static_link_run_attack_multi_run_fast",
                "razr_arc_sh_v2_run_inj",
            ]
        );
        assert_eq!(
            activity_variants(&patched, "ACT_DOTA_IDLE").unwrap(),
            ["razr_arc_sh_v2_idle", "razr_arc_sh_v2_static_link_idle_multi", "razr_arc_sh_v2_idle_agg"]
        );
    }

    #[test]
    fn zeus_arcana_runs_in_the_state_the_server_asks_for() {
        let states: [&[&str]; 7] = [&[], &["haste"], &["injured"], &["loadout"], &["lightning"], &["lightning", "haste"], &["lightning", "injured"]];
        let with = |activity: &'static str, state: &[&'static str]| [&[activity], state].concat();
        let own_acts: Vec<Vec<&str>> = states.iter().map(|state| with("ACT_DOTA_RUN", state)).collect();
        let own: Vec<(&str, &[&str])> = own_acts.iter().map(|acts| ("own", acts.as_slice())).collect();
        let arcana = model_of(&[
            ("zeus_run_arcana", &["ACT_DOTA_RUN"]),
            ("zeus_run_haste_arcana", &["ACT_DOTA_RUN", "haste"]),
            ("zeus_lightning_run_arcana", &["ACT_DOTA_RUN", "lightning"]),
            ("zeus_lightning_run_haste", &["ACT_DOTA_RUN", "lightning", "haste"]),
            ("zeus_lightning_run_injured_arcana", &["ACT_DOTA_RUN", "lightning", "injured"]),
            ("zeus_run_injured_arcana", &["ACT_DOTA_RUN", "injured"]),
            ("zeus_run_arcana_versus", &["ACT_DOTA_RUN", "versus"]),
        ]);
        assert_eq!(wrong_loops(&model_of(&own), &arcana).unwrap().len(), 4);
        let patched = align_model_for_online("models/heroes/zeus/zeus_arcana.vmdl", &arcana).unwrap().expect("aligned");
        assert_eq!(wrong_loops(&model_of(&own), &patched).unwrap(), Vec::<String>::new());
        assert_eq!(activity_variants(&patched, "ACT_DOTA_RUN").unwrap()[3], "zeus_run_arcana_versus");
    }

    #[test]
    fn a_run_rule_changes_nothing_unless_every_sequence_it_names_is_there_once_with_the_run_first() {
        let path = "models/items/razor/razor_arcana/razor_arcana.vmdl";
        let link: (&str, &[&str]) = ("razr_arc_sh_v2_static_link_run_attack_multi", &["ACT_DOTA_RUN", "attacking_run", "static_link"]);
        let injured: (&str, &[&str]) = ("razr_arc_sh_v2_run_inj", &["ACT_DOTA_RUN", "injured"]);
        let plain: (&str, &[&str]) = ("razr_arc_sh_v2_run", &["ACT_DOTA_RUN"]);
        let renamed: (&str, &[&str]) = ("razr_arc_sh_v3_run", &["ACT_DOTA_RUN"]);
        let not_a_run_first: (&str, &[&str]) = ("razr_arc_sh_v2_run", &["ACT_DOTA_IDLE_RARE", "ACT_DOTA_RUN"]);
        for seqs in [
            vec![renamed, injured, link],
            vec![injured, link],
            vec![injured, link, plain, plain],
            vec![injured, link, not_a_run_first],
            vec![injured, link, plain, not_a_run_first],
        ] {
            assert_eq!(align_model_for_online(path, &model_of(&seqs)).unwrap(), None, "{seqs:?}");
        }
        let far: (&str, &[&str]) = ("razr_arc_attack_left_far", &["ACT_DOTA_ATTACK", "arcana_ranged"]);
        let close: (&str, &[&str]) = ("razr_arc_sh_v2_attack_left", &["ACT_DOTA_ATTACK", "arcana_melee"]);
        let patched = align_model_for_online(path, &model_of(&[close, renamed, injured, link, far])).unwrap().expect("attacks aligned");
        assert_eq!(activity_variants(&patched, "ACT_DOTA_ATTACK").unwrap(), [far.0, close.0]);
        assert_eq!(activity_variants(&patched, "ACT_DOTA_RUN").unwrap(), [renamed.0, injured.0, link.0]);
        let patched = align_model_for_online(path, &model_of(&[injured, link, plain])).unwrap().expect("runs aligned");
        assert_eq!(activity_variants(&patched, "ACT_DOTA_RUN").unwrap(), [plain.0, link.0, injured.0]);
        assert_eq!(align_model_for_online(path, &patched).unwrap(), None);
    }

    #[test]
    fn a_body_already_in_the_heros_order_and_one_without_the_state_are_not_called_wrong() {
        let own = model_of(&[("run", &["ACT_DOTA_RUN"]), ("run_injured", &["ACT_DOTA_RUN", "injured"])]);
        assert!(wrong_loops(&own, &own).unwrap().is_empty());
        let short = model_of(&[("run", &["ACT_DOTA_RUN"])]);
        assert!(wrong_loops(&own, &short).unwrap().is_empty());
        assert!(wrong_loops(&own, &model_of(&[("idle", &["ACT_DOTA_IDLE"])])).unwrap().is_empty());
        for path in ["models/heroes/razor/razor.vmdl", "models/heroes/zeus/zeus.vmdl", "models/heroes/juggernaut/juggernaut_arcana.vmdl"] {
            assert_eq!(align_model_for_online(path, &own).unwrap(), None, "{path}");
        }
    }

    fn a_loop(name: &str, weight: u64, state: &[&str]) -> Loop {
        let mut state: Vec<String> = state.iter().map(|s| s.to_string()).collect();
        state.sort();
        Loop { name: name.trim_start_matches('!').to_string(), state, weight, looping: !name.starts_with('!'), blend: false, slot: 0 }
    }

    fn played(own: &[Loop], body: &[Loop], order: &[usize]) -> Vec<String> {
        (0..own.len()).map(|place| body[order[place.min(order.len() - 1)]].name.clone()).collect()
    }

    #[test]
    fn loops_go_where_the_heros_own_have_the_same_state() {
        let own = [a_loop("run_haste", 1, &["haste"]), a_loop("run_injured_anim", 1, &["injured"]), a_loop("run_anim", 1, &[])];
        let body = [a_loop("run", 1, &[]), a_loop("run_haste", 1, &["haste"]), a_loop("run_injured", 1, &["injured"])];
        assert_eq!(loop_order(&own, &body), [1, 2, 0]);
        let own = [a_loop("run_anim", 1, &[]), a_loop("run_angry_anim", 1, &["haste"]), a_loop("run_injured", 1, &["injured"])];
        let body = [a_loop("run", 1, &[]), a_loop("haste_run", 1, &["haste"]), a_loop("chase_run", 1, &["chase"]), a_loop("injured_run", 1, &["injured"])];
        assert_eq!(loop_order(&own, &body), [0, 1, 3, 2]);
        let own = [a_loop("run", 1, &[]), a_loop("idle_hurt", 1, &["injured"])];
        let body = [a_loop("versus", 1, &["loadout"]), a_loop("chase", 1, &["chase"]), a_loop("rare", 1, &[]), a_loop("often", 5, &[]), a_loop("often_too", 5, &[]), a_loop("hurt", 9, &["injured"]), a_loop("idle_hurt", 1, &["injured"])];
        assert_eq!(played(&own, &body, &loop_order(&own, &body)), ["often", "idle_hurt"]);
    }

    #[test]
    fn a_place_without_its_own_state_keeps_what_it_plays() {
        let own = [a_loop("idle_anim", 8, &[]), a_loop("viridi_claw_idle", 1, &["viridi_set"]), a_loop("aeons_idle", 8, &["aeons"])];
        let body = [a_loop("aggressive", 1, &["aggressive"]), a_loop("idle", 1, &[]), a_loop("idle_alt", 1, &[]), a_loop("injured", 1, &["injured"])];
        assert_eq!(loop_order(&own, &body), [0, 1, 2, 3]);
        let own = [a_loop("run", 1, &[]), a_loop("hurt", 1, &["injured"]), a_loop("chase", 1, &["chase"]), a_loop("set_hurt", 1, &["injured", "set"])];
        let body = [a_loop("run", 1, &[]), a_loop("chase", 1, &["chase"]), a_loop("hurt", 1, &["injured"])];
        assert_eq!(loop_order(&own, &body), [0, 1, 2]);
        let own = [a_loop("run", 1, &[]), a_loop("hurt", 1, &["injured"])];
        let body = [a_loop("run", 1, &[]), a_loop("chase", 1, &["chase"]), a_loop("!hurt", 1, &["injured"])];
        assert_eq!(loop_order(&own, &body), [0, 1, 2]);
        let own = [a_loop("run", 1, &[]), a_loop("link", 1, &["static_link"])];
        let body = [a_loop("run", 1, &[]), a_loop("chase", 1, &["chase"]), Loop { blend: true, ..a_loop("link", 1, &["static_link"]) }];
        assert_eq!(loop_order(&own, &body), [0, 1, 2]);
        let own = [own[0].clone(), Loop { blend: true, ..own[1].clone() }];
        let body = [body[0].clone(), body[1].clone(), a_loop("link", 1, &["static_link"])];
        assert_eq!(loop_order(&own, &body), [0, 1, 2]);
        let own = [a_loop("run", 1, &[])];
        let body = [Loop { blend: true, ..a_loop("chase", 1, &["chase"]) }, a_loop("run", 1, &[])];
        assert_eq!(loop_order(&own, &body), [0, 1]);
        let body = [a_loop("chase", 1, &["chase"]), Loop { blend: true, ..a_loop("haste", 1, &["haste"]) }, a_loop("run", 1, &[])];
        assert_eq!(loop_order(&own, &body), [2, 1, 0]);
        let own = [a_loop("idle", 1, &[]), a_loop("!demon_idle_injured", 1, &["injured"])];
        let body = [a_loop("idle_injured", 1, &["injured"]), a_loop("idle", 1, &[])];
        assert_eq!(loop_order(&own, &body), [1, 0]);
        let own = [a_loop("a", 1, &["haste"]), a_loop("b", 1, &["haste"])];
        let body = [a_loop("x", 1, &[]), a_loop("y", 1, &["chase"]), a_loop("fast", 1, &["haste"])];
        assert_eq!(loop_order(&own, &body), [2, 1, 0]);
        for (own, body) in [(&own[..], &[][..]), (&[][..], &body[..]), (&[][..], &[][..])] {
            assert_eq!(loop_order(own, body), (0..body.len()).collect::<Vec<_>>());
        }
    }

    #[test]
    fn whatever_the_lists_every_place_gets_its_state_or_keeps_what_it_had() {
        let states: [&[&str]; 6] = [&[], &["haste"], &["injured"], &["chase"], &["haste", "injured"], &["set"]];
        let mut seed = 0x2545_F491u32;
        let mut pick = |below: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as usize % below
        };
        let (mut moved, mut blends) = (0, 0);
        for _ in 0..20_000 {
            let mut list = |of: &str| -> Vec<Loop> {
                (0..pick(8)).map(|i| Loop { blend: pick(8) == 0, ..a_loop(&format!("{}{of}{i}", if pick(6) == 0 { "!" } else { "" }), 1 + pick(3) as u64, states[pick(states.len())]) }).collect()
            };
            let (own, body) = (list("own"), list("body"));
            let order = loop_order(&own, &body);
            let mut all = order.clone();
            all.sort_unstable();
            assert_eq!(all, (0..body.len()).collect::<Vec<_>>(), "a sequence was lost");
            for index in (0..body.len()).filter(|&index| body[index].blend) {
                assert_eq!(order[index], index, "a blend moved: {own:?} {body:?} {order:?}");
                blends += 1;
            }
            for (place, asked) in own.iter().enumerate().take(if body.is_empty() { 0 } else { own.len() }) {
                let (was, is) = (place.min(body.len() - 1), order[place.min(body.len() - 1)]);
                assert!(was == is || (body[was].state != asked.state && body[is].state == asked.state && (body[is].looping || !asked.looping) && !body[is].blend && !asked.blend), "{own:?} {body:?} {order:?} at {place}");
            }
            let after: Vec<Loop> = order.iter().map(|&i| body[i].clone()).collect();
            assert_eq!(loop_order(&own, &after), (0..body.len()).collect::<Vec<_>>(), "not settled at once");
            moved += usize::from(order != (0..body.len()).collect::<Vec<_>>());
        }
        assert!(moved > 2_000 && blends > 2_000, "{moved} {blends}");
    }

    const ORACLE: (&str, &str) = ("models/items/oracle/oracle_carnival/oracle_carnival_base_body.vmdl", "models/heroes/oracle/oracle.vmdl");

    #[test]
    fn only_a_checked_body_in_the_place_it_was_checked_for_has_its_loops_ordered() {
        let own = model_of(&[("run_haste", &["ACT_DOTA_RUN", "haste"]), ("run_injured_anim", &["ACT_DOTA_RUN", "injured"]), ("run_anim", &["ACT_DOTA_RUN"]), ("idle", &["ACT_DOTA_IDLE"])]);
        let body = model_of(&[
            ("attack_fast", &["ACT_DOTA_ATTACK", "fast"]),
            ("run", &["ACT_DOTA_RUN"]),
            ("attack", &["ACT_DOTA_ATTACK"]),
            ("run_haste", &["ACT_DOTA_RUN", "haste"]),
            ("run_injured", &["ACT_DOTA_RUN", "injured"]),
            ("both", &["ACT_DOTA_FLAIL", "ACT_DOTA_RUN"]),
            ("idle", &["ACT_DOTA_IDLE"]),
        ]);
        let (path, at) = ORACLE;
        assert!(has_checked_loops(&path.to_uppercase().replace('/', "\\"), &at.to_uppercase()));
        assert_eq!(wrong_loops(&own, &body).unwrap().len(), 3);
        let patched = align_loops(path, at, &own, &body).unwrap().expect("ordered");
        assert_eq!(wrong_loops(&own, &patched).unwrap(), Vec::<String>::new());
        let root = kv3::decode_block(resource::block(&patched, b"ASEQ").unwrap().unwrap()).unwrap().value;
        let names: Vec<&str> = s1_seq_descs(&root).unwrap().iter().filter_map(seq_name).collect();
        assert_eq!(names, ["attack_fast", "run_haste", "attack", "run_injured", "run", "both", "idle"]);
        assert_eq!(align_loops(path, at, &own, &patched).unwrap(), None, "a second time changes nothing");

        for other in [at, "models/items/axe/ti9_jungle_axe/axe_bare.vmdl", "models/items/razor/razor_arcana/razor_arcana.vmdl", "models/heroes/zeus/zeus_arcana.vmdl"] {
            assert_eq!(align_loops(other, at, &own, &body).unwrap(), None, "{other}");
        }
        for elsewhere in ["models/heroes/oracle/oracle_new.vmdl", "models/heroes/axe/axe.vmdl", path, ""] {
            assert!(!has_checked_loops(path, elsewhere), "{elsewhere}");
            assert_eq!(align_loops(path, elsewhere, &own, &body).unwrap(), None, "{elsewhere}");
        }
        assert_eq!(align_loops(path, at, &body, &body).unwrap(), None);
        let data = kv3::encode_block_uncompressed([0; 16], &object(&[])).unwrap();
        let bare = resource::tests::compiled_file_with_data(&[], &data);
        assert_eq!(align_loops(path, at, &bare, &body).unwrap(), None);
        assert_eq!(align_loops(path, at, &own, &bare).unwrap(), None);
    }

    #[test]
    fn a_list_that_cannot_be_read_whole_is_left_as_it_is() {
        let (path, at) = ORACLE;
        let own: &[(&str, &[&str])] = &[("run_haste", &["ACT_DOTA_RUN", "haste"]), ("run_anim", &["ACT_DOTA_RUN"]), ("stun", &["ACT_DOTA_DISABLED", "ward"]), ("run_injured", &["ACT_DOTA_RUN", "injured"])];
        let body: &[(&str, &[&str])] = &[
            ("run", &["ACT_DOTA_RUN"]),
            ("run_haste", &["ACT_DOTA_RUN", "haste"]),
            ("stun", &["ACT_DOTA_DISABLED", "ward"]),
            ("run_chase", &["ACT_DOTA_RUN", "chase"]),
            ("run_injured", &["ACT_DOTA_RUN", "injured"]),
        ];
        let with = |seqs: &[(&str, &[&str])], at: usize, change: &dyn Fn(&mut Value)| {
            let mut root = kv3::decode_block(resource::block(&model_of(seqs), b"ASEQ").unwrap().unwrap()).unwrap().value;
            change(&mut s1_seq_descs_mut(&mut root).unwrap()[at]);
            synthetic_vmdl(&kv3::encode_block_uncompressed([0xEF; 16], &root).unwrap())
        };
        fn set(value: &mut Value, key: &str, to: Option<Value>) {
            let Value::Object(members) = value else { panic!("not an object") };
            members.retain(|(name, _)| name != key || to.is_some());
            if let Some(to) = to {
                members.iter_mut().find(|(name, _)| name == key).unwrap().1 = to;
            }
        }
        let entry = |seq: &mut Value, index: usize, to: Option<Value>| set(&mut seq.get_mut("m_activityArray").unwrap().as_array_mut().unwrap()[index], "m_name", to);
        assert!(align_loops(path, at, &model_of(own), &model_of(body)).unwrap().is_some());

        let nameless: [&dyn Fn(&mut Value); 7] = [
            &|seq| entry(seq, 1, Some(Value::String(None))),
            &|seq| entry(seq, 1, Some(text(" "))),
            &|seq| entry(seq, 1, None),
            &|seq| set(seq, "m_sName", Some(Value::String(None))),
            &|seq| set(seq, "m_flags", None),
            &|seq| set(seq.get_mut("m_fetch").unwrap(), "m_nGroupSize", None),
            &|seq| set(seq, "m_activityArray", None),
        ];
        for (index, change) in nameless.iter().enumerate() {
            assert_eq!(align_loops(path, at, &with(own, 0, change), &model_of(body)).unwrap(), None, "the hero's own, {index}");
            assert_eq!(align_loops(path, at, &model_of(own), &with(body, 1, change)).unwrap(), None, "the body, {index}");
        }
        assert!(wrong_loops(&with(own, 0, nameless[0]), &model_of(body)).is_err());
        let first = |seq: &mut Value| entry(seq, 0, Some(Value::String(None)));
        assert_eq!(align_loops(path, at, &with(own, 2, &first), &model_of(body)).unwrap(), None);
        assert_eq!(align_loops(path, at, &model_of(own), &with(body, 2, &first)).unwrap(), None);
        let state = |seq: &mut Value| entry(seq, 1, Some(Value::String(None)));
        assert!(align_loops(path, at, &with(own, 2, &state), &with(body, 2, &state)).unwrap().is_some());
    }

    #[test]
    #[ignore = "requires a local Dota 2 installation"]
    fn razor_and_zeus_arcanas_of_the_game_run_and_idle_as_their_heroes_do() {
        let dota = crate::dota::DotaInstall::find().expect("Dota 2 install found");
        let archive = crate::vpk::Archive::open(&dota.game_archive()).unwrap();
        for (own, body, was_wrong) in [
            ("models/heroes/razor/razor.vmdl", "models/items/razor/razor_arcana/razor_arcana.vmdl", 2),
            ("models/heroes/zeus/zeus.vmdl", "models/heroes/zeus/zeus_arcana.vmdl", 5),
        ] {
            let read = |path: &str| archive.read(&format!("{path}_c")).unwrap().unwrap();
            let (own, arcana) = (read(own), read(body));
            assert_eq!(wrong_loops(&own, &arcana).unwrap().len(), was_wrong, "{body} as the game has it");
            let patched = align_model_for_online(body, &arcana).unwrap().expect("aligned");
            assert_eq!(wrong_loops(&own, &patched).unwrap(), Vec::<String>::new(), "{body}");
            assert!(round_trip_aseq(&patched).unwrap());
            for tag in [b"ANIM", b"RERL", b"DATA"] {
                assert_eq!(resource::block(&patched, tag).unwrap(), resource::block(&arcana, tag).unwrap(), "{body}");
            }
        }
    }

    #[test]
    #[ignore = "requires a local Dota 2 installation"]
    fn every_checked_body_of_the_game_gets_its_loops_in_order_and_nothing_else_changes() {
        let dota = crate::dota::DotaInstall::find().expect("Dota 2 install found");
        let archive = crate::vpk::Archive::open(&dota.game_archive()).unwrap();
        let items = archive.read(crate::engine::ITEMS_GAME).unwrap().unwrap();
        let game = crate::items::ItemsGame::parse(&items).unwrap();
        let heroes = crate::heroes::HeroFiles::read(&archive);
        let hero_model = |hero: &str| heroes.model(hero).map(str::to_string);
        let exists = |model: &str| archive.contains(&format!("{}_c", resource::normal(model)));
        let mut bodies = std::collections::BTreeSet::new();
        for item in game.items().iter().filter(|item| !item.heroes.is_empty() && !item.is_default()) {
            for swap in crate::bodies::all_swaps(item) {
                bodies.extend(crate::bodies::placements(&[swap], &hero_model, &exists).0.into_iter().map(|placed| (resource::normal(&placed.model), resource::normal(&placed.at))));
            }
        }
        for (path, at) in CHECKED_LOOPS {
            let places: Vec<&String> = bodies.iter().filter(|(body, _)| body == path).map(|(_, at)| at).collect();
            assert_eq!(places, [at], "{path} stands for one model of a hero");
        }
        let read = |path: &str| archive.read(&format!("{path}_c")).unwrap().unwrap();
        let (mut blends, mut before_all, mut after_all) = (0, 0, 0);
        for (path, at) in &bodies {
            let (own, body) = (read(at), read(path));
            for activity in LOOPS {
                let of = |file: &[u8]| loops_of(&sequences(file).unwrap(), activity).unwrap();
                let listed = of(&body);
                let order = loop_order(&of(&own), &listed);
                for index in (0..listed.len()).filter(|&index| listed[index].blend) {
                    assert_eq!(order[index], index, "{path} {activity}: {} moved", listed[index].name);
                    blends += 1;
                }
            }
            let body = align_model_for_online(path, &body).unwrap().unwrap_or(body);
            let Some(patched) = align_loops(path, at, &own, &body).unwrap() else {
                assert!(!has_checked_loops(path, at), "nothing is wrong with {path} any more");
                continue;
            };
            assert!(has_checked_loops(path, at), "{path}");
            assert_eq!(align_loops(path, at, &own, &patched).unwrap(), None, "{path} a second time");
            assert!(round_trip_aseq(&patched).unwrap(), "{path}");
            let (was_wrong, still) = (wrong_loops(&own, &body).unwrap(), wrong_loops(&own, &patched).unwrap());
            assert!(still.len() < was_wrong.len() && still.iter().all(|line| was_wrong.contains(line)), "{path}: {still:?}");

            let root = |file: &[u8]| kv3::decode_block(resource::block(file, b"ASEQ").unwrap().unwrap()).unwrap().value;
            let (before, mut after) = (root(&body), root(&patched));
            let (old, new) = (s1_seq_descs(&before).unwrap().to_vec(), s1_seq_descs(&after).unwrap().to_vec());
            assert_eq!(old.len(), new.len(), "{path}");
            for (slot, (old_seq, new_seq)) in old.iter().zip(&new).enumerate() {
                let kind = |seq: &Value| activities(seq).next().map(str::to_ascii_uppercase);
                assert_eq!(kind(old_seq), kind(new_seq), "{path} at {slot}");
                assert!(old_seq == new_seq || kind(old_seq).is_some_and(|kind| LOOPS.contains(&kind.as_str())), "{path} at {slot}");
                assert_eq!(old.iter().filter(|seq| *seq == old_seq).count(), new.iter().filter(|seq| *seq == old_seq).count(), "{path} at {slot}");
            }
            *s1_seq_descs_mut(&mut after).unwrap() = old.clone();
            assert_eq!(before, after, "{path}: the rest of the list of sequences");
            for tag in [b"ANIM", b"AGRP", b"RERL", b"DATA", b"PHYS", b"CTRL", b"MDAT"] {
                assert_eq!(resource::block(&patched, tag).unwrap(), resource::block(&body, tag).unwrap(), "{path}");
            }
            for activity in LOOPS {
                let (own, old, new) = (loops_of(&sequences(&own).unwrap(), activity).unwrap(), loops_of(&old, activity).unwrap(), loops_of(&new, activity).unwrap());
                for (place, asked) in own.iter().enumerate() {
                    let (Some(old), Some(new)) = (old.get(place).or(old.last()), new.get(place).or(new.last())) else { continue };
                    let gets_its_state = old.state != asked.state && new.state == asked.state && (new.looping || !asked.looping) && !new.blend && !asked.blend;
                    assert!(old.name == new.name || gets_its_state, "{path} {activity} {place}: {old:?} to {new:?}");
                }
            }
            println!("{path}: {} places with another state, {} left", was_wrong.len(), still.len());
            before_all += was_wrong.len();
            after_all += still.len();
        }
        println!("{} bodies, {before_all} places with another state, {after_all} left, {blends} blends in place", CHECKED_LOOPS.len());
        assert!(blends > 0);
    }

    #[test]
    fn pa_arcana_kv3_v4_aligns_both_attack_and_cast2() {
        let seq = |name: &str, activity: &str| {
            object(&[("m_sName", text(name)), ("m_activityArray", Value::Typed(10, 9, vec![object(&[("m_name", text(activity))])]))])
        };
        let seqs = vec![
            seq("arcana_phantom_strike1_fast", "ACT_DOTA_ATTACK"),
            seq("arcana_phantom_strike1_faster", "ACT_DOTA_ATTACK"),
            seq("arcana_attack1", "ACT_DOTA_ATTACK"),
            seq("arcana_attack2", "ACT_DOTA_ATTACK"),
            seq("arcana_cast2_phantomstrike_injured", "ACT_DOTA_CAST_ABILITY_2"),
            seq("arcana_attack3", "ACT_DOTA_ATTACK"),
            seq("arcana_attack4_anim", "ACT_DOTA_ATTACK"),
            seq("arcana_cast2_phantomstrike_anim", "ACT_DOTA_CAST_ABILITY_2"),
        ];
        let root = object(&[("m_localS1SeqDescArray", Value::Typed(10, 9, seqs))]);
        let aseq_v4 = earlier::Document::made(4, 1, root).write().unwrap();
        let vmdl = synthetic_vmdl(&aseq_v4);

        assert!(round_trip_aseq(&vmdl).unwrap());
        let patched = align_model_for_online("models/heroes/phantom_assassin/pa_arcana.vmdl", &vmdl)
            .unwrap()
            .expect("PA Arcana v4 ASEQ must align");
        let after_aseq = resource::block(&patched, b"ASEQ").unwrap().unwrap();
        assert_eq!(after_aseq[0], 4, "must stay KV3 v4");
        assert_eq!(u32::from_le_bytes([after_aseq[20], after_aseq[21], after_aseq[22], after_aseq[23]]), 0, "must write comp=0");
        assert_eq!(
            activity_variants(&patched, "ACT_DOTA_ATTACK").unwrap(),
            vec![
                "arcana_attack1",
                "arcana_attack2",
                "arcana_attack3",
                "arcana_attack4_anim",
                "arcana_phantom_strike1_fast",
                "arcana_phantom_strike1_faster",
            ]
        );
        assert_eq!(
            activity_variants(&patched, "ACT_DOTA_CAST_ABILITY_2").unwrap(),
            vec!["arcana_cast2_phantomstrike_anim", "arcana_cast2_phantomstrike_injured"]
        );
        assert_eq!(align_model_for_online("models/heroes/phantom_assassin/pa_arcana.vmdl", &patched).unwrap(), None);
    }

    #[test]
    fn wr_arcana_zinogre_mail_aligns_attack_variants_like_base() {
        let seqs = vec![
            make_seq("wr_arc_attack_aggressive_fast", &["ACT_DOTA_ATTACK", "aggressive", "fast"], &[0]),
            make_seq("focusfire_arc_attack_multi", &["ACT_DOTA_ATTACK", "focusfire", "attacking_run"], &[1]),
            make_seq("wr_arc_attack_aggressive", &["ACT_DOTA_ATTACK", "aggressive"], &[2]),
            make_seq("wr_arc_attack", &["ACT_DOTA_ATTACK"], &[3]),
        ];
        let local_names = ["a", "b", "c", "d"];
        let root = make_aseq_root(&local_names, seqs);
        let aseq_block = kv3::encode_block_uncompressed([0xCD; 16], &root).unwrap();
        let vmdl = synthetic_vmdl(&aseq_block);

        for path in [
            "models/items/windrunner/windrunner_arcana/wr_arcana_base.vmdl",
            "models/items/windrunner/windrunner_arcana/wr_arcana_zinogre_mail.vmdl",
            r"Models\Items\Windrunner\Windrunner_Arcana\WR_Arcana_Zinogre_Mail.VMDL_C",
        ] {
            let patched = align_model_for_online(path, &vmdl)
                .unwrap()
                .unwrap_or_else(|| panic!("{path} must align"));
            assert_eq!(
                activity_variants(&patched, "ACT_DOTA_ATTACK").unwrap(),
                vec![
                    "wr_arc_attack",
                    "focusfire_arc_attack_multi",
                    "wr_arc_attack_aggressive_fast",
                    "wr_arc_attack_aggressive",
                ]
            );
            assert_eq!(align_model_for_online(path, &patched).unwrap(), None);
        }
        assert_eq!(aligned_model_paths().len(), 10);
    }

    #[test]
    fn round_trip_aseq_skips_missing_or_v1_blocks() {
        let data = kv3::encode_block_uncompressed([0; 16], &object(&[])).unwrap();
        let no_aseq = resource::tests::compiled_file_with_data(&[], &data);
        assert!(!round_trip_aseq(&no_aseq).unwrap());

        let vmdl_v1 = synthetic_vmdl(b"\x013VKlegacy_v1_payload");
        assert!(!round_trip_aseq(&vmdl_v1).unwrap());
    }
}
