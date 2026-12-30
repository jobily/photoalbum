//! WanOS Album (Rust) - self-contained backend preserving the original WanOS album frontend.
#![allow(dead_code)]

mod api;
mod http_util;
mod index;
mod json;
mod media;
mod sqlite;
mod store;
mod thumb;

use std::fs;
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;

use api::App;
use http_util::{read_request, Response};
use store::Store;

const INDEX_HTML: &str = include_str!("../web/index.html");
const ALBUM_CSS: &str = include_str!("../web/css/album.css");
const COMMON_JS: &str = include_str!("../web/js/common.js");
const ALBUM_JS: &str = include_str!("../web/js/album.js");
const ICON_ALBUM: &[u8] = include_bytes!("../web/icons/album.png");
const ICON_FILTER: &[u8] = include_bytes!("../web/icons/album-filter.png");
const ICON_LIGHTBOX_ADD: &[u8] = include_bytes!("../web/icons/album-lightbox-add.png");
const ICON_LIGHTBOX_DELETE: &[u8] = include_bytes!("../web/icons/album-lightbox-delete.png");
const ICON_LIGHTBOX_DOWNLOAD: &[u8] = include_bytes!("../web/icons/album-lightbox-download.png");
const ICON_LIGHTBOX_FAVORITE: &[u8] = include_bytes!("../web/icons/album-lightbox-favorite.png");
const ICON_LIGHTBOX_INFO: &[u8] = include_bytes!("../web/icons/album-lightbox-info.png");
const ICON_LIGHTBOX_MORE: &[u8] = include_bytes!("../web/icons/album-lightbox-more.png");
const ICON_LIGHTBOX_SHARE: &[u8] = include_bytes!("../web/icons/album-lightbox-share.png");
const ICON_MEDIA_VIDEO: &[u8] = include_bytes!("../web/icons/album-media-video.png");
const ICON_NAV_ALL: &[u8] = include_bytes!("../web/icons/album-nav-all-categories.png");
const ICON_NAV_DUPLICATE: &[u8] = include_bytes!("../web/icons/album-nav-duplicate.png");
const ICON_NAV_FAVORITE: &[u8] = include_bytes!("../web/icons/album-nav-favorite.png");
const ICON_NAV_FOLDER: &[u8] = include_bytes!("../web/icons/album-nav-folder.png");
const ICON_NAV_GALLERY: &[u8] = include_bytes!("../web/icons/album-nav-gallery.png");
const ICON_NAV_MEDIA_TYPE: &[u8] = include_bytes!("../web/icons/album-nav-media-type.png");
const ICON_NAV_PEOPLE: &[u8] = include_bytes!("../web/icons/album-nav-people.png");
const ICON_NAV_PLACES: &[u8] = include_bytes!("../web/icons/album-nav-places.png");
const ICON_NAV_SETTINGS: &[u8] = include_bytes!("../web/icons/album-nav-settings.png");
const ICON_NAV_TAGS: &[u8] = include_bytes!("../web/icons/album-nav-tags.png");
const ICON_NAV_TIME: &[u8] = include_bytes!("../web/icons/album-nav-time.png");
const ICON_NAV_TRASH: &[u8] = include_bytes!("../web/icons/album-nav-trash.png");
const ICON_DESKTOP_ALBUM: &[u8] = include_bytes!("../web/icons/desktop-album.png");
const ICON_DISK_HDD: &[u8] = include_bytes!("../web/icons/disk-mobile-hdd.png");
const ICON_DISK_TF: &[u8] = include_bytes!("../web/icons/disk-tf-card.png");
const ICON_DISK_USB: &[u8] = include_bytes!("../web/icons/disk-usb-drive.png");
const ICON_INFO: &[u8] = include_bytes!("../web/icons/info.png");
const ICON_MAXIMIZE: &[u8] = include_bytes!("../web/icons/maximize.png");
const ICON_REFRESH: &[u8] = include_bytes!("../web/icons/refresh.png");
const ICON_RESTORE: &[u8] = include_bytes!("../web/icons/restore.png");
const ICON_SETTINGS: &[u8] = include_bytes!("../web/icons/settings.png");

