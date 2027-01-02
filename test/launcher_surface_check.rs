//! Fixed-point checks for the T08.19 launcher surface skin (D08.10), in Rust. Used as a module
//! by `test/launcher_surface.rs`; no external crates.
use std::collections::HashSet;
use std::fs;
use std::path::Path;

pub type Rgb = [u8; 3];

/// A picture of grim, as P6.
pub struct Picture {
    pub w: usize,
    pub h: usize,
    px: Vec<Rgb>,
}

impl Picture {
    pub fn read(bytes: &[u8]) -> Result<Picture, String> {
        let mut at = 0;
        let mut tokens: Vec<&[u8]> = Vec::new();
        while tokens.len() < 4 && at < bytes.len() {
            while at < bytes.len() && bytes[at].is_ascii_whitespace() {
                at += 1;
            }
            if at < bytes.len() && bytes[at] == b'#' {
                while at < bytes.len() && bytes[at] != b'\n' {
                    at += 1;
                }
                continue;
            }
            let start = at;
            while at < bytes.len() && !bytes[at].is_ascii_whitespace() {
                at += 1;
            }
            tokens.push(&bytes[start..at]);
        }
        let num = |i: usize| tokens.get(i).and_then(|t| std::str::from_utf8(t).ok()?.parse::<usize>().ok());
        let (Some(b"P6"), Some(w), Some(h), Some(255)) = (tokens.first().copied(), num(1), num(2), num(3)) else {
            return Err("grim did not write a P6 picture".into());
        };
        let px: Vec<Rgb> = bytes.get(at + 1..).unwrap_or_default().chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect();
        if px.len() != w * h {
            return Err(format!("{} pixels in a picture of {w}x{h}", px.len()));
        }
        Ok(Picture { w, h, px })
    }

    pub fn at(&self, x: usize, y: usize) -> Option<Rgb> {
        if x < self.w { self.px.get(y * self.w + x).copied() } else { None }
    }

    /// How many pixels of a part (left, top, width, height) are `want`.
    pub fn count(&self, (x, y, w, h): (usize, usize, usize, usize), want: Rgb) -> usize {
        (y..y + h).flat_map(|y| (x..x + w).map(move |x| (x, y))).filter(|&(x, y)| self.at(x, y) == Some(want)).count()
    }

    /// Every named place that is not of its colour.
    pub fn wrong(&self, places: &[(&str, (usize, usize), Rgb)]) -> Result<String, String> {
        let said: Vec<String> = places.iter().filter(|(_, (x, y), want)| self.at(*x, *y) != Some(*want))
            .map(|(what, (x, y), want)| format!("{what} at {x},{y}: {:?}, not {want:?}", self.at(*x, *y))).collect();
        if said.is_empty() { Ok(format!("{} places", places.len())) } else { Err(said.join("; ")) }
    }
}

/// A colour of the JSON that `rang theme --json` prints.
pub fn token(json: &str, name: &str) -> Result<Rgb, String> {
    let value = json.split_once(&format!("\"{name}\":\"#")).and_then(|(_, rest)| rest.get(..6));
    let part = |i: usize| value.and_then(|v| u8::from_str_radix(v.get(i..i + 2)?, 16).ok());
    match (part(0), part(2), part(4)) {
        (Some(r), Some(g), Some(b)) => Ok([r, g, b]),
        _ => Err(format!("no colour {name} in {json}")),
    }
}

/// The launcher on a screen of 1280x800 (D08.10, T08.24): a field of 460x56 on a body of 700 with
/// round corners, and around both what was there before.
pub fn launcher_shapes(p: &Picture, json: &str, behind: Rgb) -> Result<String, String> {
    let of = |name: &str| token(json, name);
    let (card, edge) = (of("card")?, of("box_line")?);
    if (p.w, p.h) != (1280, 800) {
        return Err(format!("a screen of {}x{}", p.w, p.h));
    }
    let all = p.wrong(&[
        ("a corner of the field", (412, 168), behind),
        ("beside the field, above the body", (350, 190), behind),
        ("a corner of the body", (292, 204), behind),
        ("the other corner", (987, 204), behind),
        ("left of the body: no shadow", (286, 400), behind),
        ("the edge of the field", (640, 166), edge),
        ("the edge of the field on the body", (640, 221), edge),
        ("the edge of the body", (290, 400), edge),
        ("the body beside the field", (320, 212), card),
    ])?;
    // The ring in the field: round, with nothing in its middle.
    p.wrong(&[("the middle of the ring", (441, 194), card)])?;
    if p.at(431, 194) == Some(card) || p.at(451, 194) == Some(card) {
        return Err("no ring in the field".into());
    }
    Ok(all)
}

