use std::fmt;

use memchr::{memchr, memchr2, memchr3};

use crate::error::{Error, Result};

const BOM: &[u8] = &[0xEF, 0xBB, 0xBF];

#[derive(Clone, Copy)]
pub struct Block<'a> {
    src: &'a [u8],
    start: usize,
    end: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct Pair<'a> {
    pub key: &'a [u8],
    pub value: Value<'a>,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Copy, Debug)]
pub enum Value<'a> {
    Str(&'a [u8]),
    Block(Block<'a>),
}

impl<'a> Value<'a> {
    pub fn as_str(self) -> Option<&'a [u8]> {
        match self {
            Value::Str(s) => Some(s),
            Value::Block(_) => None,
        }
    }

    pub fn as_block(self) -> Option<Block<'a>> {
        match self {
            Value::Str(_) => None,
            Value::Block(b) => Some(b),
        }
    }
}

impl<'a> Block<'a> {
    pub fn document(src: &'a [u8]) -> Block<'a> {
        let start = if src.starts_with(BOM) { BOM.len() } else { 0 };
        Block {
            src,
            start,
            end: src.len(),
        }
    }

    pub fn pairs(&self) -> Pairs<'a> {
        Pairs {
            src: self.src,
            pos: self.start,
            end: self.end,
        }
    }

    pub fn get(&self, key: &str) -> Option<Value<'a>> {
        self.pairs()
            .find(|p| p.key.eq_ignore_ascii_case(key.as_bytes()))
            .map(|p| p.value)
    }

    pub fn str(&self, key: &str) -> Option<&'a [u8]> {
        self.get(key).and_then(Value::as_str)
    }

    pub fn block(&self, key: &str) -> Option<Block<'a>> {
        self.get(key).and_then(Value::as_block)
    }

    pub fn for_each_string(&self, visit: &mut impl FnMut(&'a [u8], &'a [u8])) {
        for pair in self.pairs() {
            match pair.value {
                Value::Str(value) => visit(pair.key, value),
                Value::Block(inner) => inner.for_each_string(visit),
            }
        }
    }

    pub fn start(&self) -> usize {
        self.start
    }

    pub fn end(&self) -> usize {
        self.end
    }
}

impl fmt::Debug for Block<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Block({}..{})", self.start, self.end)
    }
}

pub struct Pairs<'a> {
    src: &'a [u8],
    pos: usize,
    end: usize,
}

impl<'a> Iterator for Pairs<'a> {
    type Item = Pair<'a>;

    fn next(&mut self) -> Option<Pair<'a>> {
        let (src, end) = (self.src, self.end);
        let start = skip_trivia(src, self.pos, end);
        if start >= end {
            return None;
        }
        let (key, after_key) = read_string(src, start, end)?;
        let value_at = skip_trivia(src, after_key, end);
        if value_at >= end {
            return None;
        }
        if src[value_at] == b'{' {
            let close = find_block_end(src, value_at + 1, end)?;
            self.pos = close + 1;
            Some(Pair {
                key,
                value: Value::Block(Block {
                    src,
                    start: value_at + 1,
                    end: close,
                }),
                start,
                end: close + 1,
            })
        } else {
            let (value, after_value) = read_string(src, value_at, end)?;
            self.pos = after_value;
            Some(Pair {
                key,
                value: Value::Str(value),
                start,
                end: after_value,
            })
        }
    }
}

