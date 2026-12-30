//! Rust backend for 海纳思相册 (original frontend preserved verbatim).
//! Zero third-party dependencies; single static binary for ARM/Linux & Windows.

mod auth;
mod bcrypt;
mod blowfish_tables;
mod gallery;
mod http_util;
mod template;

use auth::Auth;
use gallery::Gallery;
use http_util::{parse_form, parse_multipart, read_request, url_encode, Request, Response};
use std::env;
use std::io::Write;
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

struct Args {
    port: u16,
    bind: String,
    data: PathBuf,
    uploads: Option<PathBuf>,
}

fn parse_args() -> Args {
    let mut args = Args {
        port: 8084,
        bind: "0.0.0.0".into(),
        data: PathBuf::from("/opt/album"),
        uploads: None,
    };
    let mut it = env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--port" => {
                if let Some(v) = it.next() {
                    args.port = v.parse().unwrap_or_else(|_| {
                        eprintln!("invalid --port: {}", v);
                        std::process::exit(2);
                    });
                }
            }
            "--bind" => {
                if let Some(v) = it.next() {
                    args.bind = v;
                }
            }
            "--data" => {
                if let Some(v) = it.next() {
                    args.data = PathBuf::from(v);
                }
            }
            "--uploads" | "--photos" => {
                if let Some(v) = it.next() {
                    args.uploads = Some(PathBuf::from(v));
                }
            }
            "-h" | "--help" => {
                println!(
                    "usage: photoalbum [--bind 0.0.0.0] [--port 8084] [--data /opt/album] [--uploads /path/to/photos]"
                );
                std::process::exit(0);
            }
            other => {
                eprintln!("unknown option: {}", other);
                std::process::exit(2);
            }
        }
    }
    args
}

fn main() {
    let args = parse_args();
    let auth = Arc::new(Mutex::new(Auth::new(&args.data).unwrap_or_else(|e| {
        eprintln!("{}", e);
        std::process::exit(1);
    })));
    let uploads_root = args
        .uploads
        .clone()
        .unwrap_or_else(|| args.data.join("uploads"));
    let gallery = Arc::new(Gallery::new(&uploads_root).unwrap_or_else(|e| {
        eprintln!("{}", e);
        std::process::exit(1);
    }));
    let addr = format!("{}:{}", args.bind, args.port);
    let listener = TcpListener::bind(&addr).unwrap_or_else(|e| {
        eprintln!("绑定 {} 失败: {}", addr, e);
        std::process::exit(1);
    });
    println!("PhotoAlbum (Rust) running at http://{}", addr);
    for stream in listener.incoming() {
        let mut stream = match stream {
            Ok(s) => s,
            Err(_) => continue,
        };
        let auth = Arc::clone(&auth);
        let gallery = Arc::clone(&gallery);
        std::thread::spawn(move || {
            let resp = match read_request(&mut stream) {
                Some(req) => handle(&req, &auth, &gallery),
                None => Response::text(400, "表单解析失败"),
            };
            let bytes = resp.serialize();
            let _ = stream.write_all(&bytes);
            let _ = stream.flush();
        });
    }
}

