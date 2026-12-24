use crate::error::{Error, Result};

const WHAT: &str = "a compiled file of sound events";

const MAGIC: &[u8; 4] = b"\x053VK";
const TRAILER: u32 = 0xFFEE_DD00;
const HEADER: usize = 20 + 25 * 4;
const UNPACKED: u32 = 0;
const LZ4: u32 = 1;
const MAX_DEPTH: usize = 64;
const MAX_PREALLOC: usize = 4096;

pub const ZERO: u8 = kind::INT_ZERO;
pub const DOUBLE_ONE: u8 = kind::DOUBLE_ONE;
pub(crate) const OBJECT: u8 = kind::OBJECT;
pub(crate) const SHORT_ARRAY: u8 = kind::SHORT_ARRAY;

const MARK: u8 = 0x80;
const SUBTYPE: u8 = 0x40;
const KIND_MASK: u8 = 0x3F;
const SIDE_ARRAY_POOL_THRESHOLD: usize = 32;

pub(crate) mod kind {
    pub const NULL: u8 = 1;
    pub const BOOL: u8 = 2;
    pub const INT64: u8 = 3;
    pub const UINT64: u8 = 4;
    pub const DOUBLE: u8 = 5;
    pub const STRING: u8 = 6;
    pub const ARRAY: u8 = 8;
    pub const OBJECT: u8 = 9;
    pub const LONG_ARRAY: u8 = 10;
    pub const INT32: u8 = 11;
    pub const UINT32: u8 = 12;
    pub const TRUE: u8 = 13;
    pub const FALSE: u8 = 14;
    pub const INT_ZERO: u8 = 15;
    pub const INT_ONE: u8 = 16;
    pub const DOUBLE_ZERO: u8 = 17;
    pub const DOUBLE_ONE: u8 = 18;
    pub const SHORT_ARRAY: u8 = 24;
    pub const SIDE_ARRAY: u8 = 25;
    pub const UINT64_ZERO: u8 = 26;
    pub const UINT64_ONE: u8 = 27;
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Plain(u8),
    Bool(bool),
    Int(u8, i64),
    Double(f64),
    String(Option<String>),
    Array(Vec<Value>),
    Object(Vec<(String, Value)>),
    Typed(u8, u8, Vec<Value>),
    TypedMarked(u8, u8, u8, Vec<Value>),
    Marked(u8, Box<Value>),
}

impl Value {
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Object(members) => members.iter().find(|(name, _)| name == key).map(|(_, value)| value),
            _ => None,
        }
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Value> {
        match self {
            Value::Object(members) => members.iter_mut().find(|(name, _)| name == key).map(|(_, value)| value),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(Some(text)) => Some(text.as_str()),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(items) | Value::Typed(_, _, items) | Value::TypedMarked(_, _, _, items) => Some(items.as_slice()),
            _ => None,
        }
    }

    pub fn as_array_mut(&mut self) -> Option<&mut Vec<Value>> {
        match self {
            Value::Array(items) | Value::Typed(_, _, items) | Value::TypedMarked(_, _, _, items) => Some(items),
            _ => None,
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Value::Plain(kind::INT_ZERO | kind::UINT64_ZERO) => Some(0),
            Value::Plain(kind::INT_ONE | kind::UINT64_ONE) => Some(1),
            Value::Int(kind::UINT64, n) => Some(*n as u64),
            Value::Int(kind::INT64 | kind::INT32 | kind::UINT32, n) => u64::try_from(*n).ok(),
            _ => None,
        }
    }

    pub fn for_each_string<'a>(&'a self, visit: &mut impl FnMut(Option<&'a str>, &'a str)) {
        self.strings_under(None, visit);
    }

    fn strings_under<'a>(&'a self, key: Option<&'a str>, visit: &mut impl FnMut(Option<&'a str>, &'a str)) {
        match self {
            Value::String(Some(text)) => visit(key, text),
            Value::Array(items) | Value::Typed(_, _, items) | Value::TypedMarked(_, _, _, items) => {
                items.iter().for_each(|item| item.strings_under(key, visit))
            }
            Value::Marked(_, value) => value.strings_under(key, visit),
            Value::Object(members) => members.iter().for_each(|(name, value)| value.strings_under(Some(name), visit)),
            _ => {}
        }
    }
}

pub struct Compiled<'a> {
    file: &'a [u8],
    entry: usize,
    data: std::ops::Range<usize>,
}

pub(crate) fn u32_at_what(bytes: &[u8], at: usize, what: &str) -> Result<u32> {
    let end = at.checked_add(4).ok_or_else(|| Error::format(what, "the file is cut short"))?;
    bytes
        .get(at..end)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| Error::format(what, "the file is cut short"))
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32> {
    u32_at_what(bytes, at, WHAT)
}

pub(crate) fn checked_take<'b>(buffer: &'b [u8], at: usize, len: usize, what: &str) -> Result<&'b [u8]> {
    at.checked_add(len)
        .and_then(|end| buffer.get(at..end))
        .ok_or_else(|| Error::format(what, "its values are cut short"))
}

pub(crate) fn read_c_strings<'b>(blob: &'b [u8], count: usize, what: &str) -> Result<(Vec<String>, &'b [u8])> {
    let mut strings = Vec::with_capacity(count.min(blob.len()).min(MAX_PREALLOC));
    let mut rest = blob;
    for _ in 0..count {
        let end = memchr::memchr(0, rest).ok_or_else(|| Error::format(what, "its values are cut short"))?;
        strings.push(String::from_utf8(rest[..end].to_vec()).map_err(|_| Error::format(what, "a string is not UTF-8"))?);
        rest = &rest[end + 1..];
    }
    Ok((strings, rest))
}

#[derive(Default)]
pub(crate) struct StringTable {
    pub strings: Vec<String>,
    index: crate::hash::FxHashMap<String, i32>,
}

impl StringTable {
    pub fn from_existing(strings: Vec<String>) -> Self {
        let index = strings.iter().enumerate().rev().map(|(i, text)| (text.clone(), i as i32)).collect();
        StringTable { strings, index }
    }

    pub fn intern(&mut self, text: &str) -> i32 {
        if let Some(&index) = self.index.get(text) {
            return index;
        }
        let index = self.strings.len() as i32;
        self.strings.push(text.to_string());
        self.index.insert(text.to_string(), index);
        index
    }
}

impl<'a> Compiled<'a> {
    pub fn parse(file: &'a [u8]) -> Result<Compiled<'a>> {
        let blocks = crate::resource::block_table(file, WHAT)?;
        let mut found = None;
        let mut last_end = 0usize;
        let mut table_end = 16usize;
        for block in blocks {
            let end = block.end().ok_or_else(|| Error::format(WHAT, "the file is cut short"))?;
            let entry_end = block.entry.checked_add(12).ok_or_else(|| Error::format(WHAT, "the file is cut short"))?;
            table_end = table_end.max(entry_end);
            if &block.name == b"DATA" {
                found = Some((block.entry, block.start..end));
            }
            last_end = last_end.max(end);
        }
        let (entry, data) = found.ok_or_else(|| Error::format(WHAT, "it has no block DATA"))?;
        if data.start < table_end || data.end != last_end || data.end != file.len() {
            return Err(Error::format(WHAT, "its block DATA is not the last thing in it"));
        }
        Ok(Compiled { file, entry, data })
    }

    pub fn values(&self) -> Result<Value> {
        read(self.data())
    }

    pub fn data(&self) -> &'a [u8] {
        &self.file[self.data.clone()]
    }

