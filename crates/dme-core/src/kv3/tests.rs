use super::*;

fn like() -> Vec<u8> {
    let mut block = MAGIC.to_vec();
    block.extend_from_slice(&[7; 16]);
    block.extend_from_slice(&LZ4.to_le_bytes());
    block.extend_from_slice(&0x4000_0000u32.to_le_bytes());
    block.resize(HEADER, 0);
    block
}

pub(crate) fn text(value: &str) -> Value {
    Value::String(Some(value.to_string()))
}

pub(crate) fn object(members: &[(&str, Value)]) -> Value {
    Value::Object(members.iter().map(|(name, value)| (name.to_string(), value.clone())).collect())
}

fn events() -> Value {
    object(&[
        (
            "Hero_Axe.Attack",
            object(&[
                ("type", text("dota_src1_3d")),
                ("volume", Value::Double(0.6)),
                ("pitch", Value::Plain(kind::DOUBLE_ONE)),
                ("delay", Value::Plain(kind::DOUBLE_ZERO)),
                ("soundevent_layer2", text("Hero_Axe.Attack.Impact")),
                ("vsnd_files", Value::Typed(kind::SHORT_ARRAY, kind::STRING, vec![text("sounds/a.vsnd"), text("sounds/b.vsnd")])),
                ("position", Value::Typed(kind::SIDE_ARRAY, kind::DOUBLE, vec![Value::Double(1.5), Value::Double(-2.0), Value::Double(3.0)])),
            ]),
        ),
        (
            "Hero_Axe.Attack.Impact",
            object(&[
                ("type", text("dota_update_default")),
                ("on", Value::Plain(kind::TRUE)),
                ("off", Value::Plain(kind::FALSE)),
                ("count", Value::Int(kind::INT32, -3)),
                ("big", Value::Int(kind::INT64, 1 << 40)),
                ("none", Value::String(None)),
                ("list", Value::Array(vec![Value::Plain(kind::INT_ONE), text("sounds/a.vsnd"), Value::Plain(kind::NULL)])),
                ("nested", Value::Typed(kind::SHORT_ARRAY, kind::SHORT_ARRAY, vec![Value::Typed(kind::SHORT_ARRAY, kind::DOUBLE, vec![Value::Double(0.25)])])),
            ]),
        ),
    ])
}

#[test]
fn values_written_and_read_again_are_the_same() {
    let block = write(&events(), &like()).unwrap();
    assert_eq!(read(&block).unwrap(), events());
}

#[test]
fn values_written_twice_are_the_same_bytes() {
    let block = write(&events(), &like()).unwrap();
    assert_eq!(write(&read(&block).unwrap(), &block).unwrap(), block);
}

#[test]
fn the_header_says_how_much_of_each_there_is() {
    let block = write(&events(), &like()).unwrap();
    let number = |field: usize| u32_at(&block, 20 + 4 * field).unwrap();
    assert_eq!(&block[..20], &like()[..20], "the magic and the format's id are kept");
    assert_eq!(number(Header::COMPRESSION), UNPACKED);
    assert_eq!(number(1), 0);
    assert_eq!(number(Header::FIRST_INTS), 1);
    assert_eq!(number(Header::FIRST_EIGHTS), 3, "the position's numbers");
    assert_eq!(number(Header::OBJECTS), 3);
    assert_eq!(number(Header::ROOM), 3 | 5 << 16, "three objects and all five arrays (k8 + k24 + k25)");
    assert_eq!(number(Header::BYTES), 4);
    assert_eq!(number(Header::SHORT_ARRAYS), 4, "all non-side arrays: vsnd_files, list (k8), nested, nested[0]");
    assert_eq!(number(Header::SHORT_ARRAY_ITEMS), 2 + 3 + 1 + 1);
    assert_eq!(number(Header::KINDS) - number(Header::VALUES), 4, "one kind for the items of each typed array");
    assert_eq!(number(Header::TOTAL), number(Header::FIRST_SIZE) + number(Header::SECOND_SIZE));
    assert_eq!(number(Header::TOTAL_PACKED), number(Header::TOTAL));
    assert_eq!(number(Header::FIRST_PACKED), 0);
    assert_eq!(number(Header::SECOND_PACKED), 0);
    assert_eq!(block.len(), HEADER + number(Header::TOTAL) as usize);
}

