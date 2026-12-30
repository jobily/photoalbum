//! HTTP API implementing the WanOS album endpoints in Rust.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::http_util::{parse_multipart, url_decode, url_encode, Request, Response};
use crate::index::Index;
use crate::json::{j_err, j_ok, jstr, json_arr, json_bool, json_str, parse_json, JVal};
use crate::media;
use crate::store::{fmt_time, now_rfc3339, now_ts, AlbumCollection, ShareItem, Store};

pub(crate) struct App {
    pub data_dir: PathBuf,
    pub fs_root: PathBuf,
    pub store: Store,
    pub index: Arc<Index>,
}

fn ok(body: &str) -> Response { Response::json(200, body) }
fn err(status: u16, msg: &str) -> Response { Response::json(status, &j_err(msg)) }

fn q_get(q: &str, key: &str) -> String {
    for pair in q.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key { return url_decode(v); }
        }
    }
    String::new()
}

fn body_json(body: &[u8]) -> Option<JVal> {
    parse_json(&String::from_utf8_lossy(body))
}

fn unique_push(list: &mut Vec<String>, path: String) {
    if !list.iter().any(|x| x == &path) { list.push(path); }
}

fn first_nonempty(a: String, b: impl FnOnce() -> String) -> String {
    if a.is_empty() { b() } else { a }
}

fn validate_paths(paths: Vec<String>, fs_root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for p in paths {
        if let Some(clean) = media::clean_web_path(&p) {
            if media::resolve_path(&clean, fs_root).is_ok() {
                unique_push(&mut out, clean);
            }
        }
    }
    out
}

fn albums_json(store: &Store) -> String {
    let mut list = store.albums.lock().unwrap().clone();
    list.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    format!("{{\"ok\":true,\"items\":[{}]}}", list.iter().map(|a| a.to_json()).collect::<Vec<_>>().join(","))
}

fn favorites_json(store: &Store) -> String {
    let list = store.favorites.lock().unwrap();
    format!("{{\"ok\":true,\"paths\":[{}]}}", list.iter().map(|p| jstr(p)).collect::<Vec<_>>().join(","))
}

fn shares_json(store: &Store) -> String {
    let list = store.shares.lock().unwrap();
    format!("{{\"ok\":true,\"items\":[{}]}}", list.iter().map(|s| s.to_json()).collect::<Vec<_>>().join(","))
}

fn trash_json(store: &Store) -> String {
    let list = store.trash.lock().unwrap();
    format!("{{\"ok\":true,\"items\":[{}]}}", list.iter().map(|t| t.to_json()).collect::<Vec<_>>().join(","))
}

impl App {
    fn search(&self, q: &str) -> Response {
        let kind = q_get(q, "kind");
        let path = q_get(q, "path");
        let album_path = self.store.album_path.lock().unwrap().clone();
        let mut targets: Vec<(PathBuf, Option<String>)> = Vec::new();
        if !path.trim().is_empty() {
            let clean = match media::clean_web_path(&path) {
                Some(v) => v,
                None => return err(400, "无效的路径"),
            };
            match media::resolve_path(&clean, &self.fs_root) {
                Ok(p) => targets.push((p, Some(clean))),
                Err(e) => return err(400, e),
            }
        } else if !album_path.trim().is_empty() {
            if let Ok(p) = media::resolve_path(&album_path, &self.fs_root) {
                targets.push((p, None));
            }
        } else {
            for (_, mount) in media::volumes(&self.fs_root) {
                if let Ok(p) = media::resolve_path(&mount, &self.fs_root) {
                    targets.push((p, None));
                }
            }
        }
        let mut items = Vec::new();
        const LIMIT: usize = 30000;
        for (root, filter) in targets {
            if items.len() >= LIMIT { break; }
            match self.index.search(&root, &kind, filter.as_deref(), LIMIT - items.len(), &self.fs_root) {
                Ok(found) => items.extend(found),
                Err(e) => return err(500, &e),
            }
        }
        ok(&format!("{{\"ok\":true,\"items\":[{}]}}", items.join(",")))
    }