pub fn validate(src: &[u8], what: &str) -> Result<()> {
    let end = src.len();
    let mut pos = if src.starts_with(BOM) { BOM.len() } else { 0 };
    let mut depth = 0usize;
    loop {
        pos = skip_trivia(src, pos, end);
        if pos >= end {
            break;
        }
        match src[pos] {
            b'{' => {
                depth += 1;
                pos += 1;
            }
            b'}' => {
                if depth == 0 {
                    return Err(Error::format(
                        what,
                        format!("closing brace without an opening brace at byte {pos}"),
                    ));
                }
                depth -= 1;
                pos += 1;
            }
            b'"' => {
                pos = skip_quoted(src, pos, end).ok_or_else(|| {
                    Error::format(what, format!("text in quotes never ends, from byte {pos}"))
                })?;
            }
            _ => pos = skip_bare(src, pos, end),
        }
    }
    if depth != 0 {
        return Err(Error::format(
            what,
            format!("{depth} opening brace(s) are never closed"),
        ));
    }
    Ok(())
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum CursorVal<'a> {
    Str(&'a [u8]),
    Block,
}

pub(crate) struct Cursor<'a> {
    src: &'a [u8],
    pos: usize,
    what: &'a str,
    depth: usize,
}

impl<'a> Cursor<'a> {
    pub fn new(src: &'a [u8], what: &'a str) -> Self {
        let pos = if src.starts_with(BOM) { BOM.len() } else { 0 };
        Self { src, pos, what, depth: 0 }
    }

    pub fn read_document(
        &mut self,
        mut on_entry: impl FnMut(&mut Self, &'a [u8], CursorVal<'a>) -> Result<()>,
    ) -> Result<()> {
        while let Some((key, val)) = self.next_in_block()? {
            let before_depth = self.depth;
            on_entry(self, key, val)?;
            if self.depth == before_depth && matches!(val, CursorVal::Block) {
                self.skip_block()?;
            }
        }
        debug_assert_eq!(self.depth, 0);
        Ok(())
    }

    pub fn read_block(
        &mut self,
        mut on_entry: impl FnMut(&mut Self, &'a [u8], CursorVal<'a>) -> Result<()>,
    ) -> Result<Block<'a>> {
        let start = self.pos;
        let target_depth = self.depth;
        while let Some((key, val)) = self.next_in_block()? {
            let before_depth = self.depth;
            on_entry(self, key, val)?;
            if self.depth == before_depth && matches!(val, CursorVal::Block) {
                self.skip_block()?;
            }
        }
        debug_assert_eq!(self.depth + 1, target_depth);
        Ok(Block { src: self.src, start, end: self.pos - 1 })
    }

    pub fn skip_block(&mut self) -> Result<Block<'a>> {
        let start = self.pos;
        let close = self.scan_to_block_end(start)?;
        self.pos = close + 1;
        self.depth -= 1;
        Ok(Block { src: self.src, start, end: close })
    }

    fn next_in_block(&mut self) -> Result<Option<(&'a [u8], CursorVal<'a>)>> {
        let (src, end) = (self.src, self.src.len());
        loop {
            let start = skip_trivia(src, self.pos, end);
            if start >= end {
                self.pos = end;
                if self.depth != 0 {
                    return Err(Error::format(
                        self.what,
                        format!("{} opening brace(s) are never closed", self.depth),
                    ));
                }
                return Ok(None);
            }
            match src[start] {
                b'}' => {
                    if self.depth == 0 {
                        return Err(Error::format(
                            self.what,
                            format!("closing brace without an opening brace at byte {start}"),
                        ));
                    }
                    self.pos = start + 1;
                    self.depth -= 1;
                    return Ok(None);
                }
                b'{' => {
                    self.pos = start + 1;
                    self.depth += 1;
                    self.skip_block()?;
                    if self.depth == 0 {
                        validate(src, self.what)?;
                        self.pos = end;
                    } else {
                        self.skip_block()?;
                    }
                    return Ok(None);
                }
                _ => {}
            }
            let (key, after_key) = self.read_string_checked(start)?;
            let value_at = skip_trivia(src, after_key, end);
            if value_at >= end || src[value_at] == b'}' {
                self.pos = value_at;
                continue;
            }
            match src[value_at] {
                b'{' => {
                    self.pos = value_at + 1;
                    self.depth += 1;
                    return Ok(Some((key, CursorVal::Block)));
                }
                _ => {
                    let (value, after_value) = self.read_string_checked(value_at)?;
                    self.pos = after_value;
                    return Ok(Some((key, CursorVal::Str(value))));
                }
            }
        }
    }

    fn read_string_checked(&self, pos: usize) -> Result<(&'a [u8], usize)> {
        let (src, end) = (self.src, self.src.len());
        if src[pos] == b'"' {
            let after = skip_quoted(src, pos, end).ok_or_else(|| {
                Error::format(self.what, format!("text in quotes never ends, from byte {pos}"))
            })?;
            Ok((&src[pos + 1..after - 1], after))
        } else {
            let after = skip_bare(src, pos, end);
            Ok((&src[pos..after], after))
        }
    }

    fn scan_to_block_end(&self, mut pos: usize) -> Result<usize> {
        let (src, end) = (self.src, self.src.len());
        let mut nested = 1usize;
        while pos < end {
            let Some(rel) = memchr3(b'"', b'{', b'}', &src[pos..end]) else {
                break;
            };
            let i = pos + rel;
            if i - pos >= 2 && let Some(comment) = find_comment(src, pos, i) {
                let line = pos + comment;
                match memchr(b'\n', &src[line..end]) {
                    Some(nl) => {
                        pos = line + nl + 1;
                        continue;
                    }
                    None => break,
                }
            }
            match src[i] {
                b'"' => {
                    pos = skip_quoted(src, i, end).ok_or_else(|| {
                        Error::format(self.what, format!("text in quotes never ends, from byte {i}"))
                    })?;
                }
                b'{' => {
                    nested += 1;
                    pos = i + 1;
                }
                _ => {
                    nested -= 1;
                    if nested == 0 {
                        return Ok(i);
                    }
                    pos = i + 1;
                }
            }
        }
        Err(Error::format(
            self.what,
            format!("{} opening brace(s) are never closed", self.depth - 1 + nested),
        ))
    }
}

