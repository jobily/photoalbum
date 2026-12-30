//! Minimal HTTP/1.1 request parsing and response building (std only).

use std::collections::HashMap;

pub struct Request {
    pub method: String,
    pub path: String,
    pub query: String,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(&name.to_ascii_lowercase()).map(|s| s.as_str())
    }
}

pub fn read_request(stream: &mut std::net::TcpStream) -> Option<Request> {
    use std::io::Read;
    let mut buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 4096];
    let header_end;
    loop {
        match stream.read(&mut tmp) {
            Ok(0) | Err(_) => return None,
            Ok(n) => {
                buf.extend_from_slice(&tmp[..n]);
                if buf.len() > 128 * 1024 {
                    return None;
                }
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    header_end = pos + 4;
                    break;
                }
            }
        }
    }
    let head = std::str::from_utf8(&buf[..header_end - 4]).ok()?;
    let mut lines = head.split("\r\n");
    let first = lines.next()?;
    let mut parts = first.split_whitespace();
    let method = parts.next()?.to_string();
    let raw_target = parts.next()?;
    let (path_raw, query) = match raw_target.split_once('?') {
        Some((p, q)) => (p, q.to_string()),
        None => (raw_target, String::new()),
    };
    let path = url_decode(path_raw);

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let content_len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    if content_len > 110 * 1024 * 1024 {
        return None;
    }
    let mut body = buf[header_end..].to_vec();
    while body.len() < content_len {
        let need = (content_len - body.len()).min(65536);
        let mut chunk = vec![0u8; need];
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return None,
            Ok(n) => body.extend_from_slice(&chunk[..n]),
        }
    }
    body.truncate(content_len);
    Some(Request { method, path, query, headers, body })
}

pub struct Response {
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
    pub location: Option<String>,
    pub set_cookie: Option<String>,
    pub cache_control: Option<String>,
    pub extra_headers: Vec<(String, String)>,
}

impl Response {
    fn base(status: u16, content_type: &str, body: Vec<u8>) -> Self {
        Response {
            status,
            content_type: content_type.into(),
            body,
            location: None,
            set_cookie: None,
            cache_control: None,
            extra_headers: Vec::new(),
        }
    }

    pub fn html(status: u16, body: impl Into<String>) -> Self {
        Self::base(status, "text/html; charset=utf-8", body.into().into_bytes())
    }

    pub fn text(status: u16, body: impl Into<String>) -> Self {
        Self::base(status, "text/plain; charset=utf-8", body.into().into_bytes())
    }

    pub fn bytes(status: u16, content_type: &str, body: Vec<u8>) -> Self {
        Self::base(status, content_type, body)
    }

    pub fn json(status: u16, body: impl Into<String>) -> Self {
        Self::base(status, "application/json; charset=utf-8", body.into().into_bytes())
    }

    pub fn redirect(location: &str) -> Self {
        let mut r = Self::base(303, "text/html; charset=utf-8", Vec::new());
        r.location = Some(location.to_string());
        r
    }

    pub fn with_cookie(mut self, cookie: String) -> Self {
        self.set_cookie = Some(cookie);
        self
    }

    pub fn with_cache(mut self, control: &str) -> Self {
        self.cache_control = Some(control.into());
        self
    }

    pub fn with_header(mut self, key: &str, value: &str) -> Self {
        self.extra_headers.push((key.to_string(), value.to_string()));
        self
    }

    pub fn serialize(&self) -> Vec<u8> {
        let reason = match self.status {
            200 => "OK",
            301 => "Moved Permanently",
            303 => "See Other",
            400 => "Bad Request",
            403 => "Forbidden",
            404 => "Not Found",
            405 => "Method Not Allowed",
            413 => "Payload Too Large",
            500 => "Internal Server Error",
            _ => "OK",
        };
        let mut out = format!("HTTP/1.1 {} {}\r\n", self.status, reason);
        out.push_str(&format!("Content-Type: {}\r\n", self.content_type));
        out.push_str(&format!("Content-Length: {}\r\n", self.body.len()));
        if let Some(loc) = &self.location {
            out.push_str(&format!("Location: {}\r\n", loc));
        }
        if let Some(c) = &self.set_cookie {
            out.push_str(&format!("Set-Cookie: {}\r\n", c));
        }
        if let Some(c) = &self.cache_control {
            out.push_str(&format!("Cache-Control: {}\r\n", c));
        }
        for (k, v) in &self.extra_headers {
            out.push_str(&format!("{}: {}\r\n", k, v));
        }
        out.push_str("Connection: close\r\n\r\n");
        let mut bytes = out.into_bytes();
        bytes.extend_from_slice(&self.body);
        bytes
    }
}

