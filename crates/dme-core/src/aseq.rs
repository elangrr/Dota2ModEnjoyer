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
        activities: &[ActivityRule {
            activity: "ACT_DOTA_ATTACK",
            front: &["razr_arc_attack_left_far", "razr_arc_static_link_attack_multi_far"],
        }],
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
    match root.get_mut("m_localS1SeqDescArray")? {
        Value::Array(items) | Value::Typed(_, _, items) => Some(items),
        _ => None,
    }
}

fn s1_seq_descs(root: &Value) -> Option<&[Value]> {
    match root.get("m_localS1SeqDescArray")? {
        Value::Array(items) | Value::Typed(_, _, items) => Some(items.as_slice()),
        _ => None,
    }
}

fn seq_name(seq: &Value) -> Option<&str> {
    seq.get("m_sName").and_then(Value::as_str)
}

fn seq_has_activity(seq: &Value, activity: &str) -> bool {
    let Some(entries) = seq.get("m_activityArray") else {
        return false;
    };
    let items = match entries {
        Value::Array(items) | Value::Typed(_, _, items) => items.as_slice(),
        _ => return false,
    };
    items.iter().any(|entry| {
        entry
            .get("m_name")
            .and_then(Value::as_str)
            .is_some_and(|name| name.eq_ignore_ascii_case(activity))
    })
}

fn apply_activity_rule(seqs: &mut [Value], rule: &ActivityRule) -> bool {
    let act_slots: Vec<usize> = seqs
        .iter()
        .enumerate()
        .filter_map(|(idx, seq)| seq_has_activity(seq, rule.activity).then_some(idx))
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
    let Some(aseq_bytes) = resource::block(bytes, b"ASEQ")? else {
        return Ok(Vec::new());
    };
    let block = kv3::decode_block(aseq_bytes)?;
    let Some(seqs) = s1_seq_descs(&block.value) else {
        return Ok(Vec::new());
    };
    Ok(seqs
        .iter()
        .filter(|seq| seq_has_activity(seq, activity))
        .map(|seq| seq_name(seq).unwrap_or_default().to_string())
        .collect())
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
        let specs: &[(&[u8; 4], usize, &[u8])] = &[
            (b"ANIM", 16, anim),
            (b"ASEQ", 16, aseq_block),
            (b"RERL", 4, &rerl),
            (b"DATA", 16, &data),
        ];
        let table_end = 16 + 12 * specs.len();
        let mut out = vec![0u8; table_end];
        out[4..6].copy_from_slice(&12u16.to_le_bytes());
        out[6..8].copy_from_slice(&1u16.to_le_bytes());
        out[8..12].copy_from_slice(&8u32.to_le_bytes());
        out[12..16].copy_from_slice(&(specs.len() as u32).to_le_bytes());
        for (i, (tag, align_to, payload)) in specs.iter().enumerate() {
            let entry = 16 + 12 * i;
            let padded = out.len().div_ceil(*align_to) * *align_to;
            out.resize(padded, 0);
            let start = out.len();
            out.extend_from_slice(payload);
            out[entry..entry + 4].copy_from_slice(*tag);
            out[entry + 4..entry + 8].copy_from_slice(&((start - (entry + 4)) as u32).to_le_bytes());
            out[entry + 8..entry + 12].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        }
        let total = out.len() as u32;
        out[0..4].copy_from_slice(&total.to_le_bytes());
        out
    }

    fn make_seq(name: &str, acts: &[&str], fetch_refs: &[i64]) -> Value {
        let act_vals: Vec<Value> = acts
            .iter()
            .map(|a| object(&[("m_name", text(a)), ("m_nWeight", Value::Int(11, 1))]))
            .collect();
        let refs: Vec<Value> = fetch_refs.iter().map(|&r| Value::Int(11, r)).collect();
        object(&[
            ("m_sName", text(name)),
            ("m_fetch", object(&[("m_localReferenceArray", Value::Typed(25, 11, refs))])),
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

    #[test]
    fn pa_arcana_kv3_v4_aligns_both_attack_and_cast2() {
        let seqs = vec![
            object(&[
                ("m_sName", text("arcana_phantom_strike1_fast")),
                ("m_activityArray", Value::Typed(10, 9, vec![object(&[("m_name", text("ACT_DOTA_ATTACK"))])])),
            ]),
            object(&[
                ("m_sName", text("arcana_phantom_strike1_faster")),
                ("m_activityArray", Value::Typed(10, 9, vec![object(&[("m_name", text("ACT_DOTA_ATTACK"))])])),
            ]),
            object(&[
                ("m_sName", text("arcana_attack1")),
                ("m_activityArray", Value::Typed(10, 9, vec![object(&[("m_name", text("ACT_DOTA_ATTACK"))])])),
            ]),
            object(&[
                ("m_sName", text("arcana_attack2")),
                ("m_activityArray", Value::Typed(10, 9, vec![object(&[("m_name", text("ACT_DOTA_ATTACK"))])])),
            ]),
            object(&[
                ("m_sName", text("arcana_cast2_phantomstrike_injured")),
                ("m_activityArray", Value::Typed(10, 9, vec![object(&[("m_name", text("ACT_DOTA_CAST_ABILITY_2"))])])),
            ]),
            object(&[
                ("m_sName", text("arcana_attack3")),
                ("m_activityArray", Value::Typed(10, 9, vec![object(&[("m_name", text("ACT_DOTA_ATTACK"))])])),
            ]),
            object(&[
                ("m_sName", text("arcana_attack4_anim")),
                ("m_activityArray", Value::Typed(10, 9, vec![object(&[("m_name", text("ACT_DOTA_ATTACK"))])])),
            ]),
            object(&[
                ("m_sName", text("arcana_cast2_phantomstrike_anim")),
                ("m_activityArray", Value::Typed(10, 9, vec![object(&[("m_name", text("ACT_DOTA_CAST_ABILITY_2"))])])),
            ]),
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
        assert_eq!(aligned_model_paths().len(), 9);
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
