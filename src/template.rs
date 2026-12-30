//! Render the original Go html/template files verbatim without changing the UI.
//! Only `{{...}}` actions are expanded with Go-compatible HTML / URL escaping;
//! HTML comments and CRLF are normalized exactly as Go html/template outputs.

use crate::http_util::{html_escape, url_encode};

const INDEX: &str = include_str!("../web/index.html");
const UPLOAD: &str = include_str!("../web/upload.html");
const SETTINGS: &str = include_str!("../web/settings.html");
const ALBUM: &str = include_str!("../web/album.html");
const LOGIN: &str = include_str!("../web/login.html");

fn prepare(tpl: &str) -> String {
    let mut out = String::with_capacity(tpl.len());
    let mut rest = tpl;
    while let Some(i) = rest.find("<!--") {
        out.push_str(&rest[..i]);
        match rest[i + 4..].find("-->") {
            Some(j) => rest = &rest[i + 4 + j + 3..],
            None => {
                out.push_str(&rest[i..]);
                return out.replace("\r\n", "\n");
            }
        }
    }
    out.push_str(rest);
    out.replace("\r\n", "\n")
}

pub fn page_not_found() -> String {
    "<!DOCTYPE html>\n<html lang=\"zh-CN\"><head><meta charset=\"utf-8\"><title>404 - 海纳思's 相册</title></head><body><p>页面未找到</p></body></html>".into()
}

pub fn render_login(error: Option<&str>) -> String {
    render_error_template(LOGIN, error)
}

pub fn render_settings(error: Option<&str>) -> String {
    render_error_template(SETTINGS, error)
}

fn render_error_template(tpl: &str, error: Option<&str>) -> String {
    let tpl = prepare(tpl);
    match (tpl.split_once("{{if .Error}}"), error) {
        (Some((before, rest)), Some(err)) if !err.is_empty() => {
            let (body, after) = rest.split_once("{{end}}").unwrap();
            let mut out = String::from(before);
            out.push_str(&body.replace("{{.Error}}", &html_escape(err)));
            out.push_str(after);
            out
        }
        (Some((before, rest)), _) => {
            let (_, after) = rest.split_once("{{end}}").unwrap();
            format!("{}{}", before, after)
        }
        _ => tpl,
    }
}

pub fn render_upload(albums: &[String]) -> String {
    let tpl = prepare(UPLOAD);
    let (before, rest) = tpl.split_once("{{range .albums}}").unwrap();
    let (row, after) = rest.split_once("{{end}}").unwrap();
    let mut out = String::from(before);
    for a in albums {
        out.push_str(&row.replace("{{.}}", &html_escape(a)));
    }
    out.push_str(after);
    out
}

pub fn render_index(albums: &[String]) -> String {
    let tpl = prepare(INDEX);
    let (before, rest) = tpl.split_once("{{if .albums}}").unwrap();
    let (then_part, rest) = rest.split_once("{{else}}").unwrap();
    let (else_part, after_end) = rest.split_once("{{end}}").unwrap();
    let mut out = String::from(before);
    if albums.is_empty() {
        out.push_str(else_part);
    } else {
        let (r_before, r_rest) = then_part.split_once("{{range .albums}}").unwrap();
        let (row, r_after) = r_rest.split_once("{{end}}").unwrap();
        out.push_str(r_before);
        for a in albums {
            out.push_str(
                &row.replace("data-album=\"{{.}}\"", &format!("data-album=\"{}\"", html_escape(a)))
                    .replace("href=\"/album/{{.}}\"", &format!("href=\"/album/{}\"", url_encode(a)))
                    .replace(">{{.}}</h4>", &format!(">{}</h4>", html_escape(a))),
            );
        }
        out.push_str(r_after);
    }
    out.push_str(after_end);
    out
}

pub fn render_album(albumname: &str, images: &[String]) -> String {
    let tpl = prepare(ALBUM).replace("{{.albumname}}", &html_escape(albumname));
    let (before, rest) = tpl.split_once("{{if .images}}").unwrap();
    let (then_part, rest) = rest.split_once("{{else}}").unwrap();
    let (else_part, after_end) = rest.split_once("{{end}}").unwrap();
    let mut result = String::from(before);
    if images.is_empty() {
        result.push_str(else_part);
    } else {
        let (r_before, r_rest) = then_part.split_once("{{range .images}}").unwrap();
        let (row, r_after) = r_rest.split_once("{{end}}").unwrap();
        let album_html = html_escape(albumname);
        let album_url = url_encode(albumname);
        result.push_str(r_before);
        for img in images {
            let img_html = html_escape(img);
            let img_url = url_encode(img);
            result.push_str(
                &row.replace("data-album=\"{{$.albumname}}\"", &format!("data-album=\"{}\"", album_html))
                    .replace("data-image=\"{{.}}\"", &format!("data-image=\"{}\"", img_html))
                    .replace("data-img-src=\"/uploads/{{$.albumname}}/{{.}}\"",
                             &format!("data-img-src=\"/uploads/{}/{}\"", album_url, img_url))
                    .replace("src=\"/uploads/{{$.albumname}}/{{.}}\"",
                             &format!("src=\"/uploads/{}/{}\"", album_url, img_url)),
            );
        }
        result.push_str(r_after);
    }
    result.push_str(after_end);
    result
}

pub fn asset(name: &str) -> Option<(&'static [u8], &'static str)> {
    match name {
        "/css/bootstrap.min.css" => Some((include_bytes!("../web/css/bootstrap.min.css"), "text/css; charset=utf-8")),
        "/js/bootstrap.min.js" => Some((include_bytes!("../web/js/bootstrap.min.js"), "text/javascript; charset=utf-8")),
        "/js/jquery.min.js" => Some((include_bytes!("../web/js/jquery.min.js"), "text/javascript; charset=utf-8")),
        "/images/wjj.jpg" => Some((include_bytes!("../web/images/wjj.jpg"), "image/jpeg")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_matches_original_rendering() {
        let html = render_index(&["小狗".into(), "小猫".into(), "运动".into(), "风景".into()]);
        assert!(html.contains("href=\"/album/%e5%b0%8f%e7%8b%97\""));
        assert!(html.contains("data-album=\"小狗\""));
        assert!(!html.contains("{{"));
        let orig = include_str!("../../output/pa_assets/pages/root.html");
        // Go html/template strips CSS/JS comments; compare the code that remains.
        fn compact(s: &str) -> Vec<String> {
            let mut t = s.to_string();
            while let Some(i) = t.find("/*") {
                match t[i + 2..].find("*/") {
                    Some(j) => t.replace_range(i..i + 2 + j + 2, ""),
                    None => break,
                }
            }
            t.lines()
                .map(|l| l.trim())
                .filter(|l| !l.is_empty() && !l.starts_with("//"))
                .map(|l| l.to_string())
                .collect()
        }
        assert_eq!(compact(&html), compact(orig), "index code must match original HTML");
    }

    #[test]
    fn album_matches_original_rendering() {
        let html = render_album("小狗", &["狗1.jpg".into()]);
        assert!(html.contains("data-img-src=\"/uploads/%e5%b0%8f%e7%8b%97/%e7%8b%971.jpg\""));
        assert!(!html.contains("{{"));
    }

    #[test]
    fn login_and_settings_have_no_leftover_actions() {
        assert!(!render_login(Some("密码错误，请重新输入")).contains("{{"));
        assert!(render_login(Some("密码错误，请重新输入")).contains("密码错误，请重新输入"));
        assert!(!render_settings(None).contains("{{"));
        assert!(!render_upload(&["小狗".into()]).contains("{{"));
    }
}