pub fn url_decode(s: &str) -> String {
    decode_pct(s, false)
}

pub fn form_decode(s: &str) -> String {
    decode_pct(s, true)
}

fn decode_pct(s: &str, plus_as_space: bool) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex_val(b[i + 1]), hex_val(b[i + 2])) {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
        }
        if b[i] == b'+' && plus_as_space {
            out.push(b' ');
        } else {
            out.push(b[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

pub fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02x}", b));
        }
    }
    out
}

pub fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&#34;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

pub fn parse_form(body: &[u8]) -> HashMap<String, String> {
    let s = String::from_utf8_lossy(body);
    let mut map = HashMap::new();
    for pair in s.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = match pair.split_once('=') {
            Some((k, v)) => (k, v),
            None => (pair, ""),
        };
        map.insert(form_decode(k), form_decode(v));
    }
    map
}

pub struct UploadPart {
    pub name: String,
    pub filename: Option<String>,
    pub data: Vec<u8>,
}

pub fn parse_multipart(body: &[u8], content_type: &str) -> Vec<UploadPart> {
    let boundary = match content_type.split(';').find_map(|p| {
        let p = p.trim();
        p.strip_prefix("boundary=").map(|b| b.trim_matches('"').as_bytes().to_vec())
    }) {
        Some(b) if !b.is_empty() => b,
        _ => return Vec::new(),
    };
    let opening = [b"--".as_slice(), &boundary, b"\r\n"].concat();
    let delim = [b"\r\n--".as_slice(), &boundary].concat();
    let mut parts = Vec::new();
    let Some(first) = find_subslice(body, &opening) else {
        return parts;
    };
    let mut rest = &body[first + opening.len()..];
    loop {
        let end = match find_subslice(rest, &delim) {
            Some(e) => e,
            None => break,
        };
        let part_bytes = &rest[..end];
        if let Some(sep) = find_subslice(part_bytes, b"\r\n\r\n") {
            let headers = String::from_utf8_lossy(&part_bytes[..sep]).to_string();
            let mut data = part_bytes[sep + 4..].to_vec();
            if data.ends_with(b"\r\n") {
                data.truncate(data.len() - 2);
            }
            let name = header_param(&headers, "name").unwrap_or_default();
            let filename = header_param(&headers, "filename");
            parts.push(UploadPart { name, filename, data });
        }
        let after = &rest[end + delim.len()..];
        if after.starts_with(b"--") {
            break;
        }
        if !after.starts_with(b"\r\n") {
            break;
        }
        rest = &after[2..];
    }
    parts
}

fn header_param(headers: &str, key: &str) -> Option<String> {
    let needle = format!("{}=\"", key);
    let line = headers.lines().find(|l| l.to_ascii_lowercase().contains("content-disposition"))?;
    let start = line.find(&needle)? + needle.len();
    let end = line[start..].find('"')? + start;
    Some(line[start..end].to_string())
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn form_and_url() {
        assert_eq!(url_decode("%E5%B0%8F%E7%8B%97"), "小狗");
        assert_eq!(url_encode("小狗"), "%e5%b0%8f%e7%8b%97");
        let m = parse_form(b"password=123456&a=hello+world");
        assert_eq!(m.get("password").map(|s| s.as_str()), Some("123456"));
        assert_eq!(m.get("a").map(|s| s.as_str()), Some("hello world"));
    }

    #[test]
    fn multipart_parse() {
        let body = b"--BOUND\r\nContent-Disposition: form-data; name=\"folder\"\r\n\r\n\xE5\xB0\x8F\xE7\x8B\x97\r\n--BOUND\r\nContent-Disposition: form-data; name=\"pictures\"; filename=\"a.jpg\"\r\nContent-Type: image/jpeg\r\n\r\nJPEGDATA\r\n--BOUND--\r\n";
        let parts = parse_multipart(body, "multipart/form-data; boundary=BOUND");
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].name, "folder");
        assert_eq!(parts[0].data, "小狗".as_bytes());
        assert_eq!(parts[1].filename.as_deref(), Some("a.jpg"));
        assert_eq!(parts[1].data, b"JPEGDATA");
    }
}