fn handle(req: &Request, auth: &Mutex<Auth>, gallery: &Gallery) -> Response {
    let path = req.path.as_str();
    let method = req.method.as_str();

    if method != "GET" && method != "POST" {
        return Response::text(405, "仅支持POST请求");
    }

    if let Some((bytes, ctype)) = template::asset(path) {
        return Response::bytes(200, ctype, bytes.to_vec()).with_cache("public, max-age=86400");
    }

    if path == "/login" {
        return match method {
            "GET" => Response::html(200, template::render_login(None)),
            "POST" => {
                let form = parse_form(&req.body);
                let password = form.get("password").map(|s| s.as_str()).unwrap_or("");
                let guard = match auth.lock() { Ok(g) => g, Err(_) => return Response::text(500, "服务器内部错误") };
                if guard.check_password(password) {
                    Response::redirect("/").with_cookie(guard.make_cookie())
                } else {
                    Response::html(200, template::render_login(Some("密码错误，请重新输入")))
                }
            }
            _ => Response::text(405, "仅支持POST请求"),
        };
    }

    if path == "/logout" {
        return Response::redirect("/login").with_cookie(Auth::clear_cookie());
    }

    {
        let guard = match auth.lock() { Ok(g) => g, Err(_) => return Response::text(500, "服务器内部错误") };
        if !guard.valid_cookie(req.header("cookie")) {
            return Response::redirect("/login");
        }
    }

    match (method, path) {
        ("GET", "/") => match gallery.albums() {
            Ok(albums) => Response::html(200, template::render_index(&albums)),
            Err(e) => Response::text(500, e),
        },
        ("GET", "/up") | ("GET", "/upload") => match gallery.albums() {
            Ok(albums) => Response::html(200, template::render_upload(&albums)),
            Err(e) => Response::text(500, e),
        },
        ("GET", "/settings") => Response::html(200, template::render_settings(None)),
        ("POST", "/create") => {
            let form = parse_form(&req.body);
            let name = form.get("albumName").map(|s| s.as_str()).unwrap_or("");
            match gallery.create_album(name) {
                Ok(()) => Response::redirect("/"),
                Err(e) => Response::text(400, e),
            }
        }
        ("POST", "/delete-album") => {
            let form = parse_form(&req.body);
            let name = form.get("albumName").map(|s| s.as_str()).unwrap_or("");
            match gallery.delete_album(name) {
                Ok(()) => Response::redirect("/"),
                Err(e) => Response::text(400, e),
            }
        }
        ("POST", "/delete-image") => {
            let form = parse_form(&req.body);
            let album = form.get("albumName").map(|s| s.as_str()).unwrap_or("");
            let image = form.get("imageName").map(|s| s.as_str()).unwrap_or("");
            match gallery.delete_image(album, image) {
                Ok(()) => Response::redirect(&format!("/album/{}", url_encode(album))),
                Err(e) => Response::text(400, e),
            }
        }
        ("POST", "/update-password") => {
            let form = parse_form(&req.body);
            let cur = form.get("currentPassword").map(|s| s.as_str()).unwrap_or("");
            let new = form.get("newPassword").map(|s| s.as_str()).unwrap_or("");
            let confirm = form.get("confirmPassword").map(|s| s.as_str()).unwrap_or("");
            let mut guard = match auth.lock() { Ok(g) => g, Err(_) => return Response::text(500, "服务器内部错误") };
            match guard.update_password(cur, new, confirm) {
                Ok(()) => Response::redirect("/login").with_cookie(Auth::clear_cookie()),
                Err(e) => Response::html(200, template::render_settings(Some(e))),
            }
        }
        ("POST", "/upload") => {
            let ctype = req.header("content-type").unwrap_or("");
            let parts = parse_multipart(&req.body, ctype);
            let mut folder = String::new();
            let mut files: Vec<(String, Vec<u8>)> = Vec::new();
            for part in parts {
                if part.name == "folder" {
                    folder = String::from_utf8_lossy(&part.data).trim().to_string();
                } else if part.name == "pictures" {
                    if let Some(name) = part.filename {
                        if !name.is_empty() {
                            files.push((name, part.data));
                        }
                    }
                }
            }
            if files.is_empty() {
                return Response::text(400, "未选择文件");
            }
            for (name, data) in &files {
                if let Err(e) = gallery.save_upload(&folder, name, data) {
                    return Response::text(400, e);
                }
            }
            Response::redirect(&format!("/album/{}", url_encode(&folder)))
        }
        ("GET", p) if p.starts_with("/album/") => {
            let name = &p["/album/".len()..];
            match gallery.images(name) {
                Ok(images) => Response::html(200, template::render_album(name, &images)),
                Err(_) => Response::redirect("/"),
            }
        }
        ("GET", p) if p.starts_with("/uploads/") => {
            let rest = &p["/uploads/".len()..];
            if let Some((album, image)) = rest.split_once('/') {
                match gallery.read_image(album, image) {
                    Ok((data, mime)) => Response::bytes(200, mime, data)
                        .with_cache("private, max-age=3600"),
                    Err(_) => Response::text(404, "图片不存在"),
                }
            } else {
                Response::html(404, template::page_not_found())
            }
        }
        ("GET", _) => Response::html(404, template::page_not_found()),
        ("POST", _) => Response::text(405, "仅支持POST请求"),
        _ => Response::text(405, "仅支持POST请求"),
    }
}