    fn thumbnail(&self, q: &str) -> Response {
        let path = q_get(q, "path");
        let size = match q_get(q, "size").parse::<i32>().unwrap_or(320) {
            n if n >= 1080 => 1080,
            _ => 320,
        };
        if let Some(bytes) = self.index.thumbnail(&path, size, &self.fs_root) {
            return Response::bytes(200, "image/jpeg", bytes)
                .with_cache("public, max-age=31536000, immutable");
        }
        self.file_response(&path, false)
    }

    fn file_response(&self, path: &str, download: bool) -> Response {
        let abs = match media::resolve_path(path, &self.fs_root) {
            Ok(p) => p,
            Err(e) => return err(400, e),
        };
        let meta = match fs::metadata(&abs) {
            Ok(m) if m.is_file() => m,
            _ => return err(404, "文件不存在"),
        };
        if meta.len() > 220 * 1024 * 1024 {
            return err(413, "文件过大");
        }
        let data = match fs::read(&abs) {
            Ok(d) => d,
            Err(e) => return err(500, &format!("读取失败: {}", e)),
        };
        let name = abs.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
        let mime = media::mime_for(&name);
        let mut r = Response::bytes(200, mime, data).with_cache("private, max-age=600");
        if download {
            r = r.with_header("Content-Disposition", &format!("attachment; filename*=UTF-8''{}", url_encode(&name)));
        }
        r
    }

    fn upload(&self, q: &str, req: &Request) -> Response {
        let target = q_get(q, "path");
        let dir = if target.trim().is_empty() {
            let album_path = self.store.album_path.lock().unwrap().clone();
            let p = if album_path.trim().is_empty() { "/".to_string() } else { album_path };
            match media::resolve_path(&p, &self.fs_root) { Ok(v) => v, Err(e) => return err(400, e) }
        } else {
            match media::resolve_path(&target, &self.fs_root) { Ok(v) => v, Err(e) => return err(400, e) }
        };
        if !dir.is_dir() { return err(400, "目标目录不存在"); }
        let parts = parse_multipart(&req.body, req.header("content-type").unwrap_or(""));
        let mut saved = 0usize;
        for part in parts {
            let Some(filename) = part.filename else { continue; };
            // Keep relative subdirectories from folder uploads, strip unsafe segments
            let rel: String = filename.split('/').filter(|s| !s.is_empty() && *s != "." && *s != "..").collect::<Vec<_>>().join("/");
            if rel.is_empty() { continue; }
            let dest = match media::resolve_path(&rel, &dir) {
                Ok(p) => p,
                Err(_) => continue,
            };
            if let Some(parent) = dest.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let tmp = dest.with_extension(format!("upload_{}.tmp", now_ts()));
            if fs::write(&tmp, &part.data).is_err() { continue; }
            if fs::rename(&tmp, &dest).is_err() { let _ = fs::remove_file(&tmp); continue; }
            self.index.invalidate(&media::web_path_of(&dest, &self.fs_root));
            saved += 1;
        }
        ok(&format!("{{\"ok\":true,\"saved\":{}}}", saved))
    }

    fn handle_albums(&self, req: &Request) -> Response {
        match req.method.as_str() {
            "GET" => ok(&albums_json(&self.store)),
            "POST" => {
                let Some(v) = body_json(&req.body) else { return err(400, "请求格式不正确"); };
                let name = json_str(&v, "name");
                if name.is_empty() { return err(400, "请输入相册名称"); }
                let view = json_str(&v, "view");
                let paths = validate_paths(json_arr(&v, "paths"), &self.fs_root);
                let now = now_rfc3339();
                let rec = AlbumCollection {
                    id: Store::random_id("alb"),
                    name,
                    view: if view.is_empty() { "custom".into() } else { view },
                    cover_path: paths.first().cloned().unwrap_or_default(),
                    paths,
                    created_at: now.clone(),
                    updated_at: now,
                };
                self.store.albums.lock().unwrap().push(rec.clone());
                if let Err(e) = self.store.save_albums() { return err(500, &e); }
                ok(&format!("{{\"ok\":true,\"album\":{},\"items\":[{}]}}", rec.to_json(),
                    self.store.albums.lock().unwrap().iter().map(|a| a.to_json()).collect::<Vec<_>>().join(",")))
            }
            _ => err(405, "请求方法不支持"),
        }
    }