#[test]
fn an_lz4_compressed_block_is_read_and_written_back_uncompressed() {
    let plain = write(&events(), &like()).unwrap();
    let (mut numbers, first, second) = unpacked(&plain).unwrap();
    let (first_packed, second_packed) = (lz4::pack(&first), lz4::pack(&second));
    numbers[Header::COMPRESSION] = LZ4;
    numbers[1] = 0x4000_0000;
    numbers[Header::FIRST_PACKED] = first_packed.len() as u32;
    numbers[Header::SECOND_PACKED] = second_packed.len() as u32;
    numbers[Header::TOTAL_PACKED] = (first_packed.len() + second_packed.len()) as u32;
    let mut packed = plain[..20].to_vec();
    for number in numbers {
        packed.extend_from_slice(&number.to_le_bytes());
    }
    packed.extend_from_slice(&first_packed);
    packed.extend_from_slice(&second_packed);

    assert_eq!(read(&packed).unwrap(), events());
    assert_eq!(write(&read(&packed).unwrap(), &packed).unwrap(), plain);
}

#[test]
fn a_string_is_listed_once_where_it_is_first_used() {
    let block = write(&events(), &like()).unwrap();
    let first = &block[HEADER..HEADER + u32_at(&block, 20 + 4 * Header::FIRST_SIZE).unwrap() as usize];
    let strings = &first[..u32_at(&block, 20 + 4 * Header::STRING_BYTES).unwrap() as usize];
    let listed: Vec<&[u8]> = strings.split(|&byte| byte == 0).filter(|text| !text.is_empty()).collect();
    assert_eq!(&listed[..4], &[b"Hero_Axe.Attack".as_slice(), b"type", b"dota_src1_3d", b"volume"]);
    assert_eq!(listed.iter().filter(|text| **text == b"sounds/a.vsnd").count(), 1);
    assert_eq!(listed.iter().filter(|text| **text == b"Hero_Axe.Attack.Impact").count(), 1, "a key and a string share their entry");
}

#[test]
fn values_of_another_version_or_compression_are_refused() {
    let mut block = write(&events(), &like()).unwrap();
    block[0] = 4;
    assert!(read(&block).is_err());
    let mut other = like();
    other[20] = 2;
    assert!(write(&events(), &other).is_err());
}

#[test]
fn values_cut_short_are_refused() {
    let block = write(&events(), &like()).unwrap();
    assert!(read(&block[..block.len() - 1]).is_err());
}

#[test]
fn lz4_with_a_match_unpacks() {
    let packed = [0x35, b'a', b'b', b'c', 3, 0, 0x50, b'x', b'y', b'z', b'z', b'y'];
    assert_eq!(lz4::unpack(&packed, 17).unwrap(), b"abcabcabcabcxyzzy");
    assert!(lz4::unpack(&packed, 18).is_err(), "not the size it says");
    assert!(lz4::unpack(&[0x35, b'a', b'b', b'c', 9, 0, 0x00], 12).is_err(), "a match before the start");
}

#[test]
fn bytes_packed_as_lz4_unpack_to_themselves() {
    for len in [0, 1, 14, 15, 16, 269, 270, 271, 600] {
        let bytes: Vec<u8> = (0..len).map(|n| (n * 7) as u8).collect();
        assert_eq!(lz4::unpack(&lz4::pack(&bytes), len).unwrap(), bytes, "{len} bytes");
    }
}

fn compiled_in(values: &Value, data_last: bool) -> Vec<u8> {
    file_with(&write(values, &like()).unwrap(), data_last)
}

