//! Source stages: turn the captured stdout of a command into rows (views-spec, "Sources
//! and stages"). Executed here, on the captured text; never by a shell.
use crate::ast::Stage;

/// The result of a source: named columns and one value per column in every row.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rows {
    pub cols: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

/// Apply the stages of a source to its stdout. The order of the stages on the line does
/// not matter: `json` or lines first, then `skip`, then `sep`/`cols`.
pub fn apply(stages: &[Stage], out: &str) -> Result<Rows, String> {
    let (mut json, mut skip, mut sep, mut cols) = (false, 0, None, None);
    for s in stages {
        match s {
            Stage::Lines => {}
            Stage::Json => json = true,
            Stage::Skip(n) => skip = *n,
            Stage::Sep(c) => sep = Some(c.clone()),
            Stage::Cols(c) => cols = Some(c.clone()),
        }
    }
    if json {
        return from_json(out, skip, cols);
    }
    let lines = out.lines().skip(skip);
    let Some(cols) = cols else {
        return Ok(Rows { cols: vec!["line".into()], rows: lines.map(|l| vec![l.to_string()]).collect() });
    };
    let n = cols.len();
    let rows = lines
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let mut f: Vec<String> = match &sep {
                // `sep ws`: runs of whitespace; the last column keeps the rest of the line.
                Some(None) => split_ws(l, n),
                Some(Some(c)) if !c.is_empty() => l.splitn(n, c.as_str()).map(String::from).collect(),
                _ => l.splitn(n, '\t').map(String::from).collect(),
            };
            f.resize(n, String::new());
            f
        })
        .collect();
    Ok(Rows { cols, rows })
}

fn split_ws(l: &str, n: usize) -> Vec<String> {
    let mut out = vec![];
    let mut rest = l.trim_start();
    while !rest.is_empty() && out.len() + 1 < n {
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        out.push(rest[..end].to_string());
        rest = rest[end..].trim_start();
    }
    if !rest.is_empty() {
        out.push(rest.trim_end().to_string());
    }
    out
}

fn from_json(out: &str, skip: usize, cols: Option<Vec<String>>) -> Result<Rows, String> {
    let objs = match json::parse(out)? {
        json::J::Arr(a) => a,
        o @ json::J::Obj(_) => vec![o],
        _ => return Err("json: expected an array of objects or one object".into()),
    };
    let mut maps = vec![];
    for o in objs.into_iter().skip(skip) {
        match o {
            json::J::Obj(m) => maps.push(m),
            _ => return Err("json: expected an array of objects or one object".into()),
        }
    }
    let cols = cols.unwrap_or_else(|| {
        let mut keys: Vec<String> = vec![];
        for (k, _) in maps.iter().flatten() {
            if !keys.contains(k) {
                keys.push(k.clone());
            }
        }
        keys
    });
    let rows = maps
        .iter()
        .map(|m| {
            cols.iter()
                .map(|c| m.iter().find(|(k, _)| k == c).map(|(_, v)| v.text()).unwrap_or_default())
                .collect()
        })
        .collect();
    Ok(Rows { cols, rows })
}

/// A small JSON reader (RFC 8259), enough for the `json` stage: no dependency, bounded depth.
mod json {
    #[derive(Debug, Clone, PartialEq)]
    pub enum J {
        Null,
        Bool(bool),
        Num(String),
        Str(String),
        Arr(Vec<J>),
        Obj(Vec<(String, J)>),
    }

    impl J {
        /// The value as a field: a string as it is, `null` empty, the rest as compact JSON.
        pub fn text(&self) -> String {
            match self {
                J::Str(s) => s.clone(),
                J::Null => String::new(),
                o => o.compact(),
            }
        }
        fn compact(&self) -> String {
            match self {
                J::Null => "null".into(),
                J::Bool(b) => b.to_string(),
                J::Num(n) => n.clone(),
                J::Str(s) => quote(s),
                J::Arr(a) => format!("[{}]", a.iter().map(J::compact).collect::<Vec<_>>().join(",")),
                J::Obj(o) => {
                    let f: Vec<String> =
                        o.iter().map(|(k, v)| format!("{}:{}", quote(k), v.compact())).collect();
                    format!("{{{}}}", f.join(","))
                }
            }
        }
    }

