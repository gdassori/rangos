//! A strict, bounded JSON reader for the signed metadata files (manifest, trust bundle).
//!
//! It reads the subset those files use and refuses the rest, so that two readers can never
//! disagree about what a signed file says:
//! - the input must be UTF-8, with no byte order mark;
//! - an object must not repeat a key;
//! - a number is a non-negative integer that fits 64 bits: no sign, fraction or exponent;
//! - nesting is limited to [`MAX_DEPTH`] and the number of values to [`MAX_NODES`];
//! - nothing but white space may follow the top-level value.
//!
//! Memory use is bounded by the input size (which the caller caps) and [`MAX_NODES`]; the
//! recursion by [`MAX_DEPTH`]. No input makes it panic.

/// Deepest nesting of arrays and objects accepted.
pub const MAX_DEPTH: usize = 16;
/// Most values (of any kind) accepted in one document.
pub const MAX_NODES: usize = 50_000;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(u64),
    Str(String),
    Arr(Vec<Value>),
    Obj(Vec<(String, Value)>),
}

struct Parser<'a> {
    b: &'a [u8],
    pos: usize,
    nodes: usize,
}

/// Parses one JSON document. The error text names the byte offset.
pub fn parse(input: &[u8]) -> Result<Value, String> {
    if let Err(e) = std::str::from_utf8(input) {
        return Err(format!("not UTF-8 at byte {}", e.valid_up_to()));
    }
    if input.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Err("starts with a byte order mark".into());
    }
    let mut p = Parser { b: input, pos: 0, nodes: 0 };
    let v = p.value(0)?;
    p.ws();
    if p.pos != p.b.len() {
        return Err(p.err("unexpected data after the document"));
    }
    Ok(v)
}