    fn handle_album_add(&self, req: &Request) -> Response {
        if req.method != "POST" { return err(405, "请求方法不支持"); }
        let Some(v) = body_json(&req.body) else { return err(400, "请求格式不正确"); };
        let id = json_str(&v, "id");
        let paths = validate_paths(json_arr(&v, "paths"), &self.fs_root);
        let now = now_rfc3339();
        let mut updated = None;
        {
            let mut list = self.store.albums.lock().unwrap();
            if let Some(a) = list.iter_mut().find(|a| a.id == id) {
                for p in paths {
                    unique_push(&mut a.paths, p);
                }
                if a.cover_path.is_empty() { a.cover_path = a.paths.first().cloned().unwrap_or_default(); }
                a.updated_at = now;
                updated = Some(a.clone());
            }
        }
        let Some(album) = updated else { return err(404, "相册不存在"); };
        if let Err(e) = self.store.save_albums() { return err(500, &e); }
        ok(&format!("{{\"ok\":true,\"album\":{},{}", album.to_json(), &albums_json(&self.store)[1..]))
    }

    fn handle_album_delete(&self, req: &Request) -> Response {
        if req.method != "POST" { return err(405, "请求方法不支持"); }
        let Some(v) = body_json(&req.body) else { return err(400, "请求格式不正确"); };
        let id = json_str(&v, "id");
        let before = self.store.albums.lock().unwrap().len();
        self.store.albums.lock().unwrap().retain(|a| a.id != id);
        if self.store.albums.lock().unwrap().len() == before { return err(404, "相册不存在"); }
        if let Err(e) = self.store.save_albums() { return err(500, &e); }
        ok(&albums_json(&self.store))
    }

    fn handle_favorites(&self, req: &Request) -> Response {
        match req.method.as_str() {
            "GET" => ok(&favorites_json(&self.store)),
            "POST" => {
                let Some(v) = body_json(&req.body) else { return err(400, "请求格式不正确"); };
                let favorite = json_bool(&v, "favorite").unwrap_or(true);
                let mut targets = json_arr(&v, "paths");
                let single = json_str(&v, "path");
                if !single.is_empty() { targets.push(single); }
                let targets = validate_paths(targets, &self.fs_root);
                {
                    let mut list = self.store.favorites.lock().unwrap();
                    for p in targets {
                        if favorite { unique_push(&mut list, p); }
                        else { list.retain(|x| x != &p); }
                    }
                    list.sort();
                }
                if let Err(e) = self.store.save_favorites() { return err(500, &e); }
                ok(&favorites_json(&self.store))
            }
            _ => err(405, "请求方法不支持"),
        }
    }

    fn handle_trash(&self, path: &str, req: &Request) -> Response {
        let Some(sub) = path.strip_prefix("/api/trash/") else { return err(404, "not found"); };
        match (req.method.as_str(), sub) {
            ("GET", "list") => ok(&trash_json(&self.store)),
            ("POST", "restore") => {
                let Some(v) = body_json(&req.body) else { return err(400, "请求格式不正确"); };
                let id = json_str(&v, "id");
                let item = self.store.trash.lock().unwrap().iter().find(|t| t.id == id).cloned();
                match media::restore_from_trash(&id, &self.store, &self.fs_root) {
                    Ok(()) => {
                        if let Some(t) = item { self.index.invalidate(&t.original_path); }
                        ok(&j_ok("已恢复"))
                    }
                    Err(e) => err(400, &e),
                }
            }
            ("POST", "empty") => match media::empty_trash(&self.store) {
                Ok(()) => ok(&j_ok("已清空")),
                Err(e) => err(500, &e),
            },
            ("POST", "file") => {
                let id = q_get(&req.query, "id");
                let item = self.store.trash.lock().unwrap().iter().find(|t| t.id == id).cloned();
                match item {
                    Some(t) => {
                        let _ = fs::remove_file(&t.trash_path);
                        self.store.trash.lock().unwrap().retain(|x| x.id != id);
                        let _ = self.store.save_trash();
                        ok(&j_ok("已删除"))
                    }
                    None => err(404, "项目不存在"),
                }
            }
            _ => err(404, "not found"),
        }
    }