    fn quote(s: &str) -> String {
        let mut out = String::from("\"");
        for c in s.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\t' => out.push_str("\\t"),
                '\r' => out.push_str("\\r"),
                c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
                c => out.push(c),
            }
        }
        out.push('"');
        out
    }

    const MAX_DEPTH: usize = 64;

    struct P<'a> {
        s: &'a [u8],
        i: usize,
    }

    pub fn parse(src: &str) -> Result<J, String> {
        let mut p = P { s: src.as_bytes(), i: 0 };
        let v = p.value(0)?;
        p.ws();
        if p.i != p.s.len() {
            return Err(p.err("trailing data"));
        }
        Ok(v)
    }

    impl P<'_> {
        fn err(&self, what: &str) -> String {
            format!("json: {what} at byte {}", self.i)
        }
        fn ws(&mut self) {
            while matches!(self.s.get(self.i), Some(b' ' | b'\t' | b'\n' | b'\r')) {
                self.i += 1;
            }
        }
        fn eat(&mut self, lit: &str) -> bool {
            let ok = self.s[self.i..].starts_with(lit.as_bytes());
            if ok {
                self.i += lit.len();
            }
            ok
        }
        fn value(&mut self, depth: usize) -> Result<J, String> {
            if depth > MAX_DEPTH {
                return Err(self.err("nested too deep"));
            }
            self.ws();
            match self.s.get(self.i) {
                Some(b'{') => {
                    self.i += 1;
                    let mut o = vec![];
                    self.ws();
                    if self.eat("}") {
                        return Ok(J::Obj(o));
                    }
                    loop {
                        self.ws();
                        let k = self.string()?;
                        self.ws();
                        if !self.eat(":") {
                            return Err(self.err("expected ':'"));
                        }
                        o.push((k, self.value(depth + 1)?));
                        self.ws();
                        if self.eat("}") {
                            return Ok(J::Obj(o));
                        }
                        if !self.eat(",") {
                            return Err(self.err("expected ',' or '}'"));
                        }
                    }
                }
                Some(b'[') => {
                    self.i += 1;
                    let mut a = vec![];
                    self.ws();
                    if self.eat("]") {
                        return Ok(J::Arr(a));
                    }
                    loop {
                        a.push(self.value(depth + 1)?);
                        self.ws();
                        if self.eat("]") {
                            return Ok(J::Arr(a));
                        }
                        if !self.eat(",") {
                            return Err(self.err("expected ',' or ']'"));
                        }
                    }
                }
                Some(b'"') => self.string().map(J::Str),
                Some(b't') if self.eat("true") => Ok(J::Bool(true)),
                Some(b'f') if self.eat("false") => Ok(J::Bool(false)),
                Some(b'n') if self.eat("null") => Ok(J::Null),
                Some(b'-' | b'0'..=b'9') => {
                    let start = self.i;
                    while matches!(self.s.get(self.i), Some(b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')) {
                        self.i += 1;
                    }
                    let n = std::str::from_utf8(&self.s[start..self.i]).unwrap_or_default();
                    if n.parse::<f64>().is_err() {
                        return Err(self.err("bad number"));
                    }
                    Ok(J::Num(n.to_string()))
                }
                _ => Err(self.err("unexpected input")),
            }
        }
        fn hex4(&mut self) -> Result<u32, String> {
            let h = self.s.get(self.i..self.i + 4).and_then(|h| std::str::from_utf8(h).ok());
            let v =
                h.and_then(|h| u32::from_str_radix(h, 16).ok()).ok_or_else(|| self.err("bad \\u escape"))?;
            self.i += 4;
            Ok(v)
        }
        fn string(&mut self) -> Result<String, String> {
            if !self.eat("\"") {
                return Err(self.err("expected a string"));
            }
            let mut out: Vec<u8> = vec![];
            loop {
                let Some(&b) = self.s.get(self.i) else {
                    return Err(self.err("unterminated string"));
                };
                self.i += 1;
                match b {
                    b'"' => break,
                    b'\\' => {
                        let Some(&e) = self.s.get(self.i) else {
                            return Err(self.err("unterminated string"));
                        };
                        self.i += 1;
                        let c = match e {
                            b'"' => '"',
                            b'\\' => '\\',
                            b'/' => '/',
                            b'b' => '\x08',
                            b'f' => '\x0c',
                            b'n' => '\n',
                            b'r' => '\r',
                            b't' => '\t',
                            b'u' => {
                                let mut v = self.hex4()?;
                                // A surrogate pair is two \u escapes.
                                if (0xd800..0xdc00).contains(&v) && self.eat("\\u") {
                                    let lo = self.hex4()?;
                                    if (0xdc00..0xe000).contains(&lo) {
                                        v = 0x10000 + ((v - 0xd800) << 10) + (lo - 0xdc00);
                                    } else {
                                        v = 0xfffd;
                                    }
                                }
                                char::from_u32(v).unwrap_or('\u{fffd}')
                            }
                            _ => return Err(self.err("bad escape")),
                        };
                        out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                    }
                    b => out.push(b),
                }
            }
            // The input was a &str and only whole escapes were replaced: still UTF-8.
            String::from_utf8(out).map_err(|_| self.err("bad string"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn lines_is_the_default() {
        let r = apply(&[], "a b\n\nc\n").unwrap();
        assert_eq!(r.cols, s(&["line"]));
        assert_eq!(r.rows, [s(&["a b"]), s(&[""]), s(&["c"])]);
    }

    #[test]
    fn skip_sep_cols_last_column_keeps_the_rest() {
        let st = [Stage::Skip(1), Stage::Sep(None), Stage::Cols(s(&["pid", "cmd"]))];
        let r = apply(&st, "PID CMD\n  1 init\n 42 sh -c  'x y'  \n\n").unwrap();
        assert_eq!(r.rows, [s(&["1", "init"]), s(&["42", "sh -c  'x y'"])]);
        let st = [Stage::Sep(Some(":".into())), Stage::Cols(s(&["signal", "ssid"]))];
        let r = apply(&st, "70:home\n40:a:b; touch /tmp/pwn\n9\n").unwrap();
        assert_eq!(r.rows, [s(&["70", "home"]), s(&["40", "a:b; touch /tmp/pwn"]), s(&["9", ""])]);
        // `cols` alone splits on tabs.
        let r = apply(&[Stage::Cols(s(&["a", "b"]))], "x y\tz\n").unwrap();
        assert_eq!(r.rows, [s(&["x y", "z"])]);
    }

    #[test]
    fn json_array_object_and_cols() {
        let src = r#"[{"name":"sda","size":10,"rm":false,"children":[{"n":"a\"b"}],"x":null},
                      {"size":2.5e1,"name":"s\u00e9\ud83d\ude00\n"}]"#;
        let r = apply(&[Stage::Json], src).unwrap();
        assert_eq!(r.cols, s(&["name", "size", "rm", "children", "x"]));
        assert_eq!(r.rows[0], s(&["sda", "10", "false", r#"[{"n":"a\"b"}]"#, ""]));
        assert_eq!(r.rows[1], s(&["s\u{e9}\u{1f600}\n", "2.5e1", "", "", ""]));
        let r =
            apply(&[Stage::Json, Stage::Cols(s(&["size", "none"]))], r#"{"size":"1G","name":"x"}"#).unwrap();
        assert_eq!((r.cols, r.rows), (s(&["size", "none"]), vec![s(&["1G", ""])]));
    }

    #[test]
    fn bad_json_is_an_error() {
        for src in ["", "[1,2]", "{\"a\":}", "[{\"a\":1}] x", "{\"a\":\"\\q\"}", "\"str\"", "[{\"a\":1},]"] {
            assert!(apply(&[Stage::Json], src).is_err(), "{src}");
        }
        let deep = "[".repeat(100);
        assert!(apply(&[Stage::Json], &deep).unwrap_err().contains("too deep"));
    }
}