impl Parser<'_> {
    fn err(&self, what: &str) -> String {
        format!("{} at byte {}", what, self.pos)
    }

    fn peek(&self) -> Option<u8> {
        self.b.get(self.pos).copied()
    }

    fn ws(&mut self) {
        while let Some(b' ' | b'\t' | b'\n' | b'\r') = self.peek() {
            self.pos += 1;
        }
    }

    fn literal(&mut self, word: &str, v: Value) -> Result<Value, String> {
        if self.b[self.pos..].starts_with(word.as_bytes()) {
            self.pos += word.len();
            Ok(v)
        } else {
            Err(self.err("unexpected character"))
        }
    }

    fn value(&mut self, depth: usize) -> Result<Value, String> {
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            return Err(self.err("too many values"));
        }
        self.ws();
        match self.peek() {
            None => Err(self.err("unexpected end")),
            Some(b'{') => self.object(depth),
            Some(b'[') => self.array(depth),
            Some(b'"') => Ok(Value::Str(self.string()?)),
            Some(b't') => self.literal("true", Value::Bool(true)),
            Some(b'f') => self.literal("false", Value::Bool(false)),
            Some(b'n') => self.literal("null", Value::Null),
            Some(b'0'..=b'9') => self.integer(),
            Some(b'-') => Err(self.err("negative numbers are not allowed")),
            Some(_) => Err(self.err("unexpected character")),
        }
    }

    fn integer(&mut self) -> Result<Value, String> {
        let start = self.pos;
        let mut n: u64 = 0;
        while let Some(c @ b'0'..=b'9') = self.peek() {
            n = n
                .checked_mul(10)
                .and_then(|n| n.checked_add(u64::from(c - b'0')))
                .ok_or_else(|| self.err("number too large"))?;
            self.pos += 1;
        }
        if self.pos - start > 1 && self.b[start] == b'0' {
            self.pos = start;
            return Err(self.err("number with a leading zero"));
        }
        if let Some(b'.' | b'e' | b'E') = self.peek() {
            return Err(self.err("fractions and exponents are not allowed"));
        }
        Ok(Value::Int(n))
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let mut n = 0u32;
        for _ in 0..4 {
            let d = match self.peek() {
                Some(c @ b'0'..=b'9') => c - b'0',
                Some(c @ b'a'..=b'f') => c - b'a' + 10,
                Some(c @ b'A'..=b'F') => c - b'A' + 10,
                _ => return Err(self.err("bad \\u escape")),
            };
            n = n * 16 + u32::from(d);
            self.pos += 1;
        }
        Ok(n)
    }

    fn string(&mut self) -> Result<String, String> {
        self.pos += 1; // the opening quote
        let mut out: Vec<u8> = Vec::new();
        loop {
            let c = self.peek().ok_or_else(|| self.err("unterminated string"))?;
            self.pos += 1;
            match c {
                b'"' => break,
                b'\\' => {
                    let e = self.peek().ok_or_else(|| self.err("unterminated string"))?;
                    self.pos += 1;
                    match e {
                        b'"' | b'\\' | b'/' => out.push(e),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let mut cp = self.hex4()?;
                            if (0xD800..0xDC00).contains(&cp) {
                                if !self.b[self.pos..].starts_with(b"\\u") {
                                    return Err(self.err("lone surrogate in \\u escape"));
                                }
                                self.pos += 2;
                                let lo = self.hex4()?;
                                if !(0xDC00..0xE000).contains(&lo) {
                                    return Err(self.err("lone surrogate in \\u escape"));
                                }
                                cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                            }
                            let ch = char::from_u32(cp)
                                .ok_or_else(|| self.err("lone surrogate in \\u escape"))?;
                            let mut buf = [0u8; 4];
                            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                        }
                        _ => {
                            self.pos -= 1;
                            return Err(self.err("bad escape"));
                        }
                    }
                }
                0..=0x1F => {
                    self.pos -= 1;
                    return Err(self.err("control character in a string"));
                }
                _ => out.push(c),
            }
        }
        // The input is UTF-8 and a quote, a backslash and a control character are all single
        // bytes, so the copied runs and the encoded escapes are UTF-8 as well.
        String::from_utf8(out).map_err(|_| self.err("string is not UTF-8"))
    }

    fn array(&mut self, depth: usize) -> Result<Value, String> {
        if depth >= MAX_DEPTH {
            return Err(self.err("nested too deep"));
        }
        self.pos += 1;
        let mut items = Vec::new();
        self.ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Value::Arr(items));
        }
        loop {
            items.push(self.value(depth + 1)?);
            self.ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Value::Arr(items));
                }
                _ => return Err(self.err("expected ',' or ']'")),
            }
        }
    }

    fn object(&mut self, depth: usize) -> Result<Value, String> {
        if depth >= MAX_DEPTH {
            return Err(self.err("nested too deep"));
        }
        self.pos += 1;
        let mut items: Vec<(String, Value)> = Vec::new();
        self.ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Value::Obj(items));
        }
        loop {
            self.ws();
            if self.peek() != Some(b'"') {
                return Err(self.err("expected a key"));
            }
            let key = self.string()?;
            self.ws();
            if self.peek() != Some(b':') {
                return Err(self.err("expected ':'"));
            }
            self.pos += 1;
            let v = self.value(depth + 1)?;
            items.push((key, v));
            self.ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    break;
                }
                _ => return Err(self.err("expected ',' or '}'")),
            }
        }
        let mut keys: Vec<&str> = items.iter().map(|(k, _)| k.as_str()).collect();
        keys.sort_unstable();
        if let Some(w) = keys.windows(2).find(|w| w[0] == w[1]) {
            return Err(format!("duplicate key \"{}\"", w[0].escape_default()));
        }
        Ok(Value::Obj(items))
    }
}

/// The members of one object, with the typed lookups the format readers need. `what` names
/// the object in error messages ("manifest", "variants[0].iso").
pub struct Fields<'a> {
    pub what: String,
    items: &'a [(String, Value)],
}

impl Value {
    pub fn fields(&self, what: &str) -> Result<Fields<'_>, String> {
        match self {
            Value::Obj(items) => Ok(Fields { what: what.to_string(), items }),
            _ => Err(format!("{what}: not an object")),
        }
    }
}