    fn handle_shares(&self, path: &str, req: &Request) -> Response {
        let Some(sub) = path.strip_prefix("/api/share/") else { return err(404, "not found"); };
        match (req.method.as_str(), sub) {
            ("GET", "list") => ok(&shares_json(&self.store)),
            ("POST", "create") => {
                let Some(v) = body_json(&req.body) else { return err(400, "请求格式不正确"); };
                let p = json_str(&v, "path");
                let Some(clean) = media::clean_web_path(&p) else { return err(400, "无效的路径"); };
                let abs = match media::resolve_path(&clean, &self.fs_root) {
                    Ok(a) => a,
                    Err(e) => return err(400, e),
                };
                if !abs.exists() { return err(404, "文件不存在"); }
                let name = json_str(&v, "name");
                let name = if name.is_empty() {
                    abs.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "分享文件".into())
                } else { name };
                let rec = ShareItem {
                    id: Store::random_id("s"),
                    path: clean,
                    name,
                    code: json_str(&v, "code"),
                    expires_at: json_str(&v, "expires_at"),
                    max_views: json_num_or(&v, "max_views", 0),
                    views: 0,
                    created_at: now_rfc3339(),
                };
                self.store.shares.lock().unwrap().push(rec.clone());
                if let Err(e) = self.store.save_shares() { return err(500, &e); }
                ok(&format!("{{\"ok\":true,\"share\":{},\"link\":{},\"items\":[{}]}}",
                    rec.to_json(), jstr(&format!("/s/{}", rec.id)),
                    self.store.shares.lock().unwrap().iter().map(|s| s.to_json()).collect::<Vec<_>>().join(",")))
            }
            ("POST", "update") => {
                let Some(v) = body_json(&req.body) else { return err(400, "请求格式不正确"); };
                let id = json_str(&v, "id");
                let mut found = false;
                {
                    let mut list = self.store.shares.lock().unwrap();
                    if let Some(s) = list.iter_mut().find(|s| s.id == id) {
                        s.code = json_str(&v, "code");
                        s.expires_at = json_str(&v, "expires_at");
                        s.max_views = json_num_or(&v, "max_views", 0);
                        found = true;
                    }
                }
                if !found { return err(404, "分享不存在"); }
                if let Err(e) = self.store.save_shares() { return err(500, &e); }
                ok(&shares_json(&self.store))
            }
            ("POST", "delete") => {
                let Some(v) = body_json(&req.body) else { return err(400, "请求格式不正确"); };
                let id = json_str(&v, "id");
                self.store.shares.lock().unwrap().retain(|s| s.id != id);
                if let Err(e) = self.store.save_shares() { return err(500, &e); }
                ok(&shares_json(&self.store))
            }
            _ => err(404, "not found"),
        }
    }

    fn handle_ai(&self, path: &str, _req: &Request) -> Response {
        let Some(sub) = path.strip_prefix("/api/album-ai/") else { return err(404, "not found"); };
        match sub {
            "status" => ok("{\"ok\":true,\"status\":\"ready\",\"installed\":true,\"message\":\"轻量索引已就绪\"}"),
            "install" | "index" => ok("{\"ok\":true,\"status\":\"ready\",\"message\":\"索引已完成\"}"),
            "people" => ok("{\"ok\":true,\"people\":[]}"),
            "tags" | "places" => ok("{\"ok\":true,\"tags\":[]}"),
            _ => err(404, "not found"),
        }
    }

    fn list_dir(&self, q: &str) -> Response {
        let path = q_get(q, "path");
        let abs = match media::resolve_path(&path, &self.fs_root) {
            Ok(p) => p,
            Err(e) => return err(400, e),
        };
        if path == "/" || path.is_empty() {
            return ok(&media::volumes_json(&self.fs_root));
        }
        let entries = match fs::read_dir(&abs) {
            Ok(e) => e,
            Err(_) => return err(404, "目录不存在"),
        };
        let mut items = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') { continue; }
            let p = entry.path();
            let meta = match entry.metadata() { Ok(m) => m, Err(_) => continue };
            let web = media::web_path_of(&p, &self.fs_root);
            let mt = fmt_time(meta.modified().ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64).unwrap_or_else(now_ts));
            items.push(format!(
                "{{\"name\":{},\"path\":{},\"dir\":{},\"size\":{},\"mod_time\":{},\"volume\":false,\"read_only\":false}}",
                jstr(&name), jstr(&web), meta.is_dir(), meta.len(), jstr(&mt)
            ));
        }
        ok(&format!("{{\"ok\":true,\"items\":[{}]}}", items.join(",")))
    }

    fn handle_file_op(&self, path: &str, req: &Request) -> Response {
        if req.method != "POST" { return err(405, "请求方法不支持"); }
        let Some(v) = body_json(&req.body) else { return err(400, "请求格式不正确"); };
        match path {
            "/api/delete" => {
                let p = json_str(&v, "path");
                match media::move_to_trash(&p, &self.store, &self.fs_root) {
                    Ok(_) => { self.index.invalidate(&p); ok(&j_ok("已移入回收站")) }
                    Err(e) => err(400, &e),
                }
            }
            "/api/mkdir" => {
                let p = json_str(&v, "path");
                let abs = match media::resolve_path(&p, &self.fs_root) { Ok(a) => a, Err(e) => return err(400, e) };
                match fs::create_dir_all(&abs) {
                    Ok(()) => { self.index.invalidate_tree(&p); ok(&j_ok("已创建")) }
                    Err(e) => err(500, &format!("创建失败: {}", e)),
                }
            }
            "/api/rename" => {
                let from = json_str(&v, "path");
                let to = first_nonempty(json_str(&v, "new_path"), || {
                    let name = json_str(&v, "name");
                    if name.is_empty() { String::new() } else {
                        let parent = Path::new(&from).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| "/".into());
                        format!("{}/{}", parent.trim_end_matches('/'), name)
                    }
                });
                if to.is_empty() { return err(400, "缺少目标名称"); }
                let a = match media::resolve_path(&from, &self.fs_root) { Ok(x) => x, Err(e) => return err(400, e) };
                let b = match media::resolve_path(&to, &self.fs_root) { Ok(x) => x, Err(e) => return err(400, e) };
                match fs::rename(&a, &b) {
                    Ok(()) => {
                        self.index.invalidate_tree(&from);
                        self.index.invalidate_tree(&to);
                        ok(&j_ok("已重命名"))
                    }
                    Err(e) => err(500, &format!("重命名失败: {}", e)),
                }
            }
            "/api/move" | "/api/copy" => {
                let from = first_nonempty(json_str(&v, "from"), || json_str(&v, "path"));
                let to_dir = first_nonempty(json_str(&v, "to"), || json_str(&v, "target"));
                if from.is_empty() || to_dir.is_empty() { return err(400, "缺少源或目标路径"); }
                let a = match media::resolve_path(&from, &self.fs_root) { Ok(x) => x, Err(e) => return err(400, e) };
                let b = match media::resolve_path(&to_dir, &self.fs_root) { Ok(x) => x, Err(e) => return err(400, e) };
                let name = a.file_name().unwrap_or_default();
                let dest = if b.is_dir() { b.join(name) } else { b };
                let dest_web = media::web_path_of(&dest, &self.fs_root);
                let result = if path == "/api/copy" { media::copy_recursive(&a, &dest) } else { media::move_recursive(&a, &dest) };
                match result {
                    Ok(()) => {
                        self.index.invalidate_tree(&from);
                        self.index.invalidate_tree(&dest_web);
                        ok(&j_ok("操作完成"))
                    }
                    Err(e) => err(500, &e),
                }
            }
            _ => err(404, "not found"),
        }
    }

    pub(crate) fn handle(&self, req: &Request) -> Response {
        let path = req.path.as_str();
        let q = &req.query;
        if path.starts_with("/api/") {
            return match (req.method.as_str(), path) {
                ("GET" | "POST", "/api/settings") => {
                    if req.method == "POST" {
                        if let Some(v) = body_json(&req.body) {
                            let p = json_str(&v, "album_path");
                            if let Some(clean) = media::clean_web_path(&p) {
                                if media::resolve_path(&clean, &self.fs_root).is_ok() {
                                    if let Err(e) = self.store.set_album_path(&clean) { return err(500, &e); }
                                    self.index.invalidate_tree(&clean);
                                } else { return err(400, "目录不可访问"); }
                            }
                        }
                    }
                    let p = self.store.album_path.lock().unwrap().clone();
                    ok(&format!("{{\"ok\":true,\"album_path\":{}}}", jstr(&p)))
                }
                ("GET", "/api/volumes") => ok(&media::volumes_json(&self.fs_root)),
                ("GET", "/api/me") => ok("{\"ok\":true,\"authenticated\":true,\"username\":\"admin\"}"),
                ("POST", "/api/login") => ok(&j_ok("登录成功")),
                ("GET", "/api/logout") => ok(&j_ok("已退出")),
                ("GET", "/api/tunnel/status") => ok("{\"ok\":true,\"enabled\":false,\"domain\":\"\"}"),
                ("GET", "/api/search") => self.search(&q),
                ("GET", "/api/thumbnail") => self.thumbnail(&q),
                ("GET", "/api/index/status") => {
                    let album_path = self.store.album_path.lock().unwrap().clone();
                    let root = if album_path.trim().is_empty() {
                        self.fs_root.clone()
                    } else {
                        match media::resolve_path(&album_path, &self.fs_root) {
                            Ok(p) => p,
                            Err(e) => return err(400, e),
                        }
                    };
                    ok(&self.index.status_json(&root, &self.fs_root))
                }
                ("POST", "/api/index/rebuild") => {
                    let clear_thumbs = body_json(&req.body)
                        .map(|v| json_bool(&v, "clear_thumbs").unwrap_or(false))
                        .unwrap_or(false);
                    match self.index.rebuild(clear_thumbs) {
                        Ok(()) => ok(&j_ok("索引已重置，下次访问时重建")),
                        Err(e) => err(500, &e),
                    }
                }
                ("GET", "/api/download") => self.file_response(&q_get(&q, "path"), q_get(&q, "download") == "1"),
                ("POST", "/api/upload") => self.upload(&q, req),
                ("GET", "/api/list") => self.list_dir(&q),
                ("GET" | "POST", "/api/albums") => self.handle_albums(req),
                ("POST", "/api/albums/add") => self.handle_album_add(req),
                ("POST", "/api/albums/delete") => self.handle_album_delete(req),
                ("GET" | "POST", "/api/album-favorites") => self.handle_favorites(req),
                ("GET", "/api/album-duplicates") => {
                    let p = q_get(&q, "path");
                    let p = if p.is_empty() { None } else { Some(p.as_str()) };
                    ok(&media::duplicates_json(&self.fs_root, p, &self.fs_root))
                }
                (_, p) if p.starts_with("/api/trash/") => self.handle_trash(p, req),
                (_, p) if p.starts_with("/api/share/") => self.handle_shares(p, req),
                (_, p) if p.starts_with("/api/album-ai/") => self.handle_ai(p, req),
                (_, p) if matches!(p, "/api/delete" | "/api/mkdir" | "/api/rename" | "/api/move" | "/api/copy") =>
                    self.handle_file_op(p, req),
                _ => err(404, "not found"),
            };
        }
        if let Some(id) = path.strip_prefix("/s/") {
            let item = self.store.shares.lock().unwrap().iter().find(|s| s.id == id).cloned();
            let Some(item) = item else { return Response::html(404, "<p>分享不存在</p>"); };
            if !item.expires_at.is_empty() && item.expires_at < now_rfc3339() {
                return Response::html(410, "<p>分享已过期</p>");
            }
            return self.file_response(&item.path, q_get(&q, "download") == "1");
        }
        err(404, "not found")
    }
}

fn json_num_or(v: &JVal, key: &str, default: i64) -> i64 {
    match v.get(key) {
        Some(JVal::Num(n)) => *n as i64,
        Some(JVal::Str(s)) => s.trim().parse::<i64>().unwrap_or(default),
        _ => default,
    }
}
