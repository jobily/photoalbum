//! Minimal JSON parser and serializer (std only).

use std::collections::BTreeMap;

pub(crate) fn json_esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}


// ---------------- Minimal JSON parser ----------------
#[derive(Clone, Debug)]
pub(crate) enum JVal {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<JVal>),
    Obj(BTreeMap<String, JVal>),
}

impl JVal {
    pub(crate) fn get(&self, k: &str) -> Option<&JVal> {
        match self { JVal::Obj(m) => m.get(k), _ => None }
    }
    pub(crate) fn as_str(&self) -> Option<&str> {
        match self { JVal::Str(s) => Some(s.as_str()), _ => None }
    }
    pub(crate) fn as_i64(&self) -> Option<i64> {
        match self { JVal::Num(n) => Some(*n as i64), _ => None }
    }
    pub(crate) fn as_f64(&self) -> Option<f64> {
        match self { JVal::Num(n) => Some(*n), _ => None }
    }
    pub(crate) fn as_obj(&self) -> Option<&BTreeMap<String, JVal>> {
        match self { JVal::Obj(m) => Some(m), _ => None }
    }
    pub(crate) fn as_bool(&self) -> Option<bool> {
        match self { JVal::Bool(b) => Some(*b), _ => None }
    }
    pub(crate) fn as_arr(&self) -> Option<&Vec<JVal>> {
        match self { JVal::Arr(a) => Some(a), _ => None }
    }
}

pub(crate) struct JParser<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> JParser<'a> {
    pub(crate) fn ws(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\n' | b'\r' | b'\t') {
            self.i += 1;
        }
    }
    pub(crate) fn hex4(&mut self) -> Option<u32> {
        if self.i + 4 > self.b.len() { return None; }
        let s = std::str::from_utf8(&self.b[self.i..self.i + 4]).ok()?;
        self.i += 4;
        u32::from_str_radix(s, 16).ok()
    }
    pub(crate) fn parse_str(&mut self) -> Option<String> {
        if self.b.get(self.i) != Some(&b'"') { return None; }
        self.i += 1;
        let mut out = String::new();
        while self.i < self.b.len() {
            let c = self.b[self.i];
            self.i += 1;
            match c {
                b'"' => return Some(out),
                b'\\' => {
                    let e = *self.b.get(self.i)?;
                    self.i += 1;
                    match e {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{08}'),
                        b'f' => out.push('\u{0c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let h1 = self.hex4()?;
                            if (0xD800..=0xDBFF).contains(&h1) && self.b.get(self.i) == Some(&b'\\') && self.b.get(self.i + 1) == Some(&b'u') {
                                self.i += 2;
                                let h2 = self.hex4()?;
                                if (0xDC00..=0xDFFF).contains(&h2) {
                                    let code = 0x10000 + ((h1 - 0xD800) << 10) + (h2 - 0xDC00);
                                    out.push(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER));
                                } else {
                                    out.push(char::REPLACEMENT_CHARACTER);
                                }
                            } else {
                                out.push(char::from_u32(h1).unwrap_or(char::REPLACEMENT_CHARACTER));
                            }
                        }
                        _ => return None,
                    }
                }
                _ => {
                    let start = self.i - 1;
                    let mut end = self.i;
                    while end < self.b.len() && self.b[end] >= 0x20 && self.b[end] != b'"' && self.b[end] != b'\\' {
                        end += 1;
                    }
                    if let Ok(s) = std::str::from_utf8(&self.b[start..end]) {
                        out.push_str(s);
                    }
                    self.i = end;
                }
            }
        }
        None
    }
    pub(crate) fn val(&mut self) -> Option<JVal> {
        self.ws();
        let c = *self.b.get(self.i)?;
        match c {
            b'"' => self.parse_str().map(JVal::Str),
            b'{' => {
                self.i += 1;
                let mut m = BTreeMap::new();
                self.ws();
                if self.b.get(self.i) == Some(&b'}') { self.i += 1; return Some(JVal::Obj(m)); }
                loop {
                    self.ws();
                    let k = self.parse_str()?;
                    self.ws();
                    if self.b.get(self.i) != Some(&b':') { return None; }
                    self.i += 1;
                    let v = self.val()?;
                    m.insert(k, v);
                    self.ws();
                    match self.b.get(self.i) {
                        Some(b',') => { self.i += 1; }
                        Some(b'}') => { self.i += 1; return Some(JVal::Obj(m)); }
                        _ => return None,
                    }
                }
            }
            b'[' => {
                self.i += 1;
                let mut a = Vec::new();
                self.ws();
                if self.b.get(self.i) == Some(&b']') { self.i += 1; return Some(JVal::Arr(a)); }
                loop {
                    a.push(self.val()?);
                    self.ws();
                    match self.b.get(self.i) {
                        Some(b',') => { self.i += 1; }
                        Some(b']') => { self.i += 1; return Some(JVal::Arr(a)); }
                        _ => return None,
                    }
                }
            }
            b't' if self.b[self.i..].starts_with(b"true") => { self.i += 4; Some(JVal::Bool(true)) }
            b'f' if self.b[self.i..].starts_with(b"false") => { self.i += 5; Some(JVal::Bool(false)) }
            b'n' if self.b[self.i..].starts_with(b"null") => { self.i += 4; Some(JVal::Null) }
            b'-' | b'0'..=b'9' => {
                let start = self.i;
                while self.i < self.b.len() && matches!(self.b[self.i], b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E') {
                    self.i += 1;
                }
                let s = std::str::from_utf8(&self.b[start..self.i]).ok()?;
                s.parse::<f64>().ok().map(JVal::Num)
            }
            _ => None,
        }
    }
}

pub(crate) fn parse_json(s: &str) -> Option<JVal> {
    let mut p = JParser { b: s.as_bytes(), i: 0 };
    p.val()
}



pub(crate) fn jstr(s: &str) -> String { format!("\"{}\"", json_esc(s)) }

pub(crate) fn j_ok(msg: &str) -> String { format!("{{\"ok\":true,\"message\":\"{}\"}}", json_esc(msg)) }

pub(crate) fn j_err(msg: &str) -> String { format!("{{\"ok\":false,\"error\":\"{}\"}}", json_esc(msg)) }

pub(crate) fn json_str(v: &JVal, key: &str) -> String {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("").trim().to_string()
}
pub(crate) fn json_bool(v: &JVal, key: &str) -> Option<bool> {
    v.get(key).and_then(|x| x.as_bool())
}
pub(crate) fn json_num(v: &JVal, key: &str) -> Option<i64> {
    match v.get(key) {
        Some(JVal::Num(n)) => Some(*n as i64),
        Some(JVal::Str(s)) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}
pub(crate) fn json_arr(v: &JVal, key: &str) -> Vec<String> {
    match v.get(key).and_then(|x| x.as_arr()) {
        Some(a) => a.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).filter(|s| !s.is_empty()).collect(),
        None => Vec::new(),
    }
}
pub(crate) fn jval_to_json(v: &JVal) -> String {
    match v {
        JVal::Null => "null".into(),
        JVal::Bool(b) => b.to_string(),
        JVal::Num(n) => if n.fract() == 0.0 { format!("{}", *n as i64) } else { format!("{}", n) },
        JVal::Str(s) => jstr(s),
        JVal::Arr(a) => format!("[{}]", a.iter().map(jval_to_json).collect::<Vec<_>>().join(",")),
        JVal::Obj(m) => format!("{{{}}}", m.iter().map(|(k, val)| format!("{}:{}", jstr(k), jval_to_json(val))).collect::<Vec<_>>().join(",")),
    }
}
