//! Filesystem helpers for the WanOS album: safe path resolution, media scanning,
//! thumbnails, duplicate detection and trash operations.

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::json::jstr;
use crate::store::{fmt_time, now_ts, Store, TrashItem};

const IMAGE_EXTS: &[&str] = &["jpg", "jpeg", "png", "gif", "webp", "bmp", "heic", "heif", "svg"];
const VIDEO_EXTS: &[&str] = &["mp4", "m4v", "mov", "mkv", "avi", "webm", "flv", "ts", "mts", "m2ts", "strm", "3gp"];
const SKIP_DIRS: &[&str] = &[
    ".git", "@recycle", "$recycle.bin", "system volume information", "node_modules",
    "containerd", "overlay2", ".cache", "lost+found",
];
const SKIP_ROOTS: &[&str] = &[
    "/proc", "/sys", "/dev", "/etc", "/usr", "/bin", "/sbin", "/lib", "/lib64",
    "/boot", "/root", "/opt", "/run", "/var/lib", "/var/log", "/var/cache", "/snap",
];

pub(crate) fn ext_of(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    Path::new(&lower).extension().and_then(|e| e.to_str()).unwrap_or("").to_string()
}

pub(crate) fn is_image(name: &str) -> bool {
    IMAGE_EXTS.contains(&ext_of(name).as_str())
}

pub(crate) fn is_video(name: &str) -> bool {
    VIDEO_EXTS.contains(&ext_of(name).as_str())
}

pub(crate) fn mime_for(name: &str) -> &'static str {
    match ext_of(name).as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "heic" | "heif" => "image/heic",
        "svg" => "image/svg+xml",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "avi" => "video/x-msvideo",
        "flv" => "video/x-flv",
        "ts" | "mts" | "m2ts" => "video/mp2t",
        "3gp" => "video/3gpp",
        "strm" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

pub(crate) fn clean_web_path(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() || raw.contains('\0') || raw.contains('\\') {
        return None;
    }
    if !raw.starts_with('/') { return None; }
    let p = Path::new(raw);
    let mut parts: Vec<&str> = Vec::new();
    for c in p.components() {
        match c {
            Component::RootDir => {},
            Component::Normal(s) => {
                let s = s.to_str()?;
                parts.push(s);
            }
            _ => return None,
        }
    }
    Some(if parts.is_empty() { "/".into() } else { format!("/{}", parts.join("/")) })
}

/// Resolve a device absolute web path to a filesystem path, constrained by `root`.
pub(crate) fn resolve_path(raw: &str, root: &Path) -> Result<PathBuf, &'static str> {
    let cleaned = clean_web_path(raw).ok_or("无效的路径")?;
    let candidate = PathBuf::from(&cleaned);
    let base = if root.as_os_str().is_empty() { PathBuf::from("/") } else { root.to_path_buf() };
    let resolved = if base == Path::new("/") {
        candidate
    } else {
        let rel = candidate.strip_prefix(&base).map_err(|_| "路径超出允许范围")?;
        base.join(rel)
    };
    // Reject symlink escapes when the base is restricted
    if base != Path::new("/") {
        if let (Ok(canon_base), Ok(canon)) = (fs::canonicalize(&base), fs::canonicalize(&resolved)) {
            if !canon.starts_with(&canon_base) {
                return Err("路径超出允许范围");
            }
        } else if !resolved.starts_with(&base) {
            return Err("路径超出允许范围");
        }
    }
    Ok(resolved)
}

pub(crate) fn web_path_of(abs: &Path, root: &Path) -> String {
    let rel = if root.as_os_str().is_empty() || root == Path::new("/") {
        abs.strip_prefix("/").unwrap_or(abs)
    } else {
        abs.strip_prefix(root).unwrap_or(abs)
    };
    let s = rel.to_string_lossy().replace('\\', "/");
    if s.is_empty() { "/".into() } else { format!("/{}", s) }
}

fn mod_time(p: &Path) -> String {
    fs::metadata(p).ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| fmt_time(d.as_secs() as i64))
        .unwrap_or_default()
}

fn skip_dir(abs: &Path, name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if SKIP_DIRS.contains(&lower.as_str()) { return true; }
    let s = abs.to_string_lossy();
    if SKIP_ROOTS.iter().any(|r| s == *r || s.starts_with(&format!("{}/", r))) { return true; }
    s.contains("/containerd/") || s.contains("/docker/overlay2/") || s.contains("/overlay2/")
}

pub(crate) fn item_json(name: &str, web: &str, size: u64, mt: &str, thumb: bool) -> String {
    let thumbnail = if thumb {
        format!(",\"thumbnail\":{}", jstr(&format!("/api/thumbnail?path={}", crate::http_util::url_encode(web))))
    } else {
        String::new()
    };
    format!(
        "{{\"name\":{},\"path\":{},\"dir\":false,\"size\":{},\"mod_time\":{}{}}}",
        jstr(name), jstr(web), size, jstr(mt), thumbnail
    )
}