pub(crate) fn file_with(data: &[u8], data_last: bool) -> Vec<u8> {
    let other = b"RED2 editing info".to_vec();
    let data = data.to_vec();
    let mut blocks = vec![(b"RED2", &other), (b"DATA", &data)];
    if !data_last {
        blocks.reverse();
    }
    let mut file = vec![0; 16 + 24];
    file[4..6].copy_from_slice(&12u16.to_le_bytes());
    file[6..8].copy_from_slice(&1u16.to_le_bytes());
    file[8..12].copy_from_slice(&8u32.to_le_bytes());
    file[12..16].copy_from_slice(&2u32.to_le_bytes());
    let mut at = 48;
    for (index, (name, block)) in blocks.into_iter().enumerate() {
        let entry = 16 + 12 * index;
        file[entry..entry + 4].copy_from_slice(name);
        file[entry + 4..entry + 8].copy_from_slice(&((at - entry - 4) as u32).to_le_bytes());
        file[entry + 8..entry + 12].copy_from_slice(&(block.len() as u32).to_le_bytes());
        file.resize(at, 0);
        file.extend_from_slice(block);
        at = file.len().div_ceil(16) * 16;
    }
    let len = file.len() as u32;
    file[0..4].copy_from_slice(&len.to_le_bytes());
    file
}

pub(crate) fn compiled(values: &Value) -> Vec<u8> {
    compiled_in(values, true)
}

#[test]
fn a_compiled_file_gets_other_values_and_keeps_the_rest() {
    let file = compiled(&events());
    let parsed = Compiled::parse(&file).unwrap();
    assert_eq!(parsed.values().unwrap(), events());
    let other = object(&[("Hero_Axe.Attack", object(&[("volume", Value::Double(1.0))]))]);
    let changed = parsed.with_values(&other).unwrap();
    assert_eq!(Compiled::parse(&changed).unwrap().values().unwrap(), other);
    assert_eq!(&changed[..parsed.data.start], &{
        let mut start = file[..parsed.data.start].to_vec();
        start[0..4].copy_from_slice(&(changed.len() as u32).to_le_bytes());
        let entry = parsed.entry;
        start[entry + 8..entry + 12].copy_from_slice(&((changed.len() - parsed.data.start) as u32).to_le_bytes());
        start
    }[..]);
    assert_eq!(u32_at(&changed, 0).unwrap() as usize, changed.len());
}

#[test]
fn a_compiled_file_whose_values_are_not_last_is_refused() {
    let file = compiled_in(&events(), false);
    assert!(Compiled::parse(&file).is_err());
}

#[test]
fn malformed_huge_array_length_and_deep_nesting_are_refused() {
    let mut block = write(&Value::Array(vec![Value::Plain(kind::INT_ZERO)]), &like()).unwrap();
    let first_size = u32_at(&block, 20 + 4 * Header::FIRST_SIZE).unwrap() as usize;
    let second_start = HEADER + first_size;
    block[second_start..second_start + 4].copy_from_slice(&i32::MAX.to_le_bytes());
    assert!(read(&block).is_err(), "huge ARRAY length must error without OOM");

    let mut deep = Value::Plain(kind::INT_ZERO);
    for _ in 0..=MAX_DEPTH {
        deep = Value::Array(vec![deep]);
    }
    let deep_block = write(&deep, &like()).unwrap();
    assert!(read(&deep_block).is_err(), "nesting past MAX_DEPTH must error");
}

#[test]
fn compiled_rejects_data_block_overlapping_the_block_table() {
    let mut file = compiled(&events());
    let entry = 28usize;
    let fake_len = (file.len() - (entry + 4)) as u32;
    file[entry + 4..entry + 8].copy_from_slice(&0u32.to_le_bytes());
    file[entry + 8..entry + 12].copy_from_slice(&fake_len.to_le_bytes());
    assert!(Compiled::parse(&file).is_err(), "DATA overlapping block table must be rejected");
}