/// The first row of the same launcher, selected: a pill with a full dot, so that the selection is
/// not told by its colour alone.
pub fn selected_row(p: &Picture, json: &str) -> Result<String, String> {
    let (card, selected) = (token(json, "card")?, token(json, "selected")?);
    p.wrong(&[
        ("its dot", (322, 254), token(json, "accent")?),
        ("the row", (970, 240), selected),
        ("the row between its texts", (480, 234), selected),
        ("its round end", (301, 233), card),
        ("the next row has no dot", (322, 298), card),
    ])
}

/// The notification (T08.24) in the upper right corner: 16 from the edges, round, its edge in the
/// accent and its surface inside.
pub fn note_shapes(p: &Picture, json: &str, behind: Rgb) -> Result<String, String> {
    let (card, accent) = (token(json, "card")?, token(json, "accent")?);
    let right = p.w - 16;
    let middle = right - 150;
    let below = (18..p.h).find(|&y| p.at(middle, y) == Some(accent)).ok_or("no lower edge of a notification")?;
    p.wrong(&[
        ("above it", (middle, 14), behind),
        ("its upper edge", (middle, 16), accent),
        ("its surface", (middle, 20), card),
        ("its right edge", (right - 1, (16 + below) / 2), accent),
        ("its corner", (right - 2, 17), behind),
        ("its lower corner", (right - 2, below), behind),
        ("below it", (middle, below + 3), behind),
    ])
}

pub fn json_number(json: &str, key: &str) -> Option<f64> {
    let needle = format!("\"{key}\"");
    let at = json.find(&needle)? + needle.len();
    let rest = json[at..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let end = rest.find([',', '}', ' ', '\n', '\r']).unwrap_or(rest.len());
    rest[..end].parse().ok()
}

/// A layer surface creates no xdg_shell window node: the fullscreen foot must be there, and
/// the launcher's foot-hosted fallback (`<id>.launcher`) must not be.
pub fn tree_ok(json: &str, product: &str) -> Result<String, String> {
    let launcher = format!("{product}.launcher\"");
    let launcher_nodes = json.matches(&launcher).count();
    let fullscreen = json.matches("\"fullscreen_mode\": 1").count() + json.matches("\"fullscreen_mode\":1").count();
    let foot = json.contains("\"app_id\": \"fullscreen.foot\"") || json.contains("\"app_id\":\"fullscreen.foot\"");
    let windows = json.matches("\"shell\": \"xdg_shell\"").count() + json.matches("\"shell\":\"xdg_shell\"").count();
    if launcher_nodes > 0 {
        return Err(format!("sway tree has {launcher_nodes} launcher window nodes ({launcher})"));
    }
    if !foot || fullscreen == 0 || windows == 0 {
        return Err(format!("sway tree lacks the fullscreen foot: windows={windows}, fullscreen={fullscreen}, foot={foot}"));
    }
    Ok(format!("{windows} xdg_shell windows, {fullscreen} fullscreen, 0 launcher window nodes"))
}

pub const SIZE_BUDGET: u64 = 6_291_456;
pub const RSS_BUDGET: u64 = 40_000;
pub const BENCH_BUDGET_MS: f64 = 50.0;

pub fn bench_ok(text: &str) -> Result<String, String> {
    let ms = json_number(text, "key_to_first_frame_ms").or_else(|| {
        text.lines().find_map(|l| l.strip_prefix("key_to_first_frame_ms ")?.trim().parse::<f64>().ok())
    }).ok_or_else(|| "no key_to_first_frame_ms in bench output".to_string())?;
    if ms > BENCH_BUDGET_MS || !text.contains("within_budget true") {
        return Err(format!("key to first frame {ms:.2} ms > {BENCH_BUDGET_MS:.0} ms"));
    }
    Ok(format!("key to first frame {ms:.2} ms <= {BENCH_BUDGET_MS:.0} ms"))
}

pub fn budgets_ok(size: u64, rss_kb: u64) -> Result<String, String> {
    if size > SIZE_BUDGET || rss_kb > RSS_BUDGET {
        return Err(format!("binary {size} bytes, RSS {rss_kb} kB over budget"));
    }
    Ok(format!("binary {size} bytes <= {SIZE_BUDGET}, RSS {rss_kb} kB <= {RSS_BUDGET}"))
}

/// Minimal JSON value and serializer, so the showcase manifest can be parsed, merged and
/// validated in Rust with no external crates or shell tools. Object field order is preserved.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub fn as_str(&self) -> Option<&str> {
        if let Json::Str(s) = self { Some(s) } else { None }
    }
    pub fn as_array(&self) -> Option<&[Json]> {
        if let Json::Arr(a) = self { Some(a) } else { None }
    }
    pub fn as_object(&self) -> Option<&[(String, Json)]> {
        if let Json::Obj(o) = self { Some(o) } else { None }
    }
    pub fn as_object_mut(&mut self) -> Option<&mut Vec<(String, Json)>> {
        if let Json::Obj(o) = self { Some(o) } else { None }
    }
    pub fn get(&self, key: &str) -> Option<&Json> {
        self.as_object()?.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
}

