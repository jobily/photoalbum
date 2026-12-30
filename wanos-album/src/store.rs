//! Persistent metadata for the WanOS album (settings, collections, favorites, shares, trash).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::json::{json_arr, json_esc, json_num, json_str, parse_json, jstr, JVal};

pub(crate) fn now_ts() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

pub(crate) fn now_rfc3339() -> String {
    let secs = now_ts();
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z", y, m, d, rem / 3600, (rem % 3600) / 60, rem % 60)
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub(crate) fn fmt_time(secs: i64) -> String {
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    format!("{:04}-{:02}-{:02} {:02}:{:02}", y, m, d, rem / 3600, (rem % 3600) / 60)
}

#[derive(Clone)]
pub(crate) struct AlbumCollection {
    pub id: String,
    pub name: String,
    pub view: String,
    pub paths: Vec<String>,
    pub cover_path: String,
    pub created_at: String,
    pub updated_at: String,
}

impl AlbumCollection {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"id\":{},\"name\":{},\"view\":{},\"paths\":[{}],\"cover_path\":{},\"created_at\":{},\"updated_at\":{}}}",
            jstr(&self.id), jstr(&self.name), jstr(&self.view),
            self.paths.iter().map(|p| jstr(p)).collect::<Vec<_>>().join(","),
            jstr(&self.cover_path), jstr(&self.created_at), jstr(&self.updated_at)
        )
    }

    pub fn from_json(v: &JVal) -> Option<Self> {
        Some(AlbumCollection {
            id: json_str(v, "id"),
            name: json_str(v, "name"),
            view: json_str(v, "view"),
            paths: json_arr(v, "paths"),
            cover_path: json_str(v, "cover_path"),
            created_at: json_str(v, "created_at"),
            updated_at: json_str(v, "updated_at"),
        })
    }
}

#[derive(Clone)]
pub(crate) struct ShareItem {
    pub id: String,
    pub path: String,
    pub name: String,
    pub code: String,
    pub expires_at: String,
    pub max_views: i64,
    pub views: i64,
    pub created_at: String,
}

impl ShareItem {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"id\":{},\"path\":{},\"name\":{},\"code\":{},\"expires_at\":{},\"max_views\":{},\"views\":{},\"created_at\":{},\"link\":{}}}",
            jstr(&self.id), jstr(&self.path), jstr(&self.name), jstr(&self.code),
            jstr(&self.expires_at), self.max_views, self.views, jstr(&self.created_at),
            jstr(&format!("/s/{}", self.id))
        )
    }

    pub fn from_json(v: &JVal) -> Option<Self> {
        Some(ShareItem {
            id: json_str(v, "id"),
            path: json_str(v, "path"),
            name: json_str(v, "name"),
            code: json_str(v, "code"),
            expires_at: json_str(v, "expires_at"),
            max_views: json_num(v, "max_views").unwrap_or(0),
            views: json_num(v, "views").unwrap_or(0),
            created_at: json_str(v, "created_at"),
        })
    }
}

#[derive(Clone)]
pub(crate) struct TrashItem {
    pub id: String,
    pub original_path: String,
    pub trash_path: String,
    pub name: String,
    pub trashed_at: i64,
}

impl TrashItem {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"id\":{},\"original_path\":{},\"trash_path\":{},\"name\":{},\"dir\":false,\"size\":0,\"mod_time\":{},\"trashed_at\":{}}}",
            jstr(&self.id), jstr(&self.original_path), jstr(&self.trash_path),
            jstr(&self.name), jstr(&fmt_time(self.trashed_at)), self.trashed_at
        )
    }

    pub fn from_json(v: &JVal) -> Option<Self> {
        Some(TrashItem {
            id: json_str(v, "id"),
            original_path: json_str(v, "original_path"),
            trash_path: json_str(v, "trash_path"),
            name: json_str(v, "name"),
            trashed_at: json_num(v, "trashed_at").unwrap_or_else(now_ts),
        })
    }
}

pub(crate) struct Store {
    pub(crate) data_dir: PathBuf,
    pub album_path: Mutex<String>,
    pub albums: Mutex<Vec<AlbumCollection>>,
    pub favorites: Mutex<Vec<String>>,
    pub shares: Mutex<Vec<ShareItem>>,
    pub trash: Mutex<Vec<TrashItem>>,
}