    pub fn with_values(&self, value: &Value) -> Result<Vec<u8>> {
        self.with_data(&write(value, self.data())?)
    }

    pub fn with_data(&self, block: &[u8]) -> Result<Vec<u8>> {
        let mut out = self.file[..self.data.start].to_vec();
        out.extend_from_slice(block);
        let total = u32::try_from(out.len()).map_err(|_| Error::format(WHAT, "the file would be too big"))?;
        out[0..4].copy_from_slice(&total.to_le_bytes());
        out[self.entry + 8..self.entry + 12].copy_from_slice(&(block.len() as u32).to_le_bytes());
        Ok(out)
    }
}

#[derive(Default)]
struct Header {
    numbers: [u32; 25],
}

impl Header {
    const COMPRESSION: usize = 0;
    const STRING_BYTES: usize = 2;
    const FIRST_INTS: usize = 3;
    const FIRST_EIGHTS: usize = 4;
    const KINDS: usize = 5;
    const ROOM: usize = 6;
    const TOTAL: usize = 7;
    const TOTAL_PACKED: usize = 8;
    const BLOCKS: usize = 9;
    const FIRST_SIZE: usize = 13;
    const FIRST_PACKED: usize = 14;
    const SECOND_SIZE: usize = 15;
    const SECOND_PACKED: usize = 16;
    const BYTES: usize = 17;
    const SHORTS: usize = 18;
    const INTS: usize = 19;
    const EIGHTS: usize = 20;
    const VALUES: usize = 21;
    const OBJECTS: usize = 22;
    const SHORT_ARRAYS: usize = 23;
    const SHORT_ARRAY_ITEMS: usize = 24;

    fn get(&self, field: usize) -> usize {
        self.numbers[field] as usize
    }
}

fn align(at: usize, to: usize) -> usize {
    at.div_ceil(to) * to
}

fn checked_align(at: usize, to: usize) -> Option<usize> {
    at.div_ceil(to).checked_mul(to)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Kv3Block {
    version: u8,
    format_guid: [u8; 16],
    earlier_meta: Option<(Vec<u8>, Vec<String>)>,
    pub value: Value,
}

impl Kv3Block {
    pub fn version(&self) -> u8 {
        self.version
    }

    pub fn format_guid(&self) -> [u8; 16] {
        self.format_guid
    }

    pub fn encode_uncompressed(&self) -> Result<Vec<u8>> {
        self.reencode(&self.value)
    }

    pub fn reencode(&self, value: &Value) -> Result<Vec<u8>> {
        match &self.earlier_meta {
            None => encode_block_uncompressed(self.format_guid, value),
            Some((header, strings)) => {
                let mut doc = earlier::Document::from_parts(header.clone(), strings.clone(), value.clone());
                doc.not_compressed();
                doc.write()
            }
        }
    }
}

pub(crate) fn from_the_first_version(block: &[u8]) -> Result<std::borrow::Cow<'_, [u8]>> {
    earlier::from_the_first_version(block)
}

pub fn decode_block(block: &[u8]) -> Result<Kv3Block> {
    if block.len() < 20 || &block[1..4] != b"3VK" {
        return Err(Error::format(WHAT, "its values are not binary KeyValues 3 (versions 2 to 5)"));
    }
    let version = block[0];
    let format_guid: [u8; 16] = block[4..20]
        .try_into()
        .map_err(|_| Error::format(WHAT, "its values are cut short"))?;
    match version {
        5 => {
            let value = read(block)?;
            Ok(Kv3Block { version, format_guid, earlier_meta: None, value })
        }
        2..=4 => {
            let doc = earlier::read(block)?;
            let (header, strings, value) = doc.into_parts();
            Ok(Kv3Block { version, format_guid, earlier_meta: Some((header, strings)), value })
        }
        other => Err(Error::format(WHAT, format!("KeyValues 3 version {other} is not supported"))),
    }
}

pub fn read(block: &[u8]) -> Result<Value> {
    let (header, first, second) = unpack(block)?;
    let mut reader = Reader::new(&header, &first, &second)?;
    let value = reader.value(None, false, 0)?;
    reader.finish()?;
    Ok(value)
}

pub fn unpacked(block: &[u8]) -> Result<([u32; 25], Vec<u8>, Vec<u8>)> {
    let (header, first, second) = unpack(block)?;
    Ok((header.numbers, first, second))
}

fn unpack(block: &[u8]) -> Result<(Header, Vec<u8>, Vec<u8>)> {
    if block.get(..4) != Some(MAGIC.as_slice()) {
        return Err(Error::format(WHAT, "its values are not KeyValues 3 of the fifth version"));
    }
    let mut header = Header::default();
    for (index, number) in header.numbers.iter_mut().enumerate() {
        *number = u32_at(block, 20 + 4 * index)?;
    }
    if header.get(Header::BLOCKS) != 0 {
        return Err(Error::format(WHAT, "it holds trailing binary blocks, which this tool does not know"));
    }
    let cut_short = || Error::format(WHAT, "its values are cut short");
    let (first, second) = match header.numbers[Header::COMPRESSION] {
        UNPACKED => {
            if header.get(Header::FIRST_PACKED) != 0 || header.get(Header::SECOND_PACKED) != 0 {
                return Err(Error::format(WHAT, "its values are not the size it says"));
            }
            let first_end = HEADER.checked_add(header.get(Header::FIRST_SIZE)).ok_or_else(cut_short)?;
            let second_end = first_end.checked_add(header.get(Header::SECOND_SIZE)).ok_or_else(cut_short)?;
            let first = block.get(HEADER..first_end).ok_or_else(cut_short)?.to_vec();
            let second = block.get(first_end..second_end).ok_or_else(cut_short)?.to_vec();
            (first, second)
        }
        LZ4 => {
            let first_end = HEADER.checked_add(header.get(Header::FIRST_PACKED)).ok_or_else(cut_short)?;
            let second_end = first_end.checked_add(header.get(Header::SECOND_PACKED)).ok_or_else(cut_short)?;
            let first = block.get(HEADER..first_end).ok_or_else(cut_short)?;
            let second = block.get(first_end..second_end).ok_or_else(cut_short)?;
            (lz4::unpack(first, header.get(Header::FIRST_SIZE))?, lz4::unpack(second, header.get(Header::SECOND_SIZE))?)
        }
        _ => return Err(Error::format(WHAT, "its values are compressed in a way this tool does not know")),
    };
    Ok((header, first, second))
}