struct Parser<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Parser<'a> {
    fn ws(&mut self) {
        while self.at < self.bytes.len() && self.bytes[self.at].is_ascii_whitespace() {
            self.at += 1;
        }
    }

    fn take(&mut self) -> Result<u8, String> {
        let b = *self.bytes.get(self.at).ok_or("unexpected end of JSON")?;
        self.at += 1;
        Ok(b)
    }

    fn expect(&mut self, want: u8) -> Result<(), String> {
        let b = self.take()?;
        if b == want { Ok(()) } else { Err(format!("expected '{}' in JSON, got '{}'", want as char, b as char)) }
    }

    fn literal(&mut self, word: &str) -> Result<(), String> {
        for want in word.bytes() {
            if self.take()? != want {
                return Err(format!("bad JSON literal, expected {word}"));
            }
        }
        Ok(())
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let mut n = 0;
        for _ in 0..4 {
            let b = self.take()?;
            let digit = match b {
                b'0'..=b'9' => (b - b'0') as u32,
                b'a'..=b'f' => (b - b'a' + 10) as u32,
                b'A'..=b'F' => (b - b'A' + 10) as u32,
                _ => return Err("bad \\u escape in JSON".to_string()),
            };
            n = n * 16 + digit;
        }
        Ok(n)
    }

    fn string(&mut self) -> Result<String, String> {
        self.expect(b'"')?;
        let mut out = String::new();
        loop {
            let b = self.take()?;
            match b {
                b'"' => return Ok(out),
                b'\\' => match self.take()? {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\x08'),
                    b'f' => out.push('\x0c'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let first = self.hex4()?;
                        let code = if (0xd800..=0xdbff).contains(&first) {
                            self.expect(b'\\')?;
                            self.expect(b'u')?;
                            let low = self.hex4()?;
                            if !(0xdc00..=0xdfff).contains(&low) {
                                return Err("bad JSON surrogate pair".to_string());
                            }
                            0x10000 + ((first - 0xd800) << 10) + (low - 0xdc00)
                        } else {
                            first
                        };
                        let ch = char::from_u32(code).ok_or("bad JSON unicode escape")?;
                        out.push(ch);
                    }
                    _ => return Err("bad JSON escape".to_string()),
                },
                b if b < 0x20 => return Err("unescaped control character in JSON string".to_string()),
                b if b < 0x80 => out.push(b as char),
                _ => {
                    let start = self.at - 1;
                    while self.at < self.bytes.len() && self.bytes[self.at] & 0xc0 == 0x80 {
                        self.at += 1;
                    }
                    out.push_str(std::str::from_utf8(&self.bytes[start..self.at]).map_err(|e| e.to_string())?);
                }
            }
        }
    }

    fn value(&mut self) -> Result<Json, String> {
        self.ws();
        match *self.bytes.get(self.at).ok_or("unexpected end of JSON")? {
            b'"' => Ok(Json::Str(self.string()?)),
            b'{' => {
                self.expect(b'{')?;
                let mut fields = Vec::new();
                self.ws();
                if self.bytes.get(self.at) == Some(&b'}') {
                    self.at += 1;
                    return Ok(Json::Obj(fields));
                }
                loop {
                    self.ws();
                    let key = self.string()?;
                    self.ws();
                    self.expect(b':')?;
                    let val = self.value()?;
                    fields.push((key, val));
                    self.ws();
                    match self.take()? {
                        b',' => continue,
                        b'}' => return Ok(Json::Obj(fields)),
                        _ => return Err("expected ',' or '}' in JSON object".to_string()),
                    }
                }
            }
            b'[' => {
                self.expect(b'[')?;
                let mut items = Vec::new();
                self.ws();
                if self.bytes.get(self.at) == Some(&b']') {
                    self.at += 1;
                    return Ok(Json::Arr(items));
                }
                loop {
                    items.push(self.value()?);
                    self.ws();
                    match self.take()? {
                        b',' => continue,
                        b']' => return Ok(Json::Arr(items)),
                        _ => return Err("expected ',' or ']' in JSON array".to_string()),
                    }
                }
            }
            b't' => { self.literal("true")?; Ok(Json::Bool(true)) }
            b'f' => { self.literal("false")?; Ok(Json::Bool(false)) }
            b'n' => { self.literal("null")?; Ok(Json::Null) }
            b'-' | b'0'..=b'9' => {
                let start = self.at;
                while self.at < self.bytes.len() && !matches!(self.bytes[self.at], b' ' | b'\t' | b'\r' | b'\n' | b',' | b']' | b'}') {
                    self.at += 1;
                }
                let text = std::str::from_utf8(&self.bytes[start..self.at]).map_err(|e| e.to_string())?;
                let n = text.parse::<f64>().map_err(|_| format!("bad JSON number {text}"))?;
                if !n.is_finite() { return Err(format!("non-finite JSON number {text}")); }
                Ok(Json::Num(n))
            }
            _ => Err(format!("unexpected byte in JSON at offset {}", self.at)),
        }
    }
}