#[test]
fn lz4_unpack_handles_non_overlapping_matches_and_rejects_huge_sizes() {
    let packed = [0x40, b'a', b'b', b'c', b'd', 4, 0];
    assert_eq!(lz4::unpack(&packed, 8).unwrap(), b"abcdabcd");
    assert!(lz4::unpack(&[0], 256 * 1024 * 1024 + 1).is_err(), "unpacked size > 256 MB must fail upfront");
}

#[test]
fn replace_strings_rejects_compressed_trailing_blocks_and_v1_blocks() {
    let mut map = std::collections::HashMap::new();
    map.insert("sounds/a.vsnd".to_string(), "sounds/z.vsnd".to_string());

    assert!(replace_strings_same_len(b"\x013VKrest", &map).is_err());
    assert!(replace_strings_same_len(b"VKV\x03rest", &map).is_err());

    let plain = write(&events(), &like()).unwrap();
    let (mut numbers, first, second) = unpacked(&plain).unwrap();
    let (first_packed, second_packed) = (lz4::pack(&first), lz4::pack(&second));
    numbers[Header::COMPRESSION] = LZ4;
    numbers[1] = 0x4000_0000;
    numbers[Header::FIRST_PACKED] = first_packed.len() as u32;
    numbers[Header::SECOND_PACKED] = second_packed.len() as u32;
    numbers[Header::TOTAL_PACKED] = (first_packed.len() + second_packed.len()) as u32;

    let build_v5 = |nums: &[u32; 25], tail: &[u8]| {
        let mut out = plain[..20].to_vec();
        for n in nums {
            out.extend_from_slice(&n.to_le_bytes());
        }
        out.extend_from_slice(&first_packed);
        out.extend_from_slice(&second_packed);
        out.extend_from_slice(tail);
        out
    };
    let mut with_blocks = numbers;
    with_blocks[Header::BLOCKS] = 1;
    assert!(replace_strings_same_len(&build_v5(&with_blocks, &[]), &map).is_err());
    assert!(replace_strings_same_len(&build_v5(&numbers, &[1, 2, 3, 4]), &map).is_err());

    let earlier_doc = earlier::Document::made(2, LZ4, object(&[("ref", text("sounds/a.vsnd"))])).write().unwrap();
    let mut earlier_blocks = earlier_doc.clone();
    earlier_blocks[56..60].copy_from_slice(&1u32.to_le_bytes());
    assert!(replace_strings_same_len(&earlier_blocks, &map).is_err());
    let mut earlier_tail = earlier_doc;
    earlier_tail.extend_from_slice(&[9, 9, 9, 9]);
    assert!(replace_strings_same_len(&earlier_tail, &map).is_err());
}