pub(crate) fn scan_media(root: &Path, mount: &str, kind: &str, limit: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if out.len() >= limit { break; }
        let entries = match fs::read_dir(&dir) { Ok(e) => e, Err(_) => continue };
        for entry in entries.flatten() {
            if out.len() >= limit { break; }
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                if !skip_dir(&path, &name) { stack.push(path); }
                continue;
            }
            let ok_kind = match kind {
                "image" => is_image(&name),
                "video" => is_video(&name),
                _ => is_image(&name) || is_video(&name),
            };
            if !ok_kind || name.starts_with('.') { continue; }
            let meta = match entry.metadata() { Ok(m) if m.is_file() && m.len() > 0 => m, _ => continue };
            let web = web_path_of(&path, root);
            let web = if mount.is_empty() { web } else if web == "/" { mount.to_string() } else { format!("{}{}", mount.trim_end_matches('/'), web) };
            out.push(item_json(&name, &web, meta.len(), &mod_time(&path), true));
        }
    }
    out
}

/// Media mounts derived from /proc/mounts (data partitions only).
pub(crate) fn volumes(fs_root: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Ok(text) = fs::read_to_string("/proc/mounts") {
        for line in text.lines() {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() < 4 { continue; }
            let mount = cols[1].replace("\\040", " ");
            let fstype = cols[2];
            let opts = cols[3];
            if opts.split(',').any(|o| o == "ro") { continue; }
            if !matches!(fstype, "ext2" | "ext3" | "ext4" | "ntfs" | "exfat" | "vfat" | "fuse" | "fuse.mergerfs" | "overlay") { continue; }
            if SKIP_ROOTS.iter().any(|r| mount == *r || mount.starts_with(&format!("{}/", r))) { continue; }
            if mount == "/" || mount.starts_with("/mnt/") || mount.starts_with("/media/") || mount.starts_with("/data") || mount.starts_with("/volume") {
                let name = Path::new(&mount).file_name().map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "系统盘".into());
                if !out.iter().any(|(_, p)| p == &mount) {
                    out.push((name, mount));
                }
            }
        }
    }
    if out.is_empty() {
        out.push(("系统盘".into(), "/".into()));
    }
    let _ = fs_root;
    out
}

pub(crate) fn volumes_json(fs_root: &Path) -> String {
    let items: Vec<String> = volumes(fs_root).iter().map(|(name, path)| {
        format!(
            "{{\"name\":{},\"path\":{},\"mount_path\":{},\"mountpoint\":{},\"mount\":{},\"volume\":true,\"read_only\":false}}",
            jstr(name), jstr(path), jstr(path), jstr(path), jstr(path)
        )
    }).collect();
    format!("{{\"ok\":true,\"volumes\":[{}]}}", items.join(","))
}