pub fn parse_json(text: &str) -> Result<Json, String> {
    let mut p = Parser { bytes: text.as_bytes(), at: 0 };
    let value = p.value()?;
    p.ws();
    if p.at != p.bytes.len() {
        return Err(format!("trailing characters in JSON at offset {}", p.at));
    }
    Ok(value)
}

fn write_string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write_value(v: &Json, out: &mut String, indent: usize) {
    let pad = "  ".repeat(indent);
    let inner = "  ".repeat(indent + 1);
    match v {
        Json::Null => out.push_str("null"),
        Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Json::Num(n) => {
            if n.fract() == 0.0 && *n >= i64::MIN as f64 && *n <= i64::MAX as f64 {
                out.push_str(&format!("{}", *n as i64));
            } else {
                out.push_str(&format!("{n}"));
            }
        }
        Json::Str(s) => write_string(s, out),
        Json::Arr(items) => {
            if items.is_empty() {
                out.push_str("[]");
            } else {
                out.push_str("[\n");
                for (i, item) in items.iter().enumerate() {
                    if i > 0 { out.push_str(",\n"); }
                    out.push_str(&inner);
                    write_value(item, out, indent + 1);
                }
                out.push('\n');
                out.push_str(&pad);
                out.push(']');
            }
        }
        Json::Obj(fields) => {
            if fields.is_empty() {
                out.push_str("{}");
            } else {
                out.push_str("{\n");
                for (i, (key, val)) in fields.iter().enumerate() {
                    if i > 0 { out.push_str(",\n"); }
                    out.push_str(&inner);
                    write_string(key, out);
                    out.push_str(": ");
                    write_value(val, out, indent + 1);
                }
                out.push('\n');
                out.push_str(&pad);
                out.push('}');
            }
        }
    }
}