#[test]
fn v5_aseq_features_side_ints_long_array_u64_plains_marks_and_pool_threshold() {
    let guid = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF, 0x01];
    let side_31: Vec<Value> = (0..31).map(|i| Value::Int(kind::INT32, i)).collect();
    let side_32: Vec<Value> = (0..32).map(|i| Value::Int(kind::INT32, i)).collect();
    let value = object(&[
        ("u64_zero", Value::Plain(kind::UINT64_ZERO)),
        ("u64_one", Value::Plain(kind::UINT64_ONE)),
        ("", text("empty_key_like_undying")),
        ("marked_ref", Value::Marked(1, Box::new(text("models/hero.vmdl")))),
        ("empty_array", Value::Array(vec![])),
        ("long_ints", Value::Typed(kind::LONG_ARRAY, kind::INT32, vec![Value::Int(kind::INT32, -1), Value::Int(kind::INT32, 42)])),
        ("long_empty", Value::Typed(kind::LONG_ARRAY, kind::OBJECT, vec![])),
        ("side_i32", Value::Typed(kind::SIDE_ARRAY, kind::INT32, vec![Value::Int(kind::INT32, 12), Value::Int(kind::INT32, 13)])),
        ("side_u32", Value::Typed(kind::SIDE_ARRAY, kind::UINT32, vec![Value::Int(kind::UINT32, 0xFFFF_FFFE)])),
        ("side_str", Value::Typed(kind::SIDE_ARRAY, kind::STRING, vec![text("a"), Value::String(None), text("b")])),
        ("side_f64", Value::Typed(kind::SIDE_ARRAY, kind::DOUBLE, vec![Value::Double(0.0), Value::Double(1.0)])),
        ("side_31", Value::Typed(kind::SIDE_ARRAY, kind::INT32, side_31)),
        ("side_32", Value::Typed(kind::SIDE_ARRAY, kind::INT32, side_32)),
    ]);

    let encoded = encode_block_uncompressed(guid, &value).unwrap();
    let decoded = decode_block(&encoded).unwrap();
    assert_eq!(decoded.version(), 5);
    assert_eq!(decoded.format_guid(), guid);
    assert_eq!(decoded.value, value);
    assert_eq!(decoded.encode_uncompressed().unwrap(), encoded);

    let number = |field: usize| u32_at(&encoded, 20 + 4 * field).unwrap();
    assert_eq!(number(Header::FIRST_INTS), 70);
    assert_eq!(number(Header::FIRST_EIGHTS), 2);
    assert_eq!(number(Header::ROOM), 1 | 9 << 16);
    assert_eq!(number(Header::SHORT_ARRAYS), 4);
    assert_eq!(number(Header::SHORT_ARRAY_ITEMS), 1 + 2 + 1 + 32);
    assert_eq!(number(Header::KINDS) - number(Header::VALUES), 9);
}

#[test]
fn v5_zero_eights_skips_eight_byte_padding_before_kinds() {
    let guid = [0x42; 16];
    let value = object(&[("only_int", Value::Int(kind::INT32, 7))]);
    let encoded = encode_block_uncompressed(guid, &value).unwrap();
    let number = |field: usize| u32_at(&encoded, 20 + 4 * field).unwrap() as usize;
    assert_eq!(number(Header::EIGHTS), 0);
    assert_eq!(number(Header::SECOND_SIZE), 18);
    assert_eq!(decode_block(&encoded).unwrap().value, value);
}

#[test]
fn decode_block_dispatches_v2_to_v5_and_reencodes_uncompressed() {
    let val = object(&[
        ("m_sName", text("seq_root")),
        ("m_items", Value::Typed(kind::LONG_ARRAY, kind::OBJECT, vec![object(&[("m_name", text("ACT_DOTA_ATTACK"))])])),
    ]);
    for version in [2u8, 3, 4] {
        let compressed = earlier::Document::made(version, LZ4, val.clone()).write().unwrap();
        let decoded = decode_block(&compressed).unwrap();
        assert_eq!(decoded.version(), version);
        assert_eq!(decoded.format_guid(), [7; 16]);
        assert_eq!(decoded.value, val);
        let plain = decoded.encode_uncompressed().unwrap();
        assert_eq!(u32_at(&plain, 20).unwrap(), UNPACKED, "v{version} must write comp=0");
        assert_eq!(decode_block(&plain).unwrap().value, val);
    }
    let mut v1 = earlier::Document::made(2, UNPACKED, val).write().unwrap();
    v1[0] = 1;
    assert!(decode_block(&v1).is_err());
}

#[test]
fn v5_rejects_huge_long_array_of_plain_values_and_subtype_flag() {
    let mut block = encode_block_uncompressed([0; 16], &Value::Typed(kind::LONG_ARRAY, kind::INT_ZERO, vec![Value::Plain(kind::INT_ZERO)])).unwrap();
    let first_size = u32_at(&block, 20 + 4 * Header::FIRST_SIZE).unwrap() as usize;
    let second_start = HEADER + first_size;
    block[second_start..second_start + 4].copy_from_slice(&i32::MAX.to_le_bytes());
    assert!(read(&block).is_err());

    let mut flagged = encode_block_uncompressed([0; 16], &Value::Plain(kind::INT_ZERO)).unwrap();
    let first_size = u32_at(&flagged, 20 + 4 * Header::FIRST_SIZE).unwrap() as usize;
    let kind_pos = HEADER + first_size;
    flagged[kind_pos] |= SUBTYPE;
    assert!(read(&flagged).is_err());
}