struct Reader<'b> {
    strings: Vec<String>,
    counts: &'b [u8],
    bytes: &'b [u8],
    ints: &'b [u8],
    eights: &'b [u8],
    side_ints: &'b [u8],
    side_eights: &'b [u8],
    kinds: &'b [u8],
    at: [usize; 7],
    nodes_left: usize,
}

const COUNTS: usize = 0;
const BYTES: usize = 1;
const INTS: usize = 2;
const EIGHTS: usize = 3;
const SIDE_INTS: usize = 4;
const SIDE_EIGHTS: usize = 5;
const KINDS: usize = 6;

impl<'b> Reader<'b> {
    fn new(header: &Header, first: &'b [u8], second: &'b [u8]) -> Result<Reader<'b>> {
        let cut_short = || Error::format(WHAT, "its values are cut short");
        let take = |buffer: &'b [u8], at: usize, len: usize| checked_take(buffer, at, len, WHAT);
        let string_bytes = header.get(Header::STRING_BYTES);
        let blob = take(first, 0, string_bytes)?;
        let ints_at = checked_align(string_bytes, 4).ok_or_else(cut_short)?;
        let first_ints = header.get(Header::FIRST_INTS);
        if first_ints == 0 {
            return Err(Error::format(WHAT, "its first buffer is laid out in a way this tool does not know"));
        }
        let count = u32_at(first, ints_at)? as usize;
        let (strings, _) = read_c_strings(blob, count, WHAT)?;
        let side_ints_at = ints_at.checked_add(4).ok_or_else(cut_short)?;
        let side_ints_len = (first_ints - 1).checked_mul(4).ok_or_else(cut_short)?;
        let side_ints = take(first, side_ints_at, side_ints_len)?;
        let after_ints = side_ints_at.checked_add(side_ints_len).ok_or_else(cut_short)?;
        let side_eights_count = header.get(Header::FIRST_EIGHTS);
        let side_eights_at = if side_eights_count > 0 {
            checked_align(after_ints, 8).ok_or_else(cut_short)?
        } else {
            after_ints
        };
        let side_eights_len = side_eights_count.checked_mul(8).ok_or_else(cut_short)?;
        let side_eights = take(first, side_eights_at, side_eights_len)?;
        if side_eights_at.checked_add(side_eights_len) != Some(first.len()) {
            return Err(Error::format(WHAT, "its first buffer is not the size it says"));
        }

