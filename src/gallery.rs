//! Album and image filesystem operations with strict path validation.

use std::fs;
use std::path::{Component, Path, PathBuf};

pub const MAX_IMAGE_BYTES: usize = 100 * 1024 * 1024;

pub struct Gallery {
    pub root: PathBuf,
}

impl Gallery {
    pub fn new(root: &Path) -> Result<Self, String> {
        fs::create_dir_all(root).map_err(|e| format!("创建相册目录失败: {}", e))?;
        Ok(Gallery {
            root: root.to_path_buf(),
        })
    }

    pub fn albums(&self) -> Result<Vec<String>, String> {
        let mut names = Vec::new();
        let entries = fs::read_dir(&self.root).map_err(|e| format!("获取相册列表失败: {}", e))?;
        for entry in entries.flatten() {
            let path = entry.path();
            // Follow symlinks that point to directories (as documented in settings.html).
            if path.is_dir() {
                if let Some(name) = entry.file_name().to_str() {
                    if !name.starts_with('.') {
                        names.push(name.to_string());
                    }
                }
            }
        }
        names.sort();
        Ok(names)
    }

    pub fn images(&self, album: &str) -> Result<Vec<String>, String> {
        let dir = self.album_dir(album)?;
        let mut names = Vec::new();
        collect_images(&dir, "", &mut names, 0);
        names.sort();
        Ok(names)
    }

    pub fn create_album(&self, name: &str) -> Result<(), &'static str> {
        if name.trim().is_empty() {
            return Err("名称不能为空");
        }
        validate_segment(name)?;
        let path = self.root.join(name);
        if path.exists() {
            return Err("相册已存在");
        }
        fs::create_dir(&path).map_err(|_| "创建失败")?;
        Ok(())
    }

    pub fn delete_album(&self, name: &str) -> Result<(), &'static str> {
        validate_segment(name)?;
        let path = self.root.join(name);
        let meta = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(_) => return Err("目标相册不存在"),
        };
        if meta.file_type().is_symlink() {
            // Never follow symlinks on delete: remove only the link itself.
            if !path.is_dir() {
                return Err("禁止删除非相册目录");
            }
            fs::remove_file(&path).map_err(|_| "删除相册失败")?;
        } else if meta.is_dir() {
            fs::remove_dir_all(&path).map_err(|_| "删除相册失败")?;
        } else {
            return Err("禁止删除非相册目录");
        }
        println!("相册 [{}] 已删除", name);
        Ok(())
    }

    pub fn delete_image(&self, album: &str, image: &str) -> Result<(), &'static str> {
        validate_segment(album)?;
        validate_rel_image(image)?;
        if !is_image_name(image) {
            return Err("文件格式不支持");
        }
        let path = self.image_path(album, image)?;
        match fs::symlink_metadata(&path) {
            Ok(m) if m.file_type().is_file() => {}
            _ => return Err("禁止删除非相册文件"),
        }
        fs::remove_file(&path).map_err(|_| "删除图片失败")?;
        println!("图片 [{}/{}] 已删除", album, image);
        Ok(())
    }

    pub fn save_upload(&self, album: &str, filename: &str, data: &[u8]) -> Result<(), String> {
        validate_segment(album).map_err(|e| e.to_string())?;
        validate_segment(filename).map_err(|e| e.to_string())?;
        if !is_image_name(filename) {
            return Err("仅允许jpg/jpeg/png/gif/webp".into());
        }
        if data.len() > MAX_IMAGE_BYTES {
            return Err("文件过大或格式错误".into());
        }
        if detect_image_mime(data).is_none() {
            return Err("文件不是真实的图片格式".into());
        }
        let dir = self.album_dir(album)?;
        let tmp = dir.join(format!(".~upload_{}_{}.tmp", std::process::id(), filename));
        fs::write(&tmp, data).map_err(|e| format!("打开文件失败 {}", e))?;
        let dest = dir.join(filename);
        fs::rename(&tmp, &dest).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("创建文件失败 {}", e)
        })?;
        Ok(())
    }

    pub fn read_image(&self, album: &str, image: &str) -> Result<(Vec<u8>, &'static str), &'static str> {
        validate_segment(album)?;
        validate_rel_image(image)?;
        if !is_image_name(image) {
            return Err("文件格式不支持");
        }
        let path = self.image_path(album, image)?;
        let data = fs::read(&path).map_err(|_| "图片不存在")?;
        let mime = detect_image_mime(&data).unwrap_or(content_type_for(image));
        Ok((data, mime))
    }

    fn album_dir(&self, album: &str) -> Result<PathBuf, &'static str> {
        validate_segment(album)?;
        let path = self.root.join(album);
        if !path.is_dir() {
            return Err("目标相册不存在");
        }
        Ok(path)
    }

    fn image_path(&self, album: &str, image: &str) -> Result<PathBuf, &'static str> {
        let dir = self.album_dir(album)?;
        validate_rel_image(image)?;
        let path = dir.join(image);
        // Prevent symlink escape outside the album directory.
        if let (Ok(base), Ok(target)) = (fs::canonicalize(&dir), fs::canonicalize(&path)) {
            if !target.starts_with(&base) {
                return Err("非法路径");
            }
        }
        Ok(path)
    }
}