fn asset(name: &str) -> Option<(&'static [u8], &'static str)> {
    match name {
        "/css/album.css" => Some((ALBUM_CSS.as_bytes(), "text/css; charset=utf-8")),
        "/js/common.js" => Some((COMMON_JS.as_bytes(), "text/javascript; charset=utf-8")),
        "/js/album.js" => Some((ALBUM_JS.as_bytes(), "text/javascript; charset=utf-8")),
        "/icons/album.png" => Some((ICON_ALBUM, "image/png")),
        "/icons/album-filter.png" => Some((ICON_FILTER, "image/png")),
        "/icons/album-lightbox-add.png" => Some((ICON_LIGHTBOX_ADD, "image/png")),
        "/icons/album-lightbox-delete.png" => Some((ICON_LIGHTBOX_DELETE, "image/png")),
        "/icons/album-lightbox-download.png" => Some((ICON_LIGHTBOX_DOWNLOAD, "image/png")),
        "/icons/album-lightbox-favorite.png" => Some((ICON_LIGHTBOX_FAVORITE, "image/png")),
        "/icons/album-lightbox-info.png" => Some((ICON_LIGHTBOX_INFO, "image/png")),
        "/icons/album-lightbox-more.png" => Some((ICON_LIGHTBOX_MORE, "image/png")),
        "/icons/album-lightbox-share.png" => Some((ICON_LIGHTBOX_SHARE, "image/png")),
        "/icons/album-media-video.png" => Some((ICON_MEDIA_VIDEO, "image/png")),
        "/icons/album-nav-all-categories.png" => Some((ICON_NAV_ALL, "image/png")),
        "/icons/album-nav-duplicate.png" => Some((ICON_NAV_DUPLICATE, "image/png")),
        "/icons/album-nav-favorite.png" => Some((ICON_NAV_FAVORITE, "image/png")),
        "/icons/album-nav-folder.png" => Some((ICON_NAV_FOLDER, "image/png")),
        "/icons/album-nav-gallery.png" => Some((ICON_NAV_GALLERY, "image/png")),
        "/icons/album-nav-media-type.png" => Some((ICON_NAV_MEDIA_TYPE, "image/png")),
        "/icons/album-nav-people.png" => Some((ICON_NAV_PEOPLE, "image/png")),
        "/icons/album-nav-places.png" => Some((ICON_NAV_PLACES, "image/png")),
        "/icons/album-nav-settings.png" => Some((ICON_NAV_SETTINGS, "image/png")),
        "/icons/album-nav-tags.png" => Some((ICON_NAV_TAGS, "image/png")),
        "/icons/album-nav-time.png" => Some((ICON_NAV_TIME, "image/png")),
        "/icons/album-nav-trash.png" => Some((ICON_NAV_TRASH, "image/png")),
        "/icons/desktop-album.png" => Some((ICON_DESKTOP_ALBUM, "image/png")),
        "/icons/disk-mobile-hdd.png" => Some((ICON_DISK_HDD, "image/png")),
        "/icons/disk-tf-card.png" => Some((ICON_DISK_TF, "image/png")),
        "/icons/disk-usb-drive.png" => Some((ICON_DISK_USB, "image/png")),
        "/icons/info.png" => Some((ICON_INFO, "image/png")),
        "/icons/maximize.png" => Some((ICON_MAXIMIZE, "image/png")),
        "/icons/refresh.png" => Some((ICON_REFRESH, "image/png")),
        "/icons/restore.png" => Some((ICON_RESTORE, "image/png")),
        "/icons/settings.png" => Some((ICON_SETTINGS, "image/png")),
        _ => None,
    }
}

struct Args {
    bind: String,
    port: u16,
    data: PathBuf,
    root: PathBuf,
    album_path: Option<String>,
}

fn parse_args() -> Args {
    let mut args = Args {
        bind: "0.0.0.0".into(),
        port: 8085,
        data: PathBuf::from("/opt/wanos-album"),
        root: PathBuf::from("/"),
        album_path: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--bind" => { if let Some(v) = it.next() { args.bind = v; } }
            "--port" => { if let Some(v) = it.next() { args.port = v.parse().unwrap_or(8085); } }
            "--data" => { if let Some(v) = it.next() { args.data = PathBuf::from(v); } }
            "--root" => { if let Some(v) = it.next() { args.root = PathBuf::from(v); } }
            "--album-path" => { args.album_path = it.next(); }
            "-h" | "--help" => {
                println!("usage: wanos-album [--bind 0.0.0.0] [--port 8085] [--data /opt/wanos-album] [--root /] [--album-path /path]");
                std::process::exit(0);
            }
            _ => {}
        }
    }
    args
}