fn fnv_hash(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn signature(path: &Path, size: u64) -> String {
    let Ok(mut f) = fs::File::open(path) else { return String::new(); };
    use std::io::Read;
    let mut buf = vec![0u8; 65536];
    let mut h: u64 = 0xcbf29ce484222325 ^ size;
    if let Ok(n) = f.read(&mut buf) {
        for &b in &buf[..n] { h ^= b as u64; h = h.wrapping_mul(0x100000001b3); }
    }
    if size > 65536 {
        use std::io::Seek;
        if f.seek(std::io::SeekFrom::End(-65536)).is_ok() {
            let n = f.read(&mut buf).unwrap_or(0);
            for &b in &buf[..n] { h ^= b as u64; h = h.wrapping_mul(0x100000001b3); }
        }
    }
    format!("{:016x}", h)
}

pub(crate) fn duplicates_json(root: &Path, path: Option<&str>, fs_root: &Path) -> String {
    let start = match path {
        Some(p) if !p.trim().is_empty() => match resolve_path(p, fs_root) {
            Ok(v) => v,
            Err(_) => return "{\"ok\":false,\"error\":\"无效的路径\"}".into(),
        },
        _ => root.to_path_buf(),
    };
    let mut by_size: std::collections::BTreeMap<u64, Vec<(String, String, u64, String)>> = std::collections::BTreeMap::new();
    let mut stack = vec![start];
    let mut scanned = 0usize;
    const LIMIT: usize = 8000;
    while let Some(dir) = stack.pop() {
        if scanned >= LIMIT { break; }
        let entries = match fs::read_dir(&dir) { Ok(e) => e, Err(_) => continue };
        for entry in entries.flatten() {
            if scanned >= LIMIT { break; }
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if p.is_dir() {
                if !skip_dir(&p, &name) { stack.push(p); }
                continue;
            }
            if !(is_image(&name) || is_video(&name)) { continue; }
            let meta = match entry.metadata() { Ok(m) if m.is_file() && m.len() > 0 => m, _ => continue };
            let web = web_path_of(&p, root);
            by_size.entry(meta.len()).or_default().push((name, web, meta.len(), mod_time(&p)));
            scanned += 1;
        }
    }
    let mut groups = Vec::new();
    for (size, cands) in by_size {
        if cands.len() < 2 { continue; }
        let mut by_hash: std::collections::BTreeMap<String, Vec<(String, String, u64, String)>> = std::collections::BTreeMap::new();
        for (name, web, sz, mt) in cands {
            let abs = match resolve_path(&web, fs_root) { Ok(v) => v, Err(_) => continue };
            let sig = signature(&abs, sz);
            if !sig.is_empty() {
                by_hash.entry(sig).or_default().push((name, web, sz, mt));
            }
        }
        for (hash, items) in by_hash {
            if items.len() < 2 { continue; }
            let list: Vec<String> = items.iter().map(|(name, web, sz, mt)| {
                format!("{{\"name\":{},\"path\":{},\"size\":{},\"mod_time\":{},\"hash\":{}}}",
                    jstr(name), jstr(web), sz, jstr(mt), jstr(&hash))
            }).collect();
            groups.push(format!("{{\"hash\":{},\"size\":{},\"items\":[{}]}}", jstr(&hash), size, list.join(",")));
        }
    }
    format!("{{\"ok\":true,\"scanned\":{},\"groups\":[{}]}}", scanned, groups.join(","))
}

pub(crate) fn move_to_trash(web_path: &str, store: &Store, fs_root: &Path) -> Result<TrashItem, String> {
    let abs = resolve_path(web_path, fs_root).map_err(|e| e.to_string())?;
    let meta = fs::metadata(&abs).map_err(|_| "文件不存在".to_string())?;
    if !meta.is_file() { return Err("只能删除文件".into()); }
    let id = Store::random_id("tr");
    let name = abs.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "未命名".into());
    let trash_path = store.data_dir.join("trash").join(format!("{}_{}", id, name));
    fs::rename(&abs, &trash_path).map_err(|e| format!("移动失败: {}", e))?;
    let item = TrashItem {
        id: id.clone(),
        original_path: web_path.to_string(),
        trash_path: trash_path.to_string_lossy().into_owned(),
        name,
        trashed_at: now_ts(),
    };
    {
        let mut list = store.trash.lock().unwrap();
        list.push(item.clone());
    }
    store.save_trash().map_err(|e| { let _ = fs::rename(&trash_path, &abs); e })?;
    Ok(item)
}

pub(crate) fn restore_from_trash(id: &str, store: &Store, fs_root: &Path) -> Result<(), String> {
    let item = {
        let mut list = store.trash.lock().unwrap();
        list.iter().position(|x| x.id == id).map(|i| list.remove(i))
    }.ok_or("回收站项目不存在")?;
    let src = PathBuf::from(&item.trash_path);
    let dst = resolve_path(&item.original_path, fs_root).map_err(|e| e.to_string())?;
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {}", e))?;
    }
    if let Err(e) = fs::rename(&src, &dst) {
        let mut list = store.trash.lock().unwrap();
        list.push(item);
        let _ = store.save_trash();
        return Err(format!("恢复失败: {}", e));
    }
    let _ = store.save_trash();
    Ok(())
}

pub(crate) fn empty_trash(store: &Store) -> Result<(), String> {
    let items: Vec<TrashItem> = store.trash.lock().unwrap().drain(..).collect();
    for item in items {
        let _ = fs::remove_file(&item.trash_path);
    }
    store.save_trash()
}

pub(crate) fn delete_permanent(path: &Path) -> Result<(), String> {
    if path.is_dir() {
        fs::remove_dir_all(path).map_err(|e| format!("删除失败: {}", e))
    } else {
        fs::remove_file(path).map_err(|e| format!("删除失败: {}", e))
    }
}

pub(crate) fn copy_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    if src.is_dir() {
        fs::create_dir_all(dst).map_err(|e| format!("创建目录失败: {}", e))?;
        for entry in fs::read_dir(src).map_err(|e| format!("读取目录失败: {}", e))?.flatten() {
            let name = entry.file_name();
            copy_recursive(&entry.path(), &dst.join(name))?;
        }
        Ok(())
    } else {
        fs::copy(src, dst).map(|_| ()).map_err(|e| format!("复制失败: {}", e))
    }
}

pub(crate) fn move_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    if fs::rename(src, dst).is_ok() { return Ok(()); }
    copy_recursive(src, dst)?;
    delete_permanent(src)
}

pub(crate) fn root_info(root: &Path) -> (u64, String) {
    let t = root.to_string_lossy();
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in t.as_bytes() { h ^= b as u64; h = h.wrapping_mul(0x100000001b3); }
    (h, t.into_owned())
}

pub(crate) fn fnv1a(bytes: &[u8]) -> u64 { fnv_hash(bytes) }