pub fn unescape(raw: &[u8]) -> String {
    let mut out = String::new();
    unescape_into(&mut out, raw);
    out
}

pub(crate) fn unescape_into(out: &mut String, raw: &[u8]) {
    let text = String::from_utf8_lossy(raw);
    if !text.contains('\\') {
        out.push_str(&text);
        return;
    }
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
}

pub(crate) fn escape_into(out: &mut String, text: &str) {
    for ch in text.chars() {
        if ch == '\\' || ch == '"' {
            out.push('\\');
        }
        out.push(ch);
    }
}

fn skip_trivia(src: &[u8], mut pos: usize, end: usize) -> usize {
    while pos < end {
        let b = src[pos];
        if b <= b' ' {
            pos += 1;
        } else if b == b'/' && pos + 1 < end && src[pos + 1] == b'/' {
            pos = match memchr(b'\n', &src[pos..end]) {
                Some(i) => pos + i + 1,
                None => end,
            };
        } else {
            break;
        }
    }
    pos
}

fn skip_quoted(src: &[u8], open: usize, end: usize) -> Option<usize> {
    let mut pos = open + 1;
    while pos < end {
        let i = pos + memchr2(b'"', b'\\', &src[pos..end])?;
        if src[i] == b'"' {
            return Some(i + 1);
        }
        pos = i + 2;
    }
    None
}

fn skip_bare(src: &[u8], mut pos: usize, end: usize) -> usize {
    while pos < end && !matches!(src[pos], 0..=b' ' | b'{' | b'}' | b'"') {
        pos += 1;
    }
    pos
}

fn read_string(src: &[u8], pos: usize, end: usize) -> Option<(&[u8], usize)> {
    match src[pos] {
        b'{' | b'}' => None,
        b'"' => {
            let after = skip_quoted(src, pos, end)?;
            Some((&src[pos + 1..after - 1], after))
        }
        _ => {
            let after = skip_bare(src, pos, end);
            Some((&src[pos..after], after))
        }
    }
}