fn collect_images(dir: &Path, prefix: &str, out: &mut Vec<String>, depth: usize) {
    if depth > 16 {
        return;
    }
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let os_name = entry.file_name();
        let name = match os_name.to_str() {
            Some(n) => n,
            None => continue,
        };
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            let sub = if prefix.is_empty() {
                name.to_string()
            } else {
                format!("{}/{}", prefix, name)
            };
            collect_images(&path, &sub, out, depth + 1);
        } else if path.is_file() && is_image_name(name) {
            out.push(if prefix.is_empty() {
                name.to_string()
            } else {
                format!("{}/{}", prefix, name)
            });
        }
    }
}

fn validate_rel_image(s: &str) -> Result<(), &'static str> {
    if s.is_empty() || s.starts_with('/') || s.ends_with('/') || s.contains('\\') || s.contains('\0') {
        return Err("非法路径");
    }
    for part in s.split('/') {
        validate_segment(part)?;
    }
    Ok(())
}

fn validate_segment(s: &str) -> Result<(), &'static str> {
    if s.is_empty() || s == "." || s == ".." {
        return Err("非法路径");
    }
    if s.contains('/') || s.contains('\\') || s.contains('\0') {
        return Err("非法路径");
    }
    if Path::new(s).components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err("非法路径");
    }
    Ok(())
}

pub fn is_image_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".png")
        || lower.ends_with(".gif")
        || lower.ends_with(".webp")
}

fn content_type_for(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".png") {
        "image/png"
    } else if lower.ends_with(".gif") {
        "image/gif"
    } else if lower.ends_with(".webp") {
        "image/webp"
    } else {
        "image/jpeg"
    }
}

/// Detect real image magic bytes (JPEG/PNG/GIF/WEBP), independent of extension.
/// Some legacy photos have mismatched extensions (e.g. PNG bytes named .jpg).
pub fn detect_image_mime(data: &[u8]) -> Option<&'static str> {
    if data.len() >= 3 && data[0] == 0xff && data[1] == 0xd8 && data[2] == 0xff {
        Some("image/jpeg")
    } else if data.len() >= 8 && data[..8] == [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a] {
        Some("image/png")
    } else if data.len() >= 4 && &data[..4] == b"GIF8" {
        Some("image/gif")
    } else if data.len() >= 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_security() {
        assert!(validate_segment("小狗").is_ok());
        assert!(validate_segment("../etc").is_err());
        assert!(validate_segment("..").is_err());
        assert!(validate_segment("a/b").is_err());
        assert!(validate_segment("a\\b").is_err());
        assert!(validate_rel_image("08/IMG_001.jpg").is_ok());
        assert!(validate_rel_image("2022/08/IMG_001.jpg").is_ok());
        assert!(validate_rel_image("../etc/passwd.jpg").is_err());
        assert!(validate_rel_image("/etc/passwd.jpg").is_err());
        assert!(validate_rel_image("a//b.jpg").is_err());
        assert!(validate_rel_image("a\\b.jpg").is_err());
        assert!(is_image_name("A.JPG"));
        assert!(!is_image_name("a.txt"));
    }

    #[test]
    fn recursive_images() {
        let root = std::env::temp_dir().join(format!("pa_recursive_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let album = root.join("2022");
        fs::create_dir_all(album.join("08")).unwrap();
        fs::create_dir_all(album.join("09")).unwrap();
        fs::write(album.join("a.jpg"), b"x").unwrap();
        fs::write(album.join("08/IMG_1.jpg"), b"x").unwrap();
        fs::write(album.join("09/IMG_2.png"), b"x").unwrap();
        fs::write(album.join("09/notes.txt"), b"x").unwrap();
        let g = Gallery::new(&root).unwrap();
        assert_eq!(g.images("2022").unwrap(), vec!["08/IMG_1.jpg", "09/IMG_2.png", "a.jpg"]);
        assert!(g.images("..").is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn magic_checks() {
        assert_eq!(detect_image_mime(&[0xff, 0xd8, 0xff, 0xe0]), Some("image/jpeg"));
        assert_eq!(detect_image_mime(b"hello"), None);
        assert_eq!(detect_image_mime(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0]), Some("image/png"));
        assert_eq!(detect_image_mime(b"GIF89a"), Some("image/gif"));
        assert_eq!(detect_image_mime(b"RIFFxxxxWEBP"), Some("image/webp"));
    }
}