fn load_arr(path: &Path, key: &str) -> Vec<JVal> {
    let Ok(s) = fs::read_to_string(path) else { return Vec::new(); };
    let Some(root) = parse_json(&s) else { return Vec::new(); };
    root.get(key).and_then(|v| v.as_arr()).cloned().unwrap_or_default()
}

fn save_file(path: &Path, body: &str) -> Result<(), String> {
    let tmp = path.with_extension("json.tmp");
    let mut f = fs::File::create(&tmp).map_err(|e| format!("写入失败: {}", e))?;
    f.write_all(body.as_bytes()).map_err(|e| format!("写入失败: {}", e))?;
    drop(f);
    fs::rename(&tmp, path).map_err(|e| format!("保存失败: {}", e))
}

impl Store {
    pub fn new(data_dir: &Path, initial_album_path: Option<&str>) -> Result<Self, String> {
        fs::create_dir_all(data_dir).map_err(|e| format!("创建数据目录失败: {}", e))?;
        fs::create_dir_all(data_dir.join("trash")).map_err(|e| format!("创建回收站失败: {}", e))?;
        let settings_path = data_dir.join("settings.json");
        let album_path = if let Some(p) = initial_album_path {
            p.to_string()
        } else if let Ok(s) = fs::read_to_string(&settings_path) {
            parse_json(&s).map(|v| json_str(&v, "album_path")).unwrap_or_default()
        } else {
            String::new()
        };
        let albums = load_arr(&data_dir.join("albums.json"), "items")
            .iter().filter_map(|v| AlbumCollection::from_json(v)).collect();
        let favorites = load_arr(&data_dir.join("favorites.json"), "paths")
            .iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect();
        let shares = load_arr(&data_dir.join("shares.json"), "items")
            .iter().filter_map(|v| ShareItem::from_json(v)).collect();
        let trash = load_arr(&data_dir.join("trash.json"), "items")
            .iter().filter_map(|v| TrashItem::from_json(v)).collect();
        Ok(Store {
            data_dir: data_dir.to_path_buf(),
            album_path: Mutex::new(album_path),
            albums: Mutex::new(albums),
            favorites: Mutex::new(favorites),
            shares: Mutex::new(shares),
            trash: Mutex::new(trash),
        })
    }

    pub fn set_album_path(&self, path: &str) -> Result<(), String> {
        *self.album_path.lock().unwrap() = path.to_string();
        save_file(&self.data_dir.join("settings.json"), &format!("{{\"album_path\":{}}}\n", jstr(path)))
    }

    pub fn save_albums(&self) -> Result<(), String> {
        let list = self.albums.lock().unwrap();
        let body = format!("{{\"items\":[{}]}}\n", list.iter().map(|a| a.to_json()).collect::<Vec<_>>().join(","));
        save_file(&self.data_dir.join("albums.json"), &body)
    }

    pub fn save_favorites(&self) -> Result<(), String> {
        let list = self.favorites.lock().unwrap();
        let body = format!("{{\"paths\":[{}]}}\n", list.iter().map(|p| jstr(p)).collect::<Vec<_>>().join(","));
        save_file(&self.data_dir.join("favorites.json"), &body)
    }

    pub fn save_shares(&self) -> Result<(), String> {
        let list = self.shares.lock().unwrap();
        let body = format!("{{\"items\":[{}]}}\n", list.iter().map(|s| s.to_json()).collect::<Vec<_>>().join(","));
        save_file(&self.data_dir.join("shares.json"), &body)
    }

    pub fn save_trash(&self) -> Result<(), String> {
        let list = self.trash.lock().unwrap();
        let body = format!("{{\"items\":[{}]}}\n", list.iter().map(|t| t.to_json()).collect::<Vec<_>>().join(","));
        save_file(&self.data_dir.join("trash.json"), &body)
    }

    pub fn random_id(prefix: &str) -> String {
        let ts = now_ts() as u64;
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.subsec_nanos() as u64).unwrap_or(0);
        let mut x = ts.wrapping_mul(6364136223846793005) ^ nanos.wrapping_mul(1442695040888963407);
        let mut out = String::with_capacity(12);
        const CHARS: &[u8] = b"0123456789abcdef";
        for _ in 0..8 {
            x ^= x << 13; x ^= x >> 7; x ^= x << 17;
            out.push(CHARS[(x & 0xf) as usize] as char);
        }
        format!("{}_{}", prefix, out)
    }
}

pub(crate) fn j_esc(s: &str) -> String { json_esc(s) }