impl<'a> Fields<'a> {
    pub fn get(&self, key: &str) -> Option<&'a Value> {
        self.items.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    fn need(&self, key: &str) -> Result<&'a Value, String> {
        self.get(key).ok_or_else(|| format!("{}: no \"{key}\"", self.what))
    }

    pub fn int(&self, key: &str) -> Result<u64, String> {
        match self.need(key)? {
            Value::Int(n) => Ok(*n),
            _ => Err(format!("{}: \"{key}\" is not a non-negative integer", self.what)),
        }
    }

    pub fn opt_int(&self, key: &str) -> Result<Option<u64>, String> {
        if self.get(key).is_some() { self.int(key).map(Some) } else { Ok(None) }
    }

    pub fn str(&self, key: &str) -> Result<&'a str, String> {
        match self.need(key)? {
            Value::Str(s) => Ok(s),
            _ => Err(format!("{}: \"{key}\" is not a string", self.what)),
        }
    }

    pub fn opt_str(&self, key: &str) -> Result<Option<&'a str>, String> {
        if self.get(key).is_some() { self.str(key).map(Some) } else { Ok(None) }
    }

    /// The array `key`, with at most `max` items. A missing key is an error.
    pub fn arr(&self, key: &str, max: usize) -> Result<&'a [Value], String> {
        match self.need(key)? {
            Value::Arr(a) if a.len() <= max => Ok(a),
            Value::Arr(_) => Err(format!("{}: \"{key}\" has more than {max} items", self.what)),
            _ => Err(format!("{}: \"{key}\" is not an array", self.what)),
        }
    }

    /// As [`Fields::arr`], but a missing key is an empty array.
    pub fn opt_arr(&self, key: &str, max: usize) -> Result<&'a [Value], String> {
        if self.get(key).is_some() { self.arr(key, max) } else { Ok(&[]) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_subset() {
        let v = parse(br#" {"a": 1, "b": [true, false, null, "x\n\u00e9\ud83d\ude00"], "c": {}} "#).unwrap();
        let f = v.fields("doc").unwrap();
        assert_eq!(f.int("a"), Ok(1));
        assert_eq!(f.arr("b", 4).unwrap()[3], Value::Str("x\n\u{e9}\u{1F600}".into()));
        assert!(f.arr("b", 3).is_err());
        assert_eq!(f.opt_int("zz"), Ok(None));
        assert_eq!(parse(b"18446744073709551615"), Ok(Value::Int(u64::MAX)));
    }

    #[test]
    fn refuses_what_is_outside_the_subset() {
        for (bad, why) in [
            (&br#"{"a":1,"a":2}"#[..], "duplicate key"),
            (b"{\"a\":1,\"\\u0061\":2}", "duplicate key"),
            (b"-1", "negative"),
            (b"1.5", "fractions"),
            (b"1e3", "fractions"),
            (b"01", "leading zero"),
            (b"18446744073709551616", "too large"),
            (b"\"\\ud800\"", "surrogate"),
            (b"\"\\udc00\"", "surrogate"),
            (b"\"a\tb\"", "control character"),
            (b"\"abc", "unterminated"),
            (b"[1,]", "unexpected character"),
            (b"[1 2]", "expected ','"),
            (b"{\"a\" 1}", "expected ':'"),
            (b"{1:2}", "expected a key"),
            (b"1 2", "after the document"),
            (b"", "unexpected end"),
            (b"\xEF\xBB\xBF1", "byte order mark"),
            (b"\"\xff\"", "not UTF-8"),
            (b"nul", "unexpected character"),
        ] {
            let e = parse(bad).expect_err(why);
            assert!(e.contains(why), "{:?}: {e}", String::from_utf8_lossy(bad));
        }
    }

    #[test]
    fn depth_and_size_are_bounded() {
        let deep = "[".repeat(MAX_DEPTH + 1) + &"]".repeat(MAX_DEPTH + 1);
        assert!(parse(deep.as_bytes()).unwrap_err().contains("too deep"));
        let ok = "[".repeat(MAX_DEPTH) + &"]".repeat(MAX_DEPTH);
        assert!(parse(ok.as_bytes()).is_ok());
        // A megabyte of '[' must fail on the depth, not overflow the stack.
        assert!(parse("[".repeat(1 << 20).as_bytes()).is_err());
        let wide = format!("[{}0]", "0,".repeat(MAX_NODES));
        assert!(parse(wide.as_bytes()).unwrap_err().contains("too many values"));
    }
}