fn main() {
    let args = parse_args();
    let store = Store::new(&args.data, args.album_path.as_deref()).unwrap_or_else(|e| {
        eprintln!("{}", e);
        std::process::exit(1);
    });
    let db_index = Arc::new(index::Index::new(&args.data).unwrap_or_else(|e| {
        eprintln!("初始化 SQLite 索引失败: {}", e);
        std::process::exit(1);
    }));
    let app = Arc::new(App {
        data_dir: args.data.clone(),
        fs_root: args.root.clone(),
        store,
        index: db_index.clone(),
    });
    let listener = TcpListener::bind(format!("{}:{}", args.bind, args.port)).unwrap_or_else(|e| {
        eprintln!("绑定端口失败 {}:{}: {}", args.bind, args.port, e);
        std::process::exit(1);
    });
    // Pre-build the SQLite index in the background so the first gallery load is instant.
    {
        let idx = db_index.clone();
        let root = args.album_path.as_deref()
            .and_then(|p| media::resolve_path(p, &args.root).ok())
            .unwrap_or_else(|| args.root.clone());
        let fs_root = args.root.clone();
        thread::spawn(move || match idx.ensure(&root, &fs_root, false) {
            Ok(()) => println!("SQLite media index ready for {}", root.display()),
            Err(e) => eprintln!("预建媒体索引失败: {}", e),
        });
    }
    println!("WanOS Album (Rust) listening on http://{}:{}", args.bind, args.port);
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue; };
        let app = app.clone();
        thread::spawn(move || {
            let Some(req) = read_request(&mut stream) else { return; };
            let resp = match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/") | ("GET", "/index.html") => Response::html(200, INDEX_HTML),
                ("GET", p) => match asset(p) {
                    Some((bytes, ct)) => Response::bytes(200, ct, bytes.to_vec()).with_cache("public, max-age=3600"),
                    None => app.handle(&req),
                },
                _ => app.handle(&req),
            };
            let out = resp.serialize();
            let _ = std::io::Write::write_all(&mut stream, &out);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn frontend_is_embedded() {
        assert!(INDEX_HTML.contains("albumDialog"));
        assert!(INDEX_HTML.contains("js/album.js"));
        assert!(ALBUM_CSS.contains(".album-box"));
        assert!(COMMON_JS.contains("const api ="));
        assert!(ALBUM_JS.contains("async function loadAlbum"));
        assert_eq!(ALBUM_JS.contains("openAppAddDialog"), false);
        assert!(!ALBUM_CSS.contains("/css/icons/"));
        assert!(ALBUM_JS.contains(r##"if ($("#musicAudio"))"##));
        assert!(COMMON_JS.contains("function escapeHTML"));
        assert!(COMMON_JS.contains("async function openPathPicker"));
    }

    #[test]
    fn mime_and_paths() {
        assert_eq!(media::mime_for("a.JPG"), "image/jpeg");
        assert_eq!(media::mime_for("b.webp"), "image/webp");
        assert_eq!(media::mime_for("c.mp4"), "video/mp4");
        assert!(media::is_image("x.HEIC"));
        assert!(media::is_video("y.MKV"));
        assert_eq!(media::clean_web_path("/mnt/sda1/照片/a.jpg"), Some("/mnt/sda1/照片/a.jpg".into()));
        assert_eq!(media::clean_web_path("/a/../b"), None);
        assert_eq!(media::clean_web_path("relative/path"), None);
        assert!(media::resolve_path("/mnt/data", Path::new("/mnt")).is_ok());
        assert!(media::resolve_path("/etc/passwd", Path::new("/mnt")).is_err());
        assert_eq!(media::web_path_of(Path::new("/mnt/sda1/photos/a.jpg"), Path::new("/mnt/sda1")), "/mnt/sda1/photos/a.jpg");
    }

    #[test]
    fn json_roundtrip() {
        let v = json::parse_json("{\"ok\":true,\"name\":\"相册\",\"paths\":[\"/mnt/a\",\"/mnt/b\"],\"n\":10}")
            .expect("parse");
        assert_eq!(json::json_str(&v, "name"), "相册");
        assert_eq!(json::json_arr(&v, "paths"), vec!["/mnt/a", "/mnt/b"]);
        assert_eq!(json::json_num(&v, "n"), Some(10));
        assert_eq!(json::json_bool(&v, "ok"), Some(true));
    }

    #[test]
    fn store_persists_albums_and_favorites() {
        let dir = std::env::temp_dir().join(format!("wanos_album_test_{}", store::now_ts()));
        let st = Store::new(&dir, Some("/mnt/photos")).unwrap();
        assert_eq!(*st.album_path.lock().unwrap(), "/mnt/photos");
        st.set_album_path("/mnt/pics").unwrap();
        st.albums.lock().unwrap().push(store::AlbumCollection {
            id: "alb_1".into(), name: "旅行".into(), view: "custom".into(),
            paths: vec!["/mnt/pics/a.jpg".into()], cover_path: "/mnt/pics/a.jpg".into(),
            created_at: "2026-01-01T00:00:00Z".into(), updated_at: "2026-01-01T00:00:00Z".into(),
        });
        st.save_albums().unwrap();
        *st.favorites.lock().unwrap() = vec!["/mnt/pics/a.jpg".into()];
        st.save_favorites().unwrap();
        let reopened = Store::new(&dir, None).unwrap();
        assert_eq!(*reopened.album_path.lock().unwrap(), "/mnt/pics");
        assert_eq!(reopened.albums.lock().unwrap()[0].name, "旅行");
        assert_eq!(reopened.favorites.lock().unwrap().len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }
}