#[test]
fn typed_marked_arrays_round_trip_across_v2_to_v5_and_preserve_header_counts() {
    let guid = [0x7C, 0x16, 0x12, 0x74, 0xE9, 0x06, 0x98, 0x46, 0xAF, 0xF2, 0xE6, 0x3E, 0xB5, 0x90, 0x37, 0xE7];
    let v5_val = object(&[
        (
            "m_materialGroups",
            Value::Typed(
                kind::SHORT_ARRAY,
                kind::OBJECT,
                vec![
                    object(&[
                        ("m_name", text("default")),
                        (
                            "m_materials",
                            Value::TypedMarked(
                                kind::SHORT_ARRAY,
                                kind::STRING,
                                1,
                                vec![text("materials/models/heroes/lina/lina_base.vmat")],
                            ),
                        ),
                    ]),
                    object(&[
                        ("m_name", text("1")),
                        (
                            "m_materials",
                            Value::TypedMarked(
                                kind::LONG_ARRAY,
                                kind::STRING,
                                1,
                                vec![text("materials/models/heroes/lina/lina_base_flamehair_color.vmat")],
                            ),
                        ),
                    ]),
                    object(&[
                        ("m_name", text("empty")),
                        ("m_materials", Value::TypedMarked(kind::SHORT_ARRAY, kind::STRING, 1, vec![])),
                    ]),
                ],
            ),
        ),
        (
            "m_sideMarked",
            Value::TypedMarked(kind::SIDE_ARRAY, kind::STRING, 2, vec![text("models/a.vmdl"), text("models/b.vmdl")]),
        ),
    ]);

    let encoded = encode_block_uncompressed(guid, &v5_val).unwrap();
    let decoded = decode_block(&encoded).unwrap();
    assert_eq!(decoded.version(), 5);
    assert_eq!(decoded.value, v5_val);
    assert_eq!(decoded.encode_uncompressed().unwrap(), encoded);

    let number = |field: usize| u32_at(&encoded, 20 + 4 * field).unwrap();
    assert_eq!(number(Header::KINDS) - number(Header::VALUES), 9);

    let mut visited = Vec::new();
    decoded.value.for_each_string(&mut |_, s| visited.push(s.to_string()));
    assert!(visited.contains(&"materials/models/heroes/lina/lina_base.vmat".to_string()));
    assert!(visited.contains(&"models/a.vmdl".to_string()));

    let earlier_val = object(&[
        (
            "m_materials_long",
            Value::TypedMarked(kind::LONG_ARRAY, kind::STRING, 1, vec![text("materials/a.vmat"), text("materials/b.vmat")]),
        ),
        (
            "m_materials_short",
            Value::TypedMarked(kind::SHORT_ARRAY, kind::STRING, 1, vec![text("materials/c.vmat")]),
        ),
        ("m_empty", Value::TypedMarked(kind::LONG_ARRAY, kind::STRING, 1, vec![])),
    ]);
    for version in [2u8, 3, 4] {
        for comp in [UNPACKED, LZ4] {
            let block = earlier::Document::made(version, comp, earlier_val.clone()).write().unwrap();
            let decoded = decode_block(&block).unwrap();
            assert_eq!(decoded.version(), version);
            assert_eq!(decoded.value, earlier_val);
            let plain = decoded.encode_uncompressed().unwrap();
            assert_eq!(u32_at(&plain, 20).unwrap(), UNPACKED);
            assert_eq!(decode_block(&plain).unwrap().value, earlier_val);
        }
    }
}