pub fn to_json(v: &Json) -> String {
    let mut out = String::new();
    write_value(v, &mut out, 0);
    out
}

/// Checks that the manifest is valid JSON, `captures` is a list of objects with unique ids,
/// and every required id appears once with its picture field.
pub fn validate_showcase(index: &Json, ids: &[&str]) -> Result<(), String> {
    let captures = index.as_object().ok_or("showcase index is not an object")?
        .iter().find(|(k, _)| k == "captures").map(|(_, v)| v)
        .and_then(Json::as_array).ok_or("showcase index has no captures list")?;
    let mut seen = HashSet::new();
    for cap in captures {
        let id = cap.get("id").and_then(Json::as_str).ok_or("showcase capture has no string id")?;
        if id.is_empty() || !seen.insert(id.to_string()) {
            return Err(format!("duplicate or empty showcase capture id '{id}'"));
        }
    }
    for id in ids {
        let found: Vec<&Json> = captures.iter().filter(|cap| cap.get("id").and_then(Json::as_str) == Some(*id)).collect();
        if found.len() != 1 {
            return Err(format!("showcase has {} captures with id '{id}', expected 1", found.len()));
        }
        for key in ["id", "title", "command", "note", "kind", "file", "exit_status"] {
            if found[0].get(key).is_none() {
                return Err(format!("showcase capture '{id}' lacks '{key}'"));
            }
        }
        if found[0].get("file").and_then(Json::as_str) != Some(&format!("{id}.png")) {
            return Err(format!("showcase capture '{id}' has the wrong file"));
        }
    }
    Ok(())
}

/// Re-parses the written manifest and validates it; the Done-check uses this result.
pub fn validate_showcase_file(path: &Path, ids: &[&str]) -> Result<String, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let index = parse_json(&text).map_err(|e| format!("{}: invalid JSON: {e}", path.display()))?;
    validate_showcase(&index, ids).map_err(|e| format!("{}: {e}", path.display()))?;
    let count = index.get("captures").and_then(Json::as_array).map_or(0, <[Json]>::len);
    Ok(format!("{}: valid JSON, {count} unique captures", path.display()))
}