        let mut at = 0usize;
        let counts_len = header.get(Header::OBJECTS).checked_mul(4).ok_or_else(cut_short)?;
        let counts = take(second, at, counts_len)?;
        at = at.checked_add(counts.len()).ok_or_else(cut_short)?;
        let bytes = take(second, at, header.get(Header::BYTES))?;
        at = at.checked_add(bytes.len()).ok_or_else(cut_short)?;
        if header.get(Header::SHORTS) != 0 {
            return Err(Error::format(WHAT, "it has two-byte numbers, which this tool does not know"));
        }
        let ints_count = header.get(Header::INTS);
        let ints = if ints_count > 0 {
            at = checked_align(at, 4).ok_or_else(cut_short)?;
            let len = ints_count.checked_mul(4).ok_or_else(cut_short)?;
            let slice = take(second, at, len)?;
            at = at.checked_add(len).ok_or_else(cut_short)?;
            slice
        } else {
            &[]
        };
        let eights_count = header.get(Header::EIGHTS);
        let eights = if eights_count > 0 {
            at = checked_align(at, 8).ok_or_else(cut_short)?;
            let len = eights_count.checked_mul(8).ok_or_else(cut_short)?;
            let slice = take(second, at, len)?;
            at = at.checked_add(len).ok_or_else(cut_short)?;
            slice
        } else {
            &[]
        };
        let kinds = take(second, at, header.get(Header::KINDS))?;
        at = at.checked_add(kinds.len()).ok_or_else(cut_short)?;
        if u32_at(second, at)? != TRAILER || at.checked_add(4) != Some(second.len()) {
            return Err(Error::format(WHAT, "its second buffer does not end where it should"));
        }
        let nodes_left = first.len().saturating_add(second.len()).saturating_mul(16).max(65_536);
        Ok(Reader { strings, counts, bytes, ints, eights, side_ints, side_eights, kinds, at: [0; 7], nodes_left })
    }

    fn next(&mut self, stream: usize, len: usize) -> Result<&'b [u8]> {
        let buffer = [self.counts, self.bytes, self.ints, self.eights, self.side_ints, self.side_eights, self.kinds][stream];
        let at = self.at[stream];
        let end = at.checked_add(len).ok_or_else(|| Error::format(WHAT, "its values are cut short"))?;
        let found = buffer.get(at..end).ok_or_else(|| Error::format(WHAT, "its values are cut short"))?;
        self.at[stream] = end;
        Ok(found)
    }

    fn int_from(&mut self, stream: usize) -> Result<i32> {
        let b = self.next(stream, 4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn eight(&mut self, stream: usize) -> Result<[u8; 8]> {
        let b = self.next(stream, 8)?;
        Ok([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
    }

    fn string(&mut self, index: i32) -> Result<Option<String>> {
        if index == -1 {
            return Ok(None);
        }
        let found = usize::try_from(index).ok().and_then(|index| self.strings.get(index));
        found.cloned().map(Some).ok_or_else(|| Error::format(WHAT, "a string is not in its list of strings"))
    }

    fn value(&mut self, of: Option<u8>, side: bool, depth: usize) -> Result<Value> {
        if depth >= MAX_DEPTH {
            return Err(Error::format(WHAT, "its values are nested too deeply"));
        }
        if self.nodes_left == 0 {
            return Err(Error::format(WHAT, "it has too many values for its size"));
        }
        self.nodes_left -= 1;
        let (of, mark) = match of {
            Some(of) => (of, None),
            None => {
                let raw = self.next(KINDS, 1)?[0];
                if raw & SUBTYPE != 0 {
                    return Err(Error::format(WHAT, "a value carries a subtype flag, which this tool does not know"));
                }
                let mark = if raw & MARK != 0 { Some(self.next(KINDS, 1)?[0]) } else { None };
                (raw & KIND_MASK, mark)
            }
        };
        let int_stream = if side { SIDE_INTS } else { INTS };
        let eight_stream = if side { SIDE_EIGHTS } else { EIGHTS };
        let value = match of {
            kind::NULL
            | kind::TRUE
            | kind::FALSE
            | kind::INT_ZERO
            | kind::INT_ONE
            | kind::DOUBLE_ZERO
            | kind::DOUBLE_ONE
            | kind::UINT64_ZERO
            | kind::UINT64_ONE => Value::Plain(of),
            kind::BOOL if !side => Value::Bool(self.next(BYTES, 1)?[0] != 0),
            kind::INT64 => Value::Int(of, i64::from_le_bytes(self.eight(eight_stream)?)),
            kind::UINT64 => Value::Int(of, u64::from_le_bytes(self.eight(eight_stream)?) as i64),
            kind::INT32 => Value::Int(of, i64::from(self.int_from(int_stream)?)),
            kind::UINT32 => Value::Int(of, i64::from(self.int_from(int_stream)? as u32)),
            kind::DOUBLE => Value::Double(f64::from_le_bytes(self.eight(eight_stream)?)),
            kind::STRING => {
                let index = self.int_from(int_stream)?;
                Value::String(self.string(index)?)
            }
            kind::ARRAY if !side => {
                let len = usize::try_from(self.int_from(INTS)?).map_err(|_| Error::format(WHAT, "an array has a length below zero"))?;
                let mut items = Vec::with_capacity(len.min(MAX_PREALLOC));
                for _ in 0..len {
                    items.push(self.value(None, false, depth + 1)?);
                }
                Value::Array(items)
            }
            kind::OBJECT if !side => {
                let b = self.next(COUNTS, 4)?;
                let len = u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize;
                let mut members = Vec::with_capacity(len.min(MAX_PREALLOC));
                for _ in 0..len {
                    let index = self.int_from(INTS)?;
                    let name = self.string(index)?.unwrap_or_default();
                    members.push((name, self.value(None, false, depth + 1)?));
                }
                Value::Object(members)
            }
            kind::LONG_ARRAY | kind::SHORT_ARRAY | kind::SIDE_ARRAY if !side => {
                let len = if of == kind::LONG_ARRAY {
                    usize::try_from(self.int_from(INTS)?).map_err(|_| Error::format(WHAT, "an array has a length below zero"))?
                } else {
                    usize::from(self.next(BYTES, 1)?[0])
                };
                let items_raw = self.next(KINDS, 1)?[0];
                if items_raw & SUBTYPE != 0 {
                    return Err(Error::format(WHAT, "an array's items carry a subtype flag, which this tool does not know"));
                }
                let item_mark = if items_raw & MARK != 0 { Some(self.next(KINDS, 1)?[0]) } else { None };
                let items = items_raw & KIND_MASK;
                let item_side = of == kind::SIDE_ARRAY;
                if item_side
                    && !matches!(items, kind::INT32 | kind::UINT32 | kind::STRING | kind::DOUBLE | kind::INT64 | kind::UINT64)
                {
                    return Err(Error::format(WHAT, format!("an array in the first buffer holds values of kind {items}")));
                }
                let mut values = Vec::with_capacity(len.min(MAX_PREALLOC));
                for _ in 0..len {
                    values.push(self.value(Some(items), item_side, depth + 1)?);
                }
                match item_mark {
                    Some(mark) => Value::TypedMarked(of, items, mark, values),
                    None => Value::Typed(of, items, values),
                }
            }
            other => return Err(Error::format(WHAT, format!("it has a value of kind {other}, which this tool does not know"))),
        };
        Ok(match mark {
            Some(mark) => Value::Marked(mark, Box::new(value)),
            None => value,
        })
    }

    fn finish(&self) -> Result<()> {
        let lens = [
            self.counts.len(),
            self.bytes.len(),
            self.ints.len(),
            self.eights.len(),
            self.side_ints.len(),
            self.side_eights.len(),
            self.kinds.len(),
        ];
        if self.at != lens {
            return Err(Error::format(WHAT, "it holds more than its values"));
        }
        Ok(())
    }
}

#[derive(Default)]
struct Writer {
    strings: StringTable,
    counts: Vec<u8>,
    bytes: Vec<u8>,
    ints: Vec<u8>,
    eights: Vec<u8>,
    side_ints: Vec<u8>,
    side_eights: Vec<u8>,
    kinds: Vec<u8>,
    extra_kinds: usize,
    objects: usize,
    all_arrays: usize,
    short_arrays: usize,
    short_array_items: usize,
}

impl Writer {
    fn string(&mut self, text: &str) -> i32 {
        self.strings.intern(text)
    }

    fn int(&mut self, value: i32, side: bool) {
        let target = if side { &mut self.side_ints } else { &mut self.ints };
        target.extend_from_slice(&value.to_le_bytes());
    }

    fn eight(&mut self, bytes: [u8; 8], side: bool) {
        let target = if side { &mut self.side_eights } else { &mut self.eights };
        target.extend_from_slice(&bytes);
    }

    fn len_byte(&mut self, len: usize) -> Result<()> {
        let len = u8::try_from(len).map_err(|_| Error::format(WHAT, "a short array would have more than 255 items"))?;
        self.bytes.push(len);
        Ok(())
    }

    fn value(&mut self, value: &Value, of: Option<u8>, side: bool) -> Result<()> {
        let (value, mark) = match value {
            Value::Marked(mark, inner) => (inner.as_ref(), Some(*mark)),
            plain => (plain, None),
        };
        let kind = match value {
            Value::Plain(kind) => *kind,
            Value::Bool(_) => kind::BOOL,
            Value::Int(kind, _) => *kind,
            Value::Double(_) => kind::DOUBLE,
            Value::String(_) => kind::STRING,
            Value::Array(_) => kind::ARRAY,
            Value::Object(_) => kind::OBJECT,
            Value::Typed(kind @ (kind::LONG_ARRAY | kind::SHORT_ARRAY | kind::SIDE_ARRAY), _, _)
            | Value::TypedMarked(kind @ (kind::LONG_ARRAY | kind::SHORT_ARRAY | kind::SIDE_ARRAY), _, _, _) => *kind,
            Value::Typed(..) | Value::TypedMarked(..) | Value::Marked(..) => {
                return Err(Error::format(WHAT, "it has a value that the fifth version is not known to write"));
            }
        };
        match (of, mark) {
            (Some(of), None) if of == kind => {}
            (Some(_), _) => return Err(Error::format(WHAT, "an item of a typed array is marked or not of the array's kind")),
            (None, Some(mark)) => {
                self.kinds.extend_from_slice(&[kind | MARK, mark]);
                self.extra_kinds += 1;
            }
            (None, None) => self.kinds.push(kind),
        }
        match value {
            Value::Plain(_) | Value::Marked(..) => {}
            Value::Bool(value) if !side => self.bytes.push(u8::from(*value)),
            Value::Int(kind::INT32 | kind::UINT32, value) => self.int(*value as i32, side),
            Value::Int(_, value) => self.eight(value.to_le_bytes(), side),
            Value::Double(value) => self.eight(value.to_le_bytes(), side),
            Value::String(text) => {
                let index = text.as_deref().map_or(-1, |text| self.string(text));
                self.int(index, side);
            }
            Value::Array(items) if !side => {
                let len = i32::try_from(items.len()).map_err(|_| Error::format(WHAT, "an array would be too long"))?;
                self.all_arrays += 1;
                self.short_arrays += 1;
                self.short_array_items += items.len().max(1);
                self.int(len, false);
                for item in items {
                    self.value(item, None, false)?;
                }
            }
            Value::Object(members) if !side => {
                let len = u32::try_from(members.len()).map_err(|_| Error::format(WHAT, "an object would have too many members"))?;
                self.objects += 1;
                self.counts.extend_from_slice(&len.to_le_bytes());
                for (name, value) in members {
                    let index = if name.is_empty() { -1 } else { self.string(name) };
                    self.int(index, false);
                    self.value(value, None, false)?;
                }
            }
            Value::Typed(kind, items_kind, items) if !side => {
                self.write_typed(*kind, *items_kind, None, items)?;
            }
            Value::TypedMarked(kind, items_kind, item_mark, items) if !side => {
                self.write_typed(*kind, *items_kind, Some(*item_mark), items)?;
            }
            _ => return Err(Error::format(WHAT, "an array in the first buffer holds an unsupported value kind")),
        }
        Ok(())
    }

    fn write_typed(&mut self, kind: u8, items_kind: u8, item_mark: Option<u8>, items: &[Value]) -> Result<()> {
        if kind == kind::LONG_ARRAY {
            let len = i32::try_from(items.len()).map_err(|_| Error::format(WHAT, "an array would be too long"))?;
            self.int(len, false);
        } else {
            self.len_byte(items.len())?;
        }
        let item_side = kind == kind::SIDE_ARRAY;
        if item_side
            && !matches!(items_kind, kind::INT32 | kind::UINT32 | kind::STRING | kind::DOUBLE | kind::INT64 | kind::UINT64)
        {
            return Err(Error::format(WHAT, format!("an array in the first buffer cannot hold values of kind {items_kind}")));
        }
        self.all_arrays += 1;
        if !item_side || items.len() >= SIDE_ARRAY_POOL_THRESHOLD {
            self.short_arrays += 1;
            self.short_array_items += items.len().max(1);
        }
        match item_mark {
            Some(mark) => {
                self.kinds.extend_from_slice(&[items_kind | MARK, mark]);
                self.extra_kinds += 2;
            }
            None => {
                self.kinds.push(items_kind);
                self.extra_kinds += 1;
            }
        }
        for item in items {
            self.value(item, Some(items_kind), item_side)?;
        }
        Ok(())
    }
}

pub fn encode_block_uncompressed(format_guid: [u8; 16], value: &Value) -> Result<Vec<u8>> {
    let mut writer = Writer::default();
    writer.value(value, None, false)?;

    let mut first = Vec::new();
    for text in &writer.strings.strings {
        first.extend_from_slice(text.as_bytes());
        first.push(0);
    }
    let string_bytes = first.len();
    first.resize(align(first.len(), 4), 0);
    first.extend_from_slice(&(writer.strings.strings.len() as u32).to_le_bytes());
    first.extend_from_slice(&writer.side_ints);
    if !writer.side_eights.is_empty() {
        first.resize(align(first.len(), 8), 0);
        first.extend_from_slice(&writer.side_eights);
    }

    let mut second = writer.counts.clone();
    second.extend_from_slice(&writer.bytes);
    if !writer.ints.is_empty() {
        second.resize(align(second.len(), 4), 0);
        second.extend_from_slice(&writer.ints);
    }
    if !writer.eights.is_empty() {
        second.resize(align(second.len(), 8), 0);
        second.extend_from_slice(&writer.eights);
    }
    second.extend_from_slice(&writer.kinds);
    second.extend_from_slice(&TRAILER.to_le_bytes());

    let room = |count: usize| u16::try_from(count).map_err(|_| Error::format(WHAT, "it would have too many objects or arrays"));
    let mut header = Header::default();
    header.numbers[Header::COMPRESSION] = UNPACKED;
    header.numbers[1] = 0;
    let total = first.len() + second.len();
    let numbers = [
        (Header::STRING_BYTES, string_bytes),
        (Header::FIRST_INTS, 1 + writer.side_ints.len() / 4),
        (Header::FIRST_EIGHTS, writer.side_eights.len() / 8),
        (Header::KINDS, writer.kinds.len()),
        (Header::ROOM, usize::from(room(writer.objects)?) | usize::from(room(writer.all_arrays)?) << 16),
        (Header::TOTAL, total),
        (Header::TOTAL_PACKED, total),
        (Header::FIRST_SIZE, first.len()),
        (Header::FIRST_PACKED, 0),
        (Header::SECOND_SIZE, second.len()),
        (Header::SECOND_PACKED, 0),
        (Header::BYTES, writer.bytes.len()),
        (Header::SHORTS, 0),
        (Header::INTS, writer.ints.len() / 4),
        (Header::EIGHTS, writer.eights.len() / 8),
        (Header::VALUES, writer.kinds.len() - writer.extra_kinds),
        (Header::OBJECTS, writer.objects),
        (Header::SHORT_ARRAYS, writer.short_arrays),
        (Header::SHORT_ARRAY_ITEMS, writer.short_array_items),
    ];
    for (field, number) in numbers {
        header.numbers[field] = u32::try_from(number).map_err(|_| Error::format(WHAT, "it would be too big"))?;
    }

    let mut out = Vec::with_capacity(HEADER + total);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&format_guid);
    for number in header.numbers {
        out.extend_from_slice(&number.to_le_bytes());
    }
    out.extend_from_slice(&first);
    out.extend_from_slice(&second);
    Ok(out)
}

pub fn write(value: &Value, like: &[u8]) -> Result<Vec<u8>> {
    if like.get(..4) != Some(MAGIC.as_slice()) || like.len() < HEADER {
        return Err(Error::format(WHAT, "its values are not KeyValues 3 of the fifth version"));
    }
    if !matches!(u32_at(like, 20)?, UNPACKED | LZ4) {
        return Err(Error::format(WHAT, "its values are compressed in a way this tool does not know"));
    }
    let format_guid: [u8; 16] = like[4..20]
        .try_into()
        .map_err(|_| Error::format(WHAT, "its values are cut short"))?;
    encode_block_uncompressed(format_guid, value)
}

pub fn replace_strings_same_len(block: &[u8], map: &std::collections::HashMap<String, String>) -> Result<Option<Vec<u8>>> {
    if map.is_empty() || block.len() < 4 {
        return Ok(None);
    }
    if &block[..4] == b"VKV\x03" {
        return Err(Error::format(WHAT, "KeyValues 3 version 1 cannot have its string table redirected"));
    }
    if &block[1..4] != b"3VK" {
        return Ok(None);
    }
    match block[0] {
        5 => replace_strings_v5(block, map),
        2..=4 => replace_strings_earlier(block, map),
        ver => Err(Error::format(WHAT, format!("KeyValues 3 version {ver} cannot have its string table redirected"))),
    }
}

fn replace_c_strings(table: &mut [u8], limit: Option<usize>, map: &std::collections::HashMap<String, String>) -> Result<bool> {
    let mut changed = false;
    let mut pos = 0usize;
    let mut seen = 0usize;
    while pos < table.len() {
        if limit.is_some_and(|max| seen >= max) {
            break;
        }
        let Some(rel_end) = memchr::memchr(0, &table[pos..]) else { break };
        let end = pos + rel_end;
        if let Ok(text) = std::str::from_utf8(&table[pos..end])
            && let Some(alias) = map.get(crate::resource::normal_cow(text).as_ref())
        {
            if alias.len() != end - pos {
                return Err(Error::format(WHAT, format!("replacement path {alias} does not match length of {text}")));
            }
            table[pos..end].copy_from_slice(alias.as_bytes());
            changed = true;
        }
        pos = end + 1;
        seen += 1;
    }
    Ok(changed)
}

fn replace_strings_v5(block: &[u8], map: &std::collections::HashMap<String, String>) -> Result<Option<Vec<u8>>> {
    if block.len() < HEADER {
        return Err(Error::format(WHAT, "its values are cut short"));
    }
    let mut header = Header::default();
    for (index, number) in header.numbers.iter_mut().enumerate() {
        *number = u32_at(block, 20 + 4 * index)?;
    }
    let cut_short = || Error::format(WHAT, "its values are cut short");
    let compression = header.numbers[Header::COMPRESSION];
    if compression != UNPACKED && header.numbers[Header::BLOCKS] != 0 {
        return Err(Error::format(WHAT, "its compressed values carry trailing binary blocks"));
    }
    let (mut first, second, tail_start) = match compression {
        UNPACKED => {
            let first_end = HEADER.checked_add(header.get(Header::FIRST_SIZE)).ok_or_else(cut_short)?;
            let second_end = first_end.checked_add(header.get(Header::SECOND_SIZE)).ok_or_else(cut_short)?;
            let first = block.get(HEADER..first_end).ok_or_else(cut_short)?.to_vec();
            let second = block.get(first_end..second_end).ok_or_else(cut_short)?.to_vec();
            (first, second, second_end)
        }
        LZ4 => {
            let first_end = HEADER.checked_add(header.get(Header::FIRST_PACKED)).ok_or_else(cut_short)?;
            let second_end = first_end.checked_add(header.get(Header::SECOND_PACKED)).ok_or_else(cut_short)?;
            if second_end < block.len() {
                return Err(Error::format(WHAT, "its compressed values carry trailing binary data"));
            }
            let first = lz4::unpack(block.get(HEADER..first_end).ok_or_else(cut_short)?, header.get(Header::FIRST_SIZE))?;
            let second = lz4::unpack(block.get(first_end..second_end).ok_or_else(cut_short)?, header.get(Header::SECOND_SIZE))?;
            (first, second, second_end)
        }
        _ => return Err(Error::format(WHAT, "its values are compressed in a way this tool does not know")),
    };
    let string_bytes = header.get(Header::STRING_BYTES).min(first.len());
    if !replace_c_strings(&mut first[..string_bytes], None, map)? {
        return Ok(None);
    }
    header.numbers[Header::COMPRESSION] = UNPACKED;
    header.numbers[1] = 0;
    header.numbers[Header::TOTAL_PACKED] = header.numbers[Header::TOTAL];
    header.numbers[Header::FIRST_PACKED] = 0;
    header.numbers[Header::SECOND_PACKED] = 0;
    let tail = &block[tail_start..];
    let mut out = Vec::with_capacity(HEADER + first.len() + second.len() + tail.len());
    out.extend_from_slice(&block[..20]);
    for number in header.numbers {
        out.extend_from_slice(&number.to_le_bytes());
    }
    out.extend_from_slice(&first);
    out.extend_from_slice(&second);
    out.extend_from_slice(tail);
    Ok(Some(out))
}

fn replace_strings_earlier(block: &[u8], map: &std::collections::HashMap<String, String>) -> Result<Option<Vec<u8>>> {
    let ver = block[0];
    let header_len = if ver >= 4 { 72 } else { 64 };
    if block.len() < header_len {
        return Err(Error::format(WHAT, "its values are cut short"));
    }
    let compression = u32_at(block, 20)?;
    let bytes_cnt = u32_at(block, 28)? as usize;
    let ints_cnt = u32_at(block, 32)? as usize;
    let eights_cnt = u32_at(block, 36)? as usize;
    let sk_len = u32_at(block, 40)? as usize;
    let size = u32_at(block, 48)? as usize;
    let packed = u32_at(block, 52)? as usize;
    let blocks_cnt = u32_at(block, 56)?;
    let twos = if ver >= 4 { u32_at(block, 64)? as usize } else { 0 };
    let payload_end = header_len.checked_add(packed).ok_or_else(|| Error::format(WHAT, "its values are cut short"))?;
    let payload = block.get(header_len..payload_end).ok_or_else(|| Error::format(WHAT, "its values are cut short"))?;
    if compression != UNPACKED && (blocks_cnt != 0 || payload_end < block.len()) {
        return Err(Error::format(WHAT, "its compressed values carry trailing binary blocks"));
    }
    let mut buf = match compression {
        UNPACKED => payload.to_vec(),
        LZ4 => lz4::unpack(payload, size)?,
        _ => return Err(Error::format(WHAT, "its values are compressed in a way this tool does not know")),
    };
    let cut_short = || Error::format(WHAT, "its values are cut short");
    let after_twos = if ver >= 4 && twos > 0 {
        checked_align(bytes_cnt, 2)
            .and_then(|start| twos.checked_mul(2).and_then(|len| start.checked_add(len)))
            .ok_or_else(cut_short)?
    } else {
        bytes_cnt
    };
    let ints_at = checked_align(after_twos, 4).ok_or_else(cut_short)?;
    let string_count = u32_at(&buf, ints_at)? as usize;
    let eights_at = ints_cnt
        .checked_mul(4)
        .and_then(|len| ints_at.checked_add(len))
        .and_then(|end| checked_align(end, 8))
        .ok_or_else(cut_short)?;
    let rest_at = eights_cnt
        .checked_mul(8)
        .and_then(|len| eights_at.checked_add(len))
        .ok_or_else(cut_short)?;
    let rest_end = rest_at.checked_add(sk_len).ok_or_else(cut_short)?;
    if rest_end > buf.len() {
        return Err(Error::format(WHAT, "its values are cut short"));
    }
    if !replace_c_strings(&mut buf[rest_at..rest_end], Some(string_count), map)? {
        return Ok(None);
    }
    let tail = &block[payload_end..];
    let mut out = Vec::with_capacity(header_len + buf.len() + tail.len());
    out.extend_from_slice(&block[..header_len]);
    out[20..28].fill(0);
    out[52..56].copy_from_slice(&(buf.len() as u32).to_le_bytes());
    out.extend_from_slice(&buf);
    out.extend_from_slice(tail);
    Ok(Some(out))
}

pub fn replace_strings(block: &[u8], map: &std::collections::HashMap<String, String>) -> Result<Option<Vec<u8>>> {
    if map.is_empty() || block.len() < 4 {
        return Ok(None);
    }
    if &block[..4] == b"VKV\x03" {
        return Err(Error::format(WHAT, "KeyValues 3 version 1 cannot have its string table rewritten"));
    }
    if &block[1..4] != b"3VK" {
        return Ok(None);
    }
    match block[0] {
        5 => replace_strings_var_v5(block, map),
        2..=4 => replace_strings_var_earlier(block, map),
        ver => Err(Error::format(WHAT, format!("KeyValues 3 version {ver} cannot have its string table rewritten"))),
    }
}

fn rewrite_c_strings(blob: &[u8], count: usize, map: &std::collections::HashMap<String, String>) -> Result<(bool, Vec<u8>, usize)> {
    let mut out = Vec::with_capacity(blob.len());
    let mut pos = 0usize;
    let mut changed = false;
    for _ in 0..count {
        let rel_end = memchr::memchr(0, &blob[pos..]).ok_or_else(|| Error::format(WHAT, "its values are cut short"))?;
        let end = pos + rel_end;
        let raw = &blob[pos..end];
        if let Ok(text) = std::str::from_utf8(raw)
            && let Some(replacement) = map.get(crate::resource::normal_cow(text).as_ref())
        {
            if replacement != text {
                changed = true;
            }
            out.extend_from_slice(replacement.as_bytes());
        } else {
            out.extend_from_slice(raw);
        }
        out.push(0);
        pos = end + 1;
    }
    Ok((changed, out, pos))
}

fn replace_strings_var_v5(block: &[u8], map: &std::collections::HashMap<String, String>) -> Result<Option<Vec<u8>>> {
    if block.len() < HEADER {
        return Err(Error::format(WHAT, "its values are cut short"));
    }
    let mut header = Header::default();
    for (index, number) in header.numbers.iter_mut().enumerate() {
        *number = u32_at(block, 20 + 4 * index)?;
    }
    let cut_short = || Error::format(WHAT, "its values are cut short");
    let compression = header.numbers[Header::COMPRESSION];
    if compression != UNPACKED && header.numbers[Header::BLOCKS] != 0 {
        return Err(Error::format(WHAT, "its compressed values carry trailing binary blocks"));
    }
    let (first, second, tail_start) = match compression {
        UNPACKED => {
            let first_end = HEADER.checked_add(header.get(Header::FIRST_SIZE)).ok_or_else(cut_short)?;
            let second_end = first_end.checked_add(header.get(Header::SECOND_SIZE)).ok_or_else(cut_short)?;
            let first = block.get(HEADER..first_end).ok_or_else(cut_short)?.to_vec();
            let second = block.get(first_end..second_end).ok_or_else(cut_short)?.to_vec();
            (first, second, second_end)
        }
        LZ4 => {
            let first_end = HEADER.checked_add(header.get(Header::FIRST_PACKED)).ok_or_else(cut_short)?;
            let second_end = first_end.checked_add(header.get(Header::SECOND_PACKED)).ok_or_else(cut_short)?;
            if second_end < block.len() {
                return Err(Error::format(WHAT, "its compressed values carry trailing binary data"));
            }
            let first = lz4::unpack(block.get(HEADER..first_end).ok_or_else(cut_short)?, header.get(Header::FIRST_SIZE))?;
            let second = lz4::unpack(block.get(first_end..second_end).ok_or_else(cut_short)?, header.get(Header::SECOND_SIZE))?;
            (first, second, second_end)
        }
        _ => return Err(Error::format(WHAT, "its values are compressed in a way this tool does not know")),
    };
    let string_bytes = header.get(Header::STRING_BYTES);
    let blob = checked_take(&first, 0, string_bytes, WHAT)?;
    let ints_at = checked_align(string_bytes, 4).ok_or_else(cut_short)?;
    let first_ints = header.get(Header::FIRST_INTS);
    if first_ints == 0 {
        return Err(Error::format(WHAT, "its first buffer is laid out in a way this tool does not know"));
    }
    let string_count = u32_at(&first, ints_at)? as usize;
    let side_ints_at = ints_at.checked_add(4).ok_or_else(cut_short)?;
    let side_ints_len = (first_ints - 1).checked_mul(4).ok_or_else(cut_short)?;
    let side_ints = checked_take(&first, side_ints_at, side_ints_len, WHAT)?;
    let after_ints = side_ints_at.checked_add(side_ints_len).ok_or_else(cut_short)?;
    let side_eights_count = header.get(Header::FIRST_EIGHTS);
    let side_eights_at = if side_eights_count > 0 {
        checked_align(after_ints, 8).ok_or_else(cut_short)?
    } else {
        after_ints
    };
    let side_eights_len = side_eights_count.checked_mul(8).ok_or_else(cut_short)?;
    let side_eights = checked_take(&first, side_eights_at, side_eights_len, WHAT)?;
    if side_eights_at.checked_add(side_eights_len) != Some(first.len()) {
        return Err(Error::format(WHAT, "its first buffer is not the size it says"));
    }

    let (changed, mut new_blob, consumed) = rewrite_c_strings(blob, string_count, map)?;
    if !changed {
        return Ok(None);
    }
    if consumed < blob.len() {
        new_blob.extend_from_slice(&blob[consumed..]);
    }
    let new_string_bytes = new_blob.len();
    let mut new_first = new_blob;
    new_first.resize(align(new_first.len(), 4), 0);
    new_first.extend_from_slice(&(string_count as u32).to_le_bytes());
    new_first.extend_from_slice(side_ints);
    if !side_eights.is_empty() {
        new_first.resize(align(new_first.len(), 8), 0);
        new_first.extend_from_slice(side_eights);
    }

    let too_big = |_| Error::format(WHAT, "it would be too big");
    let total = new_first.len().checked_add(second.len()).ok_or_else(|| Error::format(WHAT, "it would be too big"))?;
    header.numbers[Header::COMPRESSION] = UNPACKED;
    header.numbers[1] = 0;
    header.numbers[Header::STRING_BYTES] = u32::try_from(new_string_bytes).map_err(too_big)?;
    header.numbers[Header::FIRST_SIZE] = u32::try_from(new_first.len()).map_err(too_big)?;
    header.numbers[Header::FIRST_PACKED] = 0;
    header.numbers[Header::SECOND_SIZE] = u32::try_from(second.len()).map_err(too_big)?;
    header.numbers[Header::SECOND_PACKED] = 0;
    header.numbers[Header::TOTAL] = u32::try_from(total).map_err(too_big)?;
    header.numbers[Header::TOTAL_PACKED] = header.numbers[Header::TOTAL];

    let tail = &block[tail_start..];
    let mut out = Vec::with_capacity(HEADER + total + tail.len());
    out.extend_from_slice(&block[..20]);
    for number in header.numbers {
        out.extend_from_slice(&number.to_le_bytes());
    }
    out.extend_from_slice(&new_first);
    out.extend_from_slice(&second);
    out.extend_from_slice(tail);
    Ok(Some(out))
}

fn replace_strings_var_earlier(block: &[u8], map: &std::collections::HashMap<String, String>) -> Result<Option<Vec<u8>>> {
    let ver = block[0];
    let header_len = if ver >= 4 { 72 } else { 64 };
    if block.len() < header_len {
        return Err(Error::format(WHAT, "its values are cut short"));
    }
    let compression = u32_at(block, 20)?;
    let bytes_cnt = u32_at(block, 28)? as usize;
    let ints_cnt = u32_at(block, 32)? as usize;
    let eights_cnt = u32_at(block, 36)? as usize;
    let sk_len = u32_at(block, 40)? as usize;
    let size = u32_at(block, 48)? as usize;
    let packed = u32_at(block, 52)? as usize;
    let blocks_cnt = u32_at(block, 56)?;
    let twos = if ver >= 4 { u32_at(block, 64)? as usize } else { 0 };
    let payload_end = header_len.checked_add(packed).ok_or_else(|| Error::format(WHAT, "its values are cut short"))?;
    let payload = block.get(header_len..payload_end).ok_or_else(|| Error::format(WHAT, "its values are cut short"))?;
    if compression != UNPACKED && (blocks_cnt != 0 || payload_end < block.len()) {
        return Err(Error::format(WHAT, "its compressed values carry trailing binary blocks"));
    }
    let buf = match compression {
        UNPACKED => payload.to_vec(),
        LZ4 => lz4::unpack(payload, size)?,
        _ => return Err(Error::format(WHAT, "its values are compressed in a way this tool does not know")),
    };
    let cut_short = || Error::format(WHAT, "its values are cut short");
    let after_twos = if ver >= 4 && twos > 0 {
        checked_align(bytes_cnt, 2)
            .and_then(|start| twos.checked_mul(2).and_then(|len| start.checked_add(len)))
            .ok_or_else(cut_short)?
    } else {
        bytes_cnt
    };
    let ints_at = checked_align(after_twos, 4).ok_or_else(cut_short)?;
    let string_count = u32_at(&buf, ints_at)? as usize;
    let eights_at = ints_cnt
        .checked_mul(4)
        .and_then(|len| ints_at.checked_add(len))
        .and_then(|end| checked_align(end, 8))
        .ok_or_else(cut_short)?;
    let rest_at = eights_cnt
        .checked_mul(8)
        .and_then(|len| eights_at.checked_add(len))
        .ok_or_else(cut_short)?;
    let rest_end = rest_at.checked_add(sk_len).ok_or_else(cut_short)?;
    if rest_end > buf.len() {
        return Err(cut_short());
    }

    let (changed, new_strings, consumed) = rewrite_c_strings(&buf[rest_at..rest_end], string_count, map)?;
    if !changed {
        return Ok(None);
    }
    let kinds = &buf[rest_at + consumed..rest_end];
    let after_rest = &buf[rest_end..];
    let new_sk_len = new_strings.len().checked_add(kinds.len()).ok_or_else(|| Error::format(WHAT, "it would be too big"))?;
    let mut new_buf = Vec::with_capacity(rest_at + new_sk_len + after_rest.len());
    new_buf.extend_from_slice(&buf[..rest_at]);
    new_buf.extend_from_slice(&new_strings);
    new_buf.extend_from_slice(kinds);
    new_buf.extend_from_slice(after_rest);

    let too_big = |_| Error::format(WHAT, "it would be too big");
    let tail = &block[payload_end..];
    let mut out = Vec::with_capacity(header_len + new_buf.len() + tail.len());
    out.extend_from_slice(&block[..header_len]);
    out[20..28].fill(0);
    out[40..44].copy_from_slice(&u32::try_from(new_sk_len).map_err(too_big)?.to_le_bytes());
    let new_size = u32::try_from(new_buf.len()).map_err(too_big)?;
    out[48..52].copy_from_slice(&new_size.to_le_bytes());
    out[52..56].copy_from_slice(&new_size.to_le_bytes());
    out.extend_from_slice(&new_buf);
    out.extend_from_slice(tail);
    Ok(Some(out))
}

pub mod lz4 {
    use crate::error::{Error, Result};

    const WHAT: &str = "LZ4 data";
    const MAX_UNPACKED: usize = 256 * 1024 * 1024;

    pub fn unpack(src: &[u8], size: usize) -> Result<Vec<u8>> {
        let wrong = |detail: &str| Error::format(WHAT, detail);
        if size > MAX_UNPACKED {
            return Err(wrong("it claims to unpack to more than 256 MB"));
        }
        let mut out = Vec::with_capacity(size.min(64 * 1024 * 1024));
        let mut at = 0;
        let length = |at: &mut usize, mut len: usize| -> Result<usize> {
            if len == 15 {
                loop {
                    let byte = *src.get(*at).ok_or_else(|| wrong("it is cut short"))?;
                    *at += 1;
                    len = len.checked_add(usize::from(byte)).ok_or_else(|| wrong("it is bigger than it says"))?;
                    if byte != 255 {
                        break;
                    }
                }
            }
            Ok(len)
        };
        while at < src.len() {
            let token = src[at];
            at += 1;
            let literals = length(&mut at, usize::from(token >> 4))?;
            let end = at.checked_add(literals).ok_or_else(|| wrong("it is cut short"))?;
            let slice = src.get(at..end).ok_or_else(|| wrong("it is cut short"))?;
            if out.len().checked_add(literals).is_none_or(|total| total > size) {
                return Err(wrong("it is bigger than it says"));
            }
            out.extend_from_slice(slice);
            at = end;
            if at == src.len() {
                break;
            }
            let offset = usize::from(*src.get(at).ok_or_else(|| wrong("it is cut short"))?) | usize::from(*src.get(at + 1).ok_or_else(|| wrong("it is cut short"))?) << 8;
            at += 2;
            let len = length(&mut at, usize::from(token & 15))?.checked_add(4).ok_or_else(|| wrong("it is bigger than it says"))?;
            if offset == 0 || offset > out.len() {
                return Err(wrong("it refers to bytes before its start"));
            }
            if out.len().checked_add(len).is_none_or(|total| total > size) {
                return Err(wrong("it is bigger than it says"));
            }
            let from = out.len() - offset;
            if offset >= len {
                out.extend_from_within(from..from + len);
            } else {
                for index in 0..len {
                    out.push(out[from + index]);
                }
            }
        }
        if out.len() != size {
            return Err(wrong("it is not the size it says"));
        }
        Ok(out)
    }

    pub fn pack(src: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(src.len() + src.len() / 255 + 16);
        if src.len() < 15 {
            out.push((src.len() as u8) << 4);
        } else {
            out.push(0xF0);
            let mut rest = src.len() - 15;
            while rest >= 255 {
                out.push(255);
                rest -= 255;
            }
            out.push(rest as u8);
        }
        out.extend_from_slice(src);
        out
    }
}

pub mod earlier;

#[cfg(test)]
pub(crate) mod tests;