#[test]
fn replace_strings_supports_variable_length_rewrites_across_v2_to_v5_including_side_eights() {
    let guid = [0x7C; 16];
    let mut map = std::collections::HashMap::new();
    map.insert(
        "materials/models/heroes/lina/lina_base.vmat".to_string(),
        "materials/models/heroes/lina/lina_base_flamehair_calavera_color.vmat".to_string(),
    );
    map.insert("materials/long_name_for_shrink_test.vmat".to_string(), "materials/s.vmat".to_string());

    let v5_val = object(&[
        ("m_material", Value::Marked(1, Box::new(text("materials/models/heroes/lina/lina_base.vmat")))),
        ("m_other", text("materials/long_name_for_shrink_test.vmat")),
        ("m_sideInts", Value::Typed(kind::SIDE_ARRAY, kind::INT32, vec![Value::Int(kind::INT32, 10), Value::Int(kind::INT32, 20)])),
        ("m_sideDoubles", Value::Typed(kind::SIDE_ARRAY, kind::DOUBLE, vec![Value::Double(1.25), Value::Double(-3.5)])),
    ]);
    let v5_block = encode_block_uncompressed(guid, &v5_val).unwrap();
    let (mut nums, f, s) = unpacked(&v5_block).unwrap();
    let (fp, sp) = (lz4::pack(&f), lz4::pack(&s));
    nums[Header::COMPRESSION] = LZ4;
    nums[1] = 0x4000_0000;
    nums[Header::FIRST_PACKED] = fp.len() as u32;
    nums[Header::SECOND_PACKED] = sp.len() as u32;
    nums[Header::TOTAL_PACKED] = (fp.len() + sp.len()) as u32;
    let mut v5_lz4 = v5_block[..20].to_vec();
    for n in nums {
        v5_lz4.extend_from_slice(&n.to_le_bytes());
    }
    v5_lz4.extend_from_slice(&fp);
    v5_lz4.extend_from_slice(&sp);

    let updated = replace_strings(&v5_lz4, &map).unwrap().expect("must rewrite");
    let decoded = decode_block(&updated).unwrap().value;
    assert_eq!(
        decoded.get("m_material"),
        Some(&Value::Marked(1, Box::new(text("materials/models/heroes/lina/lina_base_flamehair_calavera_color.vmat"))))
    );
    assert_eq!(decoded.get("m_other"), Some(&text("materials/s.vmat")));
    assert_eq!(decoded.get("m_sideInts"), v5_val.get("m_sideInts"));
    assert_eq!(decoded.get("m_sideDoubles"), v5_val.get("m_sideDoubles"));
    assert!(replace_strings(&updated, &map).unwrap().is_none());

    let earlier_val = object(&[
        ("m_material", Value::Marked(1, Box::new(text("materials/models/heroes/lina/lina_base.vmat")))),
        ("m_keep", text("unchanged")),
        ("m_other", text("materials/long_name_for_shrink_test.vmat")),
        ("m_num", Value::Double(42.5)),
    ]);
    for version in [2u8, 3, 4] {
        let blk = earlier::Document::made(version, LZ4, earlier_val.clone()).write().unwrap();
        let updated = replace_strings(&blk, &map).unwrap().expect("must rewrite");
        assert_eq!(u32_at(&updated, 20).unwrap(), UNPACKED);
        let decoded = decode_block(&updated).unwrap().value;
        assert_eq!(
            decoded.get("m_material"),
            Some(&Value::Marked(1, Box::new(text("materials/models/heroes/lina/lina_base_flamehair_calavera_color.vmat"))))
        );
        assert_eq!(decoded.get("m_keep"), Some(&text("unchanged")));
        assert_eq!(decoded.get("m_other"), Some(&text("materials/s.vmat")));
        assert_eq!(decoded.get("m_num"), Some(&Value::Double(42.5)));
        assert!(replace_strings(&updated, &map).unwrap().is_none());
    }
}