/// Adds the dark and light screenshots to the published report's `out/ci/showcase/index.json`,
/// preserving other fields and captures, and validating the file before returning Ok.
pub fn publish_showcase(root: &Path, product_name: &str, shots: &[(&str, &str)]) -> Result<(), String> {
    let dir = root.join("out/ci/showcase");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let index_path = dir.join("index.json");
    let mut index = match fs::read_to_string(&index_path) {
        Ok(text) if !text.trim().is_empty() => parse_json(&text)
            .map_err(|e| format!("{}: invalid JSON: {e}", index_path.display()))?,
        _ => Json::Obj(vec![
            ("format".into(), Json::Num(2.0)),
            ("product".into(), Json::Str(product_name.to_string())),
            ("captures".into(), Json::Arr(Vec::new())),
        ]),
    };
    let obj = index.as_object_mut().ok_or("showcase index.json is not a JSON object")?;
    if !obj.iter().any(|(k, _)| k == "format") {
        obj.push(("format".into(), Json::Num(2.0)));
    }
    if !obj.iter().any(|(k, _)| k == "product") {
        obj.push(("product".into(), Json::Str(product_name.to_string())));
    }
    let captures = if let Some((_, Json::Arr(captures))) = obj.iter_mut().find(|(k, _)| k == "captures") {
        captures
    } else if obj.iter().any(|(k, _)| k == "captures") {
        return Err(format!("{}: captures is not a list", index_path.display()));
    } else {
        obj.push(("captures".into(), Json::Arr(Vec::new())));
        match &mut obj.last_mut().unwrap().1 {
            Json::Arr(captures) => captures,
            _ => unreachable!(),
        }
    };
    let ids: Vec<&str> = shots.iter().map(|(id, _)| *id).collect();
    captures.retain(|cap| match cap.get("id").and_then(Json::as_str) {
        Some(id) if ids.contains(&id) => false,
        _ => true,
    });
    for (id, title) in shots {
        let src = root.join("out/test").join(format!("{id}.png"));
        let dst = dir.join(format!("{id}.png"));
        let _ = fs::remove_file(&dst);
        fs::copy(&src, &dst).map_err(|e| format!("{}: {e}", src.display()))?;
        let entry = Json::Obj(vec![
            ("id".into(), Json::Str((*id).into())),
            ("title".into(), Json::Str((*title).into())),
            ("command".into(), Json::Str("rang launcher show".into())),
            ("note".into(), Json::Str("Captured by test/launcher_surface.rs with grim over a fullscreen foot (T08.19, D08.10).".into())),
            ("kind".into(), Json::Str("picture".into())),
            ("file".into(), Json::Str(format!("{id}.png"))),
            ("exit_status".into(), Json::Num(0.0)),
        ]);
        captures.push(entry);
    }
    fs::write(&index_path, format!("{}\n", to_json(&index))).map_err(|e| format!("{}: {e}", index_path.display()))?;
    validate_showcase_file(&index_path, &ids)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const SHOTS: [(&str, &str); 2] = [
        ("launcher-surface-dark", "The launcher layer surface: in os-dark"),
        ("launcher-surface-light", "The launcher layer surface: in os-light"),
    ];
    const IDS: [&str; 2] = ["launcher-surface-dark", "launcher-surface-light"];

    fn temp_root(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("launcher-surface-check-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("out/test")).unwrap();
        fs::create_dir_all(dir.join("out/ci/showcase")).unwrap();
        for (id, _) in SHOTS {
            let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
            png.extend_from_slice(id.as_bytes());
            fs::write(dir.join(format!("out/test/{id}.png")), &png).unwrap();
        }
        dir
    }

    fn read_index(root: &Path) -> Json {
        parse_json(&fs::read_to_string(root.join("out/ci/showcase/index.json")).unwrap()).unwrap()
    }

    fn ids(index: &Json) -> Vec<String> {
        index.get("captures").and_then(Json::as_array).unwrap().iter()
            .map(|cap| cap.get("id").and_then(Json::as_str).unwrap().to_string()).collect()
    }

    #[test]
    fn a_picture_says_what_is_where() {
        let mut ppm = b"P6\n# grim\n3 2\n255\n".to_vec();
        ppm.extend([[1, 2, 3]; 5].concat());
        ppm.extend([9, 9, 9]);
        let p = Picture::read(&ppm).unwrap();
        assert_eq!((p.w, p.h, p.at(2, 1), p.at(3, 0), p.at(0, 2)), (3, 2, Some([9, 9, 9]), None, None));
        assert_eq!(p.count((0, 0, 3, 2), [1, 2, 3]), 5);
        assert!(p.wrong(&[("a", (0, 0), [1, 2, 3])]).is_ok());
        assert!(p.wrong(&[("b", (2, 1), [1, 2, 3])]).unwrap_err().starts_with("b at 2,1"));
        assert!(Picture::read(&ppm[..ppm.len() - 1]).is_err() && Picture::read(b"P5 1 1 255 x").is_err());
        let json = r##"{"palette":{"card":"#1b1e25","box_line":"#677286"}}"##;
        assert_eq!(token(json, "card"), Ok([0x1b, 0x1e, 0x25]));
        assert!(token(json, "accent").is_err());
    }

    #[test]
    fn empty_index_gets_two_valid_captures() {
        let root = temp_root("empty");
        publish_showcase(&root, "Rang OS", &SHOTS).unwrap();
        let index = read_index(&root);
        assert_eq!(ids(&index), vec![IDS[0], IDS[1]]);
        assert_eq!(index.get("format"), Some(&Json::Num(2.0)));
        assert_eq!(index.get("product").and_then(Json::as_str), Some("Rang OS"));
        assert!(validate_showcase_file(&root.join("out/ci/showcase/index.json"), &IDS).is_ok());
        for id in IDS {
            assert!(fs::read(root.join(format!("out/ci/showcase/{id}.png"))).unwrap().starts_with(b"\x89PNG"));
        }
    }

    #[test]
    fn existing_captures_and_fields_are_preserved() {
        let root = temp_root("existing");
        let before = r#"{"format": 2, "product": "Rang OS", "vw_mode": "run", "captures": [
            {"id": "vw-disk", "title": "Disk", "command": "vw run disk.view",
             "note": "A view", "kind": "screen", "file": "vw-disk.png", "exit_status": 0}
        ]}"#;
        fs::write(root.join("out/ci/showcase/index.json"), before).unwrap();
        fs::write(root.join("out/ci/showcase/vw-disk.png"), b"\x89PNG\r\n\x1a\nstub").unwrap();
        publish_showcase(&root, "Rang OS", &SHOTS).unwrap();
        let index = read_index(&root);
        assert_eq!(index.get("vw_mode").and_then(Json::as_str), Some("run"));
        assert_eq!(ids(&index), vec!["vw-disk", IDS[0], IDS[1]]);
        assert_eq!(index.get("captures").and_then(Json::as_array).unwrap()[0]
            .get("title").and_then(Json::as_str), Some("Disk"));
        assert!(validate_showcase_file(&root.join("out/ci/showcase/index.json"), &IDS).is_ok());
    }

    #[test]
    fn repeated_publish_is_idempotent_and_order_stable() {
        let root = temp_root("repeat");
        publish_showcase(&root, "Rang OS", &SHOTS).unwrap();
        let first = read_index(&root);
        for _ in 0..3 {
            publish_showcase(&root, "Rang OS", &SHOTS).unwrap();
            assert_eq!(read_index(&root), first);
        }
        assert_eq!(ids(&first), vec![IDS[0], IDS[1]]);
    }

    #[test]
    fn quotes_backslashes_and_controls_are_escaped() {
        let root = temp_root("escape");
        let product = "Rang \"OS\" \\ beta";
        let title = "In \"os-dark\" \\ mode\nand a second line";
        let custom = [("launcher-surface-dark", title)];
        publish_showcase(&root, product, &custom).unwrap();
        let index = read_index(&root);
        assert_eq!(index.get("product").and_then(Json::as_str), Some(product));
        assert_eq!(index.get("captures").and_then(Json::as_array).unwrap()[0]
            .get("title").and_then(Json::as_str), Some(title));
        assert!(validate_showcase_file(&root.join("out/ci/showcase/index.json"), &["launcher-surface-dark"]).is_ok());
    }

    #[test]
    fn parse_check_catches_bad_json_duplicate_and_missing_ids() {
        assert!(parse_json("{\"format\":2,\"captures\":[ ,{\"id\":\"a\"}]}").is_err());
        let cap = |id: &str| format!(concat!(
            "{{\"id\":\"{id}\",\"file\":\"{id}.png\",\"title\":\"T\",",
            "\"command\":\"rang launcher show\",\"note\":\"N\",\"kind\":\"picture\",\"exit_status\":0}}"
        ), id = id);
        let duplicate = format!("{{\"format\":2,\"captures\":[{},{}]}}", cap(IDS[0]), cap(IDS[0]));
        let err = validate_showcase(&parse_json(&duplicate).unwrap(), &IDS).unwrap_err();
        assert!(err.contains("duplicate"), "{err}");
        let missing = format!("{{\"format\":2,\"captures\":[{}]}}", cap(IDS[0]));
        let err = validate_showcase(&parse_json(&missing).unwrap(), &IDS).unwrap_err();
        assert!(err.contains("expected 1"), "{err}");
        let bad_list = "{\"format\":2,\"captures\":{}}";
        assert!(validate_showcase(&parse_json(bad_list).unwrap(), &IDS).is_err());
    }
}
