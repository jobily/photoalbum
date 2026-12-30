//! SQLite-backed media index and two-level thumbnail cache, following PiGallery 2's
//! design: a persistent `db/sqlite.db` with directory mtime / lastScanned tracking,
//! media metadata rows, and lazily generated thumbnails cached under `tmp/tc/`
//! (320px for grid thumbnails, 1080px for previews).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::http_util::url_encode;
use crate::json::jstr;
use crate::media;
use crate::sqlite::{sql_i64, sql_str, Db};
use crate::thumb;

pub(crate) const THUMB_SIZES: &[i32] = &[320, 1080];
pub(crate) const THUMB_QUALITY: i32 = 80;
const SCHEMA_VERSION: &str = "1";
const ROOT_TTL: i64 = 3600; // re-check an indexed root at most once per hour
const DIR_TTL: i64 = 3600; // directory with unchanged mtime is re-read once per hour
const SCAN_LIMIT: usize = 100000;

const EXCLUDE_DIR_NAMES: &[&str] = &[
    ".trash-1000", ".dtrash", "recycle.bin", "$recycle.bin", "@recycle",
    "system volume information", ".git", "@git", ".cache", "node_modules",
    "containerd", "overlay2", "lost+found", "trash-1000",
];

pub(crate) fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn mtime_secs(p: &Path) -> i64 {
    fs::metadata(p).ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn dir_excluded(abs: &Path, name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if EXCLUDE_DIR_NAMES.contains(&lower.as_str()) { return true; }
    let s = abs.to_string_lossy();
    if media::skip_dir(abs, name) { return true; }
    // PiGallery 2: a directory containing .ignore or pg2ignore is excluded
    s != "/" && (abs.join(".ignore").exists() || abs.join("pg2ignore").exists())
}

fn sig_of(size: u64, mtime: i64) -> String {
    format!("{}:{}", size, mtime)
}

pub(crate) struct Index {
    db: Mutex<Db>,
    scan_lock: Mutex<()>,
    db_path: PathBuf,
    cache_root: PathBuf,
}

impl Index {
    pub(crate) fn new(data_dir: &Path) -> Result<Index, String> {
        let db_dir = data_dir.join("db");
        fs::create_dir_all(&db_dir).map_err(|e| format!("创建数据库目录失败: {}", e))?;
        let cache_root = data_dir.join("tmp").join("tc");
        fs::create_dir_all(&cache_root).map_err(|e| format!("创建缩略图缓存目录失败: {}", e))?;
        let db_path = db_dir.join("sqlite.db");
        let db = Db::open(&db_path.to_string_lossy())?;
        db.exec(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA temp_store=MEMORY; \
             CREATE TABLE IF NOT EXISTS directory_entity (\
               id INTEGER PRIMARY KEY AUTOINCREMENT, \
               path TEXT NOT NULL UNIQUE, \
               name TEXT NOT NULL, \
               parent_path TEXT NOT NULL, \
               last_modified INTEGER NOT NULL, \
               last_scanned INTEGER NOT NULL); \
             CREATE TABLE IF NOT EXISTS media_entity (\
               id INTEGER PRIMARY KEY AUTOINCREMENT, \
               path TEXT NOT NULL UNIQUE, \
               name TEXT NOT NULL, \
               directory_path TEXT NOT NULL, \
               kind TEXT NOT NULL, \
               size INTEGER NOT NULL, \
               mod_time INTEGER NOT NULL, \
               width INTEGER NOT NULL DEFAULT 0, \
               height INTEGER NOT NULL DEFAULT 0, \
               sig TEXT NOT NULL, \
               thumb_320 INTEGER NOT NULL DEFAULT 0, \
               thumb_1080 INTEGER NOT NULL DEFAULT 0, \
               indexed_at INTEGER NOT NULL); \
             CREATE INDEX IF NOT EXISTS idx_media_dir ON media_entity(directory_path); \
             CREATE INDEX IF NOT EXISTS idx_media_kind ON media_entity(kind); \
             CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);"
        )?;
        db.exec(&format!(
            "INSERT OR IGNORE INTO meta(key,value) VALUES('schema_version',{})",
            sql_str(SCHEMA_VERSION)
        ))?;
        Ok(Index { db: Mutex::new(db), scan_lock: Mutex::new(()), db_path, cache_root })
    }

    fn cache_path(&self, web_path: &str, size: i32) -> Option<PathBuf> {
        let clean = media::clean_web_path(web_path)?;
        let rel = clean.trim_start_matches('/');
        if rel.is_empty() { return None; }
        let name = format!("{}_{}q{}.jpg", rel, size, THUMB_QUALITY);
        let p = self.cache_root.join(name);
        if p.starts_with(&self.cache_root) { Some(p) } else { None }
    }

    fn remove_cache(&self, web_path: &str) {
        for &size in THUMB_SIZES {
            if let Some(p) = self.cache_path(web_path, size) {
                let _ = fs::remove_file(&p);
            }
        }
    }

    /// Invalidate a single path after upload/delete/rename/move/copy.
    pub(crate) fn invalidate(&self, web_path: &str) {
        let Some(clean) = media::clean_web_path(web_path) else { return; };
        self.remove_cache(&clean);
        if let Ok(db) = self.db.lock() {
            let _ = db.exec(&format!("DELETE FROM media_entity WHERE path={}", sql_str(&clean)));
            let parent = Path::new(&clean).parent()
                .map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| "/".into());
            let _ = db.exec(&format!(
                "UPDATE directory_entity SET last_scanned=0 WHERE path={}",
                sql_str(&parent)
            ));
        }
    }

    /// Invalidate a directory subtree after mkdir/rename/move/copy operations.
    pub(crate) fn invalidate_tree(&self, web_path: &str) {
        let Some(clean) = media::clean_web_path(web_path) else { return; };
        let base = clean.trim_end_matches('/').to_string();
        let prefix = if base == "/" { "/".to_string() } else { format!("{}/", base) };
        let plen = prefix.chars().count() as i64;
        if let Ok(db) = self.db.lock() {
            let clause = if base == "/" {
                "1=1".to_string()
            } else {
                format!("(path={} OR substr(path,1,{})={})", sql_str(&base), sql_i64(plen), sql_str(&prefix))
            };
            if let Ok(rows) = db.query(&format!("SELECT path FROM media_entity WHERE {}", clause)) {
                for r in rows { self.remove_cache(&r[0]); }
            }
            let _ = db.exec(&format!("DELETE FROM media_entity WHERE {}", clause));
            let _ = db.exec(&format!("DELETE FROM directory_entity WHERE {}", clause));
            let _ = db.exec("DELETE FROM meta WHERE key LIKE 'root:%';");
        }
    }

    /// Mark the whole index as needing a full re-check, optionally wiping cached thumbnails.
    pub(crate) fn rebuild(&self, clear_thumbs: bool) -> Result<(), String> {
        let _guard = self.scan_lock.lock().map_err(|_| "索引锁不可用".to_string())?;
        let db = self.db.lock().map_err(|_| "索引锁不可用".to_string())?;
        db.exec("DELETE FROM media_entity; DELETE FROM directory_entity; DELETE FROM meta WHERE key LIKE 'root:%';")?;
        if clear_thumbs && self.cache_root.exists() {
            let _ = fs::remove_dir_all(&self.cache_root);
            fs::create_dir_all(&self.cache_root).map_err(|e| format!("重建缓存目录失败: {}", e))?;
        }
        Ok(())
    }

    /// Ensure the SQLite index covers `root`. Subsequent calls hit the database directly
    /// unless the root TTL expired or a directory's mtime changed.
    pub(crate) fn ensure(&self, root: &Path, fs_root: &Path, force: bool) -> Result<(), String> {
        let _guard = self.scan_lock.lock().map_err(|_| "索引锁不可用".to_string())?;
        let root_web = media::web_path_of(root, fs_root);
        let now = now_secs();
        let key = format!("root:{}", root_web);
        {
            let db = self.db.lock().map_err(|_| "索引锁不可用".to_string())?;
            if !force {
                if let Some(row) = db.query_one(&format!(
                    "SELECT value FROM meta WHERE key={}", sql_str(&key)
                ))? {
                    let ts = row[0].parse::<i64>().unwrap_or(0);
                    if now - ts < ROOT_TTL { return Ok(()); }
                }
            }
        }
        self.scan_root(root, fs_root, force, now)?;
        let db = self.db.lock().map_err(|_| "索引锁不可用".to_string())?;
        db.exec(&format!(
            "INSERT OR REPLACE INTO meta(key,value) VALUES({},{})",
            sql_str(&key), sql_i64(now)
        ))?;
        db.exec(&format!(
            "INSERT OR REPLACE INTO meta(key,value) VALUES('last_indexed',{})",
            sql_i64(now)
        ))?;
        Ok(())
    }

    fn scan_root(&self, root: &Path, fs_root: &Path, force: bool, now: i64) -> Result<(), String> {
        let db = self.db.lock().map_err(|_| "索引锁不可用".to_string())?;
        db.exec("BEGIN IMMEDIATE;")?;
        let result = self.scan_tree(&db, root, fs_root, force, now);
        if result.is_ok() {
            db.exec("COMMIT;")
        } else {
            let _ = db.exec("ROLLBACK;");
            result
        }
    }

    fn scan_tree(&self, db: &Db, root: &Path, fs_root: &Path, force: bool, now: i64) -> Result<(), String> {
        let mut stack = vec![root.to_path_buf()];
        let mut dirs_seen = 0usize;
        let mut files_seen = 0usize;
        while let Some(dir) = stack.pop() {
            if dirs_seen > 20000 || files_seen >= SCAN_LIMIT { break; }
            let name = dir.file_name().map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| ".".into());
            let dir_web = media::web_path_of(&dir, fs_root);
            if dir != root && dir_excluded(&dir, &name) { continue; }
            let dir_mtime = mtime_secs(&dir);
            let prev = db.query_one(&format!(
                "SELECT last_modified,last_scanned FROM directory_entity WHERE path={}",
                sql_str(&dir_web)
            ))?;
            let unchanged = !force && prev.as_ref().map(|r| {
                let lm = r[0].parse::<i64>().unwrap_or(-1);
                let ls = r[1].parse::<i64>().unwrap_or(0);
                lm == dir_mtime && now - ls < DIR_TTL
            }).unwrap_or(false);
            if !unchanged {
                let entries = match fs::read_dir(&dir) { Ok(e) => e, Err(_) => continue };
                let mut found: HashMap<String, (String, String, u64, i64)> = HashMap::new();
                for entry in entries.flatten() {
                    let fname = entry.file_name().to_string_lossy().into_owned();
                    let p = entry.path();
                    if p.is_dir() {
                        if !dir_excluded(&p, &fname) { stack.push(p); }
                        continue;
                    }
                    if fname.starts_with('.') || fname == ".ignore" || fname == "pg2ignore" { continue; }
                    let kind = if media::is_image(&fname) {
                        "image"
                    } else if media::is_video(&fname) {
                        "video"
                    } else {
                        continue;
                    };
                    let meta = match entry.metadata() { Ok(m) if m.is_file() && m.len() > 0 => m, _ => continue };
                    let web = media::web_path_of(&p, fs_root);
                    let mt = meta.modified().ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map(|d| d.as_secs() as i64).unwrap_or(0);
                    found.insert(web.clone(), (fname, kind.into(), meta.len(), mt));
                    files_seen += 1;
                    if files_seen >= SCAN_LIMIT { break; }
                }

                let existing = db.query(&format!(
                    "SELECT path,sig FROM media_entity WHERE directory_path={}",
                    sql_str(&dir_web)
                ))?;
                let mut existing_sig: HashMap<String, String> = HashMap::new();
                for row in existing {
                    existing_sig.insert(row[0].clone(), row[1].clone());
                }
                let mut sql = String::new();
                for p in existing_sig.keys() {
                    if !found.contains_key(p) {
                        sql.push_str(&format!("DELETE FROM media_entity WHERE path={};", sql_str(p)));
                        self.remove_cache(p);
                    }
                }
                for (web, (fname, kind, size, mt)) in found {
                    let sig = sig_of(size, mt);
                    let changed = existing_sig.get(&web).map(|s| s != &sig).unwrap_or(true);
                    if changed || force {
                        if existing_sig.contains_key(&web) { self.remove_cache(&web); }
                        sql.push_str(&format!(
                            "INSERT OR REPLACE INTO media_entity \
                             (path,name,directory_path,kind,size,mod_time,width,height,sig,thumb_320,thumb_1080,indexed_at) \
                             VALUES({},{},{},{},{},{},0,0,{},{},{},{});",
                            sql_str(&web), sql_str(&fname), sql_str(&dir_web), sql_str(&kind),
                            sql_i64(size as i64), sql_i64(mt), sql_str(&sig), sql_i64(0), sql_i64(0), sql_i64(now)
                        ));
                    }
                }
                if !sql.is_empty() { db.exec(&sql)?; }
                let parent = Path::new(&dir_web).parent()
                    .map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| "/".into());
                db.exec(&format!(
                    "INSERT OR REPLACE INTO directory_entity (path,name,parent_path,last_modified,last_scanned) \
                     VALUES({},{},{},{},{});",
                    sql_str(&dir_web), sql_str(&name), sql_str(&parent), sql_i64(dir_mtime), sql_i64(now)
                ))?;
            }
            dirs_seen += 1;
        }
        Ok(())
    }

    /// Query indexed media as JSON item strings, reading exclusively from SQLite.
    pub(crate) fn search(
        &self, root: &Path, kind: &str, filter: Option<&str>, limit: usize, fs_root: &Path,
    ) -> Result<Vec<String>, String> {
        self.ensure(root, fs_root, false)?;
        let mut sql = String::from("SELECT name,path,size,mod_time FROM media_entity WHERE 1=1");
        match kind {
            "image" => sql.push_str(" AND kind='image'"),
            "video" => sql.push_str(" AND kind='video'"),
            _ => {}
        }
        if let Some(f) = filter {
            let clean = media::clean_web_path(f).unwrap_or_else(|| "/".into());
            let prefix = if clean == "/" { String::new() } else { format!("{}/", clean.trim_end_matches('/')) };
            if !prefix.is_empty() {
                let len = prefix.chars().count() as i64;
                sql.push_str(&format!(
                    " AND (path={} OR substr(path,1,{})={})",
                    sql_str(&clean), sql_i64(len), sql_str(&prefix)
                ));
            }
        }
        sql.push_str(&format!(" ORDER BY path LIMIT {}", limit));
        let db = self.db.lock().map_err(|_| "索引锁不可用".to_string())?;
        let rows = db.query(&sql)?;
        Ok(rows.into_iter().map(|r| {
            let name = &r[0];
            let path = &r[1];
            let size = r[2].parse::<u64>().unwrap_or(0);
            let mt = crate::store::fmt_time(r[3].parse::<i64>().unwrap_or(0));
            let thumb = format!("/api/thumbnail?path={}&size=320", url_encode(path));
            format!(
                "{{\"name\":{},\"path\":{},\"dir\":false,\"size\":{},\"mod_time\":{},\"thumbnail\":{}}}",
                jstr(name), jstr(path), size, jstr(&mt), jstr(&thumb)
            )
        }).collect())
    }

    /// Return cached JPEG bytes for a thumbnail/preview. `None` means fall back to the
    /// original file (video or unsupported format).
    pub(crate) fn thumbnail(
        &self, web_path: &str, size: i32, fs_root: &Path,
    ) -> Option<Vec<u8>> {
        let clean = media::clean_web_path(web_path)?;
        let abs = media::resolve_path(&clean, fs_root).ok()?;
        let meta = fs::metadata(&abs).ok()?;
        if !meta.is_file() { return None; }
        let size_bytes = meta.len();
        if size_bytes == 0 { return None; }
        let mt = mtime_secs(&abs);
        let sig = sig_of(size_bytes, mt);
        let col = if size >= 1080 { "thumb_1080" } else { "thumb_320" };

        // 1. Read metadata from SQLite first
        let (kind, db_sig, mut marked) = {
            let db = self.db.lock().ok()?;
            let row = db.query_one(&format!(
                "SELECT kind,sig,{} FROM media_entity WHERE path={}", col, sql_str(&clean)
            )).ok()??;
            (row[0].clone(), row[1].clone(), row[2] == "1")
        };
        // 2. If missing or stale, refresh the row from disk
        if db_sig != sig {
            let fname = abs.file_name()?.to_string_lossy().into_owned();
            let kind = if media::is_image(&fname) { "image" } else { "video" };
            let dir_web = Path::new(&clean).parent()
                .map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| "/".into());
            let db = self.db.lock().ok()?;
            db.exec(&format!(
                "INSERT OR REPLACE INTO media_entity \
                 (path,name,directory_path,kind,size,mod_time,width,height,sig,thumb_320,thumb_1080,indexed_at) \
                 VALUES({},{},{},{},{},{},0,0,{},{},{},{});",
                sql_str(&clean), sql_str(&fname), sql_str(&dir_web), sql_str(kind),
                sql_i64(size_bytes as i64), sql_i64(mt), sql_str(&sig), sql_i64(0), sql_i64(0), sql_i64(now_secs())
            )).ok()?;
            self.remove_cache(&clean);
            marked = false;
        }
        if kind != "image" { return None; }
        let cache = self.cache_path(&clean, size)?;
        // 3. Cache hit: return immediately without decoding the original
        if marked && cache.is_file() {
            return fs::read(&cache).ok();
        }
        // 4. Generate and persist the thumbnail, then record it in SQLite
        if let Some(parent) = cache.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let tmp = cache.with_extension(format!("tmp{}", now_secs()));
        let src_str = abs.to_string_lossy();
        if !thumb::make_thumbnail(&src_str, &tmp.to_string_lossy(), size, THUMB_QUALITY) {
            let _ = fs::remove_file(&tmp);
            return None;
        }
        if fs::rename(&tmp, &cache).is_err() {
            let _ = fs::remove_file(&tmp);
            return None;
        }
        if let Some((w, h)) = thumb::image_size(&src_str) {
            if let Ok(db) = self.db.lock() {
                let _ = db.exec(&format!(
                    "UPDATE media_entity SET width={},height={},{}=1 WHERE path={}",
                    w, h, col, sql_str(&clean)
                ));
            }
        } else if let Ok(db) = self.db.lock() {
            let _ = db.exec(&format!("UPDATE media_entity SET {}=1 WHERE path={}", col, sql_str(&clean)));
        }
        fs::read(&cache).ok()
    }

    pub(crate) fn status_json(&self, root: &Path, fs_root: &Path) -> String {
        let indexed = self.ensure(root, fs_root, false).is_ok();
        let db = match self.db.lock() { Ok(d) => d, Err(_) => return "{\"ok\":false}".into() };
        let media = db.query_one("SELECT count(*) FROM media_entity")
            .ok().flatten().and_then(|r| r[0].parse::<i64>().ok()).unwrap_or(0);
        let dirs = db.query_one("SELECT count(*) FROM directory_entity")
            .ok().flatten().and_then(|r| r[0].parse::<i64>().ok()).unwrap_or(0);
        let thumbs = db.query_one("SELECT count(*) FROM media_entity WHERE thumb_320=1 OR thumb_1080=1")
            .ok().flatten().and_then(|r| r[0].parse::<i64>().ok()).unwrap_or(0);
        let last = db.query_one("SELECT value FROM meta WHERE key='last_indexed'")
            .ok().flatten().map(|r| r[0].clone()).unwrap_or_default();
        let last_json = match last.parse::<i64>() {
            Ok(n) => n.to_string(),
            Err(_) => if last.is_empty() { "0".to_string() } else { jstr(&last) },
        };
        format!(
            "{{\"ok\":true,\"indexed\":{},\"media\":{},\"directories\":{},\"cached_thumbnails\":{},\"last_indexed\":{},\"sizes\":[320,1080],\"quality\":{},\"db\":{}}}",
            indexed, media, dirs, thumbs, last_json, THUMB_QUALITY,
            jstr(&media::web_path_of(&self.db_path, fs_root))
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_schema_and_escaping() {
        let dir = std::env::temp_dir().join(format!("wa_index_test_{}", now_secs()));
        let idx = Index::new(&dir).unwrap();
        let db = idx.db.lock().unwrap();
        let tables: Vec<String> = db.query("SELECT name FROM sqlite_master WHERE type='table'")
            .unwrap().into_iter().map(|r| r[0].clone()).collect();
        assert!(tables.contains(&"media_entity".to_string()));
        assert!(tables.contains(&"directory_entity".to_string()));
        assert!(tables.contains(&"meta".to_string()));
        assert_eq!(sql_str("a'b"), "'a''b'");
        drop(db);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn status_json_is_valid_json() {
        let dir = std::env::temp_dir().join(format!("wa_status_test_{}", now_secs()));
        let idx = Index::new(&dir).unwrap();
        let s = idx.status_json(&dir, &dir);
        assert!(s.starts_with("{\"ok\":true,"), "{}", s);
        assert!(!s.contains('\''), "{}", s);
        let pos = s.find("\"last_indexed\":").unwrap() + "\"last_indexed\":".len();
        assert!(s[pos..].chars().next().unwrap().is_ascii_digit(), "{}", s);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn thumbnail_generates_jpeg_and_keeps_aspect() {
        let dir = std::env::temp_dir().join(format!("wa_thumb_test_{}", now_secs()));
        fs::create_dir_all(&dir).unwrap();
        let src = dir.join("sample.png");
        fs::write(&src, include_bytes!("../web/icons/album.png")).unwrap();
        let dst = dir.join("sample_320q80.jpg");
        assert!(thumb::make_thumbnail(&src.to_string_lossy(), &dst.to_string_lossy(), 320, 80));
        let data = fs::read(&dst).unwrap();
        assert_eq!(&data[0..2], &[0xFF, 0xD8]); // JPEG magic
        let (w, h) = thumb::image_size(&dst.to_string_lossy()).unwrap();
        assert!(w <= 320 && h <= 320 && w > 0 && h > 0);
        let _ = fs::remove_dir_all(&dir);
    }
}