fn find_block_end(src: &[u8], mut pos: usize, end: usize) -> Option<usize> {
    let mut depth = 1usize;
    while pos < end {
        let i = pos + memchr3(b'"', b'{', b'}', &src[pos..end])?;
        if i - pos >= 2 && let Some(comment) = find_comment(src, pos, i) {
            let line = pos + comment;
            pos = line + memchr(b'\n', &src[line..end])? + 1;
            continue;
        }
        match src[i] {
            b'"' => pos = skip_quoted(src, i, end)?,
            b'{' => {
                depth += 1;
                pos = i + 1;
            }
            _ => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
                pos = i + 1;
            }
        }
    }
    None
}

fn find_comment(src: &[u8], start: usize, end: usize) -> Option<usize> {
    let region = &src[start..end];
    let mut from = 0;
    while let Some(i) = memchr(b'/', &region[from..]) {
        let at = from + i;
        if region.get(at + 1) == Some(&b'/') {
            let abs = start + at;
            if abs == 0 || matches!(src[abs - 1], 0..=b' ' | b'{' | b'}' | b'"') {
                return Some(at);
            }
        }
        from = at + 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(bytes: &[u8]) -> &str {
        std::str::from_utf8(bytes).unwrap()
    }

    const SAMPLE: &str = "\"root\"\r\n{\r\n\t\"a\"\t\t\"1\"\r\n\t\"b\"\r\n\t{\r\n\t\t\"x\"\t\"{not a brace}\"\r\n\t\t// } \" a comment with a brace and a quote\r\n\t\t\"y\"\t\"quote \\\" inside\"\r\n\t}\r\n\tbare\tword // trailing comment\r\n\t\"A\"\t\"second a\"\r\n}\r\n";

    #[test]
    fn reads_pairs_at_one_level_only() {
        let doc = Block::document(SAMPLE.as_bytes());
        let root = doc.block("root").unwrap();
        let keys: Vec<&str> = root.pairs().map(|p| text(p.key)).collect();
        assert_eq!(keys, ["a", "b", "bare", "A"]);

        let b = root.block("b").unwrap();
        let inner: Vec<(&str, &str)> = b
            .pairs()
            .map(|p| (text(p.key), text(p.value.as_str().unwrap())))
            .collect();
        assert_eq!(inner, [("x", "{not a brace}"), ("y", "quote \\\" inside")]);
    }

    #[test]
    fn keys_ignore_case_and_first_match_wins() {
        let root = Block::document(SAMPLE.as_bytes()).block("ROOT").unwrap();
        assert_eq!(text(root.str("A").unwrap()), "1");
        assert_eq!(text(root.str("bare").unwrap()), "word");
        assert!(root.str("b").is_none());
        assert!(root.block("a").is_none());
        assert!(root.get("missing").is_none());
    }

    #[test]
    fn pair_and_block_offsets_point_at_the_source_text() {
        let src = SAMPLE.as_bytes();
        let root = Block::document(src).block("root").unwrap();
        let a = root.pairs().next().unwrap();
        assert_eq!(text(&src[a.start..a.end]), "\"a\"\t\t\"1\"");

        let b = root.pairs().nth(1).unwrap();
        let whole = text(&src[b.start..b.end]);
        assert!(whole.starts_with("\"b\"\r\n\t{"));
        assert!(whole.ends_with('}'));
        let block = b.value.as_block().unwrap();
        assert_eq!(src[block.start() - 1], b'{');
        assert_eq!(src[block.end()], b'}');
    }

    #[test]
    fn visits_strings_at_every_depth() {
        let root = Block::document(SAMPLE.as_bytes()).block("root").unwrap();
        let mut seen = Vec::new();
        root.for_each_string(&mut |key, value| seen.push((text(key), text(value))));
        assert_eq!(
            seen,
            [("a", "1"), ("x", "{not a brace}"), ("y", "quote \\\" inside"), ("bare", "word"), ("A", "second a")]
        );
    }

    #[test]
    fn skips_byte_order_mark() {
        let mut src = BOM.to_vec();
        src.extend_from_slice(b"\"k\" \"v\"");
        assert_eq!(Block::document(&src).str("k").unwrap(), b"v");
        validate(&src, "test").unwrap();
    }

    #[test]
    fn validate_accepts_good_and_rejects_broken_text() {
        validate(SAMPLE.as_bytes(), "test").unwrap();
        validate(b"", "test").unwrap();
        assert!(validate(b"\"a\" { \"b\" \"c\" ", "test").is_err());
        assert!(validate(b"\"a\" { } }", "test").is_err());
        assert!(validate(b"\"a\" \"never ends", "test").is_err());
    }

    #[test]
    fn broken_text_stops_iteration_instead_of_panicking() {
        for src in [
            &b"\"a\" {"[..],
            b"\"a\"",
            b"\"a\" \"b",
            b"{",
            b"}",
            b"\"a\" { \"b\" \"\\",
            b"\"",
        ] {
            let _ = Block::document(src).pairs().count();
        }
    }

    #[test]
    fn unescape_resolves_backslashes() {
        assert_eq!(unescape(b"C:\\\\Program Files\\\\Steam"), "C:\\Program Files\\Steam");
        assert_eq!(unescape(b"say \\\"hi\\\"\\n"), "say \"hi\"\n");
        assert_eq!(unescape(b"plain"), "plain");
    }

    #[test]
    fn slashes_inside_bare_tokens_do_not_hide_closing_braces() {
        let src = b"\"root\" { \"a\" { url http://example.com/path } \"b\" \"ok\" }";
        validate(src, "test").unwrap();
        let root = Block::document(src).block("root").unwrap();
        assert_eq!(root.block("a").unwrap().str("url").unwrap(), b"http://example.com/path");
        assert_eq!(root.str("b").unwrap(), b"ok");
    }

    #[test]
    fn single_pass_cursor_matches_block_spans_and_rejects_broken_text() {
        let src = SAMPLE.as_bytes();
        let mut cursor = Cursor::new(src, "test");
        let mut root_span = None;
        let mut b_span = None;
        let mut seen = Vec::new();
        cursor
            .read_document(|c, key, val| {
                if key == b"root" && matches!(val, CursorVal::Block) {
                    let span = c.read_block(|c, k, v| {
                        match v {
                            CursorVal::Str(s) => seen.push((text(k).to_string(), text(s).to_string())),
                            CursorVal::Block => {
                                let inner = c.skip_block()?;
                                if k == b"b" {
                                    b_span = Some(inner);
                                }
                            }
                        }
                        Ok(())
                    })?;
                    root_span = Some(span);
                }
                Ok(())
            })
            .unwrap();
        let doc = Block::document(src);
        let expected_root = doc.block("root").unwrap();
        let expected_b = expected_root.block("b").unwrap();
        assert_eq!((root_span.unwrap().start(), root_span.unwrap().end()), (expected_root.start(), expected_root.end()));
        assert_eq!((b_span.unwrap().start(), b_span.unwrap().end()), (expected_b.start(), expected_b.end()));
        assert_eq!(seen, [("a".into(), "1".into()), ("bare".into(), "word".into()), ("A".into(), "second a".into())]);

        for bad in [
            &b"\"a\" { \"b\" \"c\" "[..],
            b"\"a\" { } }",
            b"\"a\" \"never ends",
            b"\"a\" { \"b\" \"unterminated }",
        ] {
            let mut c = Cursor::new(bad, "test");
            assert!(c.read_document(|_, _, _| Ok(())).is_err(), "{bad:?}");
        }
    }

    fn read_all(src: &[u8]) -> (Vec<String>, std::result::Result<(), String>) {
        fn visit<'a>(c: &mut Cursor<'a>, key: &'a [u8], val: CursorVal<'a>, seen: &mut Vec<String>) -> Result<()> {
            let value = match val {
                CursorVal::Str(value) => value,
                CursorVal::Block => {
                    let block = c.read_block(|c, k, v| visit(c, k, v, seen))?;
                    &block.src[block.start - 1..=block.end]
                }
            };
            seen.push(format!("{}={}", text(key), text(value)));
            Ok(())
        }
        let mut seen = Vec::new();
        let read = Cursor::new(src, "test").read_document(|c, k, v| visit(c, k, v, &mut seen));
        (seen, read.map_err(|e| e.to_string()))
    }

    #[test]
    fn a_block_without_a_key_at_the_top_ends_the_pairs_and_the_rest_is_still_checked() {
        let good = "a 1 { x { y \"}\" } // }\n } b 2 c { d 3 }";
        assert_eq!(read_all(good.as_bytes()), (vec!["a=1".to_string()], Ok(())));
        assert_eq!(Block::document(good.as_bytes()).pairs().count(), 1);
        assert_eq!(read_all("{}".repeat(100_000).as_bytes()), (vec![], Ok(())));
        let mut cursor = Cursor::new(good.as_bytes(), "test");
        let mut pairs = 0;
        for _ in 0..2 {
            cursor.read_document(|_, _, _| { pairs += 1; Ok(()) }).unwrap();
        }
        assert_eq!(pairs, 1, "asked again, the cursor is at the end");

        for (bad, why) in [
            ("a 1 { x ", "1 opening brace(s) are never closed"),
            ("a 1 { x { } ", "1 opening brace(s) are never closed"),
            ("a 1 { \"x }", "text in quotes never ends, from byte 6"),
            ("a 1 { } }", "closing brace without an opening brace at byte 8"),
            ("a 1 { } b { } }", "closing brace without an opening brace at byte 14"),
            ("a 1 { } b { c { ", "2 opening brace(s) are never closed"),
            ("a 1 { } b \"2", "text in quotes never ends, from byte 10"),
        ] {
            let (seen, read) = read_all(bad.as_bytes());
            let error = read.unwrap_err();
            assert_eq!(seen, ["a=1"], "{bad}");
            assert!(error.contains(why), "{bad}: {error}");
            assert_eq!(error, validate(bad.as_bytes(), "test").unwrap_err().to_string(), "{bad}");
        }
    }

    #[test]
    fn a_block_without_a_key_inside_another_ends_the_pairs_of_that_one_alone() {
        let good = "r { a 1 deep { b 2 { x 3 } c { d \"}\" } // }\n } e 4 { } f 5 } after 6";
        let deep = "{ b 2 { x 3 } c { d \"}\" } // }\n }";
        let all = ["a=1", "b=2", &format!("deep={deep}"), "e=4", &format!("r={}", &good[2..good.len() - 8]), "after=6"];
        assert_eq!(read_all(good.as_bytes()), (all.map(str::to_string).to_vec(), Ok(())));
        assert_eq!(Block::document(good.as_bytes()).block("r").unwrap().pairs().count(), 3);

        for (bad, why) in [
            ("r { a 1 { x ", "2 opening brace(s) are never closed"),
            ("r { a 1 { x } ", "1 opening brace(s) are never closed"),
            ("r { a 1 { x } b { c { ", "3 opening brace(s) are never closed"),
            ("r { a 1 { x } \"b } ", "text in quotes never ends, from byte 14"),
            ("r { a 1 { \"x } } ", "text in quotes never ends, from byte 10"),
        ] {
            let (seen, read) = read_all(bad.as_bytes());
            let error = read.unwrap_err();
            assert_eq!(seen, ["a=1"], "{bad}");
            assert!(error.contains(why), "{bad}: {error}");
            assert_eq!(error, validate(bad.as_bytes(), "test").unwrap_err().to_string(), "{bad}");
        }
    }
}
