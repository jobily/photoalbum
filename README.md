# photoalbum

面向家庭 ARM 盒子的相册服务：**零第三方依赖的 Rust 后端 + 原版前端**。仓库包含两套可独立编译运行的程序，均由 GitHub Actions 自动构建为静态二进制并发布到 Releases。

| 程序 | 定位 | 默认端口 | 前端 |
| --- | --- | --- | --- |
| `photoalbum` | 海纳思 / HiNAS `/opt/album/photoalbum` 的 Rust 重写，兼容原 Go 后端的数据与密码哈希 | 8084 | `web/` 原样保留，内嵌进单文件 |
| `wanos-album` | WanOS `/?app=album` 相册前端迁移 + 自包含 Rust 后端，参照 PiGallery 2 的索引与缩略图设计 | 8085 | `wanos-album/web/` 内嵌（含 31 个 PNG 图标） |

两套程序都提供针对以下三台设备的 `musl` 静态二进制（同一 Release 按文件名区分）：

| 文件名前缀 | 设备 | 架构 | Rust target |
| --- | --- | --- | --- |
| `*_wanos_armv7` | 玩客云 wanos（S805） | armv7l | `armv7-unknown-linux-musleabihf` |
| `*_hinas_aarch64` | 比特米盒 HiNAS（S905X） | aarch64 | `aarch64-unknown-linux-musl` |
| `*_wojiayun_aarch64` | 我家云 L1 Pro（RK3328） | aarch64 | `aarch64-unknown-linux-musl` |

## 目录结构

```text
.
├── src/                    # photoalbum Rust 后端（仅 rustc，无 Cargo.toml / crates.io）
│   ├── main.rs             # HTTP 路由与启动参数
│   ├── auth.rs             # bcrypt 密码校验 + HMAC-SHA256 会话 Cookie
│   ├── bcrypt.rs / blowfish_tables.rs
│   ├── gallery.rs          # 相册/图片文件系统操作与路径安全校验
│   ├── http_util.rs        # HTTP 请求解析、multipart、表单与响应
│   └── template.rs         # 内嵌 web/ 前端资源与页面渲染
├── web/                    # 海纳思相册原版前端（album/index/login/settings/upload）
├── wanos-album/
│   ├── src/                # WanOS 相册 Rust 后端（api / index / media / store / thumb / sqlite / json）
│   ├── native/             # 内嵌 sqlite3 amalgamation、stb_image 与 wa_native.c
│   └── web/                # WanOS 相册前端与图标
├── build.sh                # photoalbum 本地构建脚本
└── .github/workflows/build.yml  # 单元测试、三盒子交叉编译与 Release 发布
```

## 快速开始

### 1. 使用预编译二进制

从 [Releases](https://github.com/jobily/photoalbum/releases) 下载对应设备的文件，上传到盒子并赋予执行权限：

```sh
chmod +x photoalbum_hinas_aarch64
./photoalbum_hinas_aarch64 --bind 0.0.0.0 --port 8084 --data /opt/album --uploads /mnt/sda1/photos
```

访问 `http://<盒子IP>:8084`。首次启动会在 `<data>/password.hash` 写入默认密码 `123456` 的 bcrypt 哈希（兼容原 Go 服务的 `$2a$` 格式），登录后可到「设置」页修改密码。

### 2. 本地编译 photoalbum

只需要 `rustc`（不需要 Cargo 或任何 crate）：

```sh
sh build.sh                    # 输出 ./photoalbum，可用 OUT=xxx 指定输出名
# 等价于：
rustc --edition 2021 -O -C strip=symbols src/main.rs -o photoalbum
```

交叉编译静态二进制（需先安装 rustup target）：

```sh
rustup target add aarch64-unknown-linux-musl armv7-unknown-linux-musleabihf
rustc --edition 2021 -O -C strip=symbols -C linker=rust-lld -C link-self-contained=yes \
  --target aarch64-unknown-linux-musl src/main.rs -o photoalbum_hinas_aarch64
```

### 3. 本地编译 wanos-album

先编译内嵌的 SQLite 与缩略图原生目标文件，再链接 Rust 主程序：

```sh
bash wanos-album/native/build.sh /tmp/wa_native_linux
rustc --edition 2021 -O -C strip=symbols wanos-album/src/main.rs \
  -C link-arg=/tmp/wa_native_linux/sqlite3.o \
  -C link-arg=/tmp/wa_native_linux/wa_native.o \
  -C link-arg=-lm -C link-arg=-lpthread -C link-arg=-ldl \
  -o wanos-album
```

启动：

```sh
./wanos-album --bind 0.0.0.0 --port 8085 --data /opt/wanos-album --root / --album-path /mnt/sda1/photos
```

交叉编译 wanos-album 使用 Zig 0.13.0 编译并链接原生对象，完整命令见 `.github/workflows/build.yml`。

## 运行参数

**photoalbum**

```text
usage: photoalbum [--bind 0.0.0.0] [--port 8084] [--data /opt/album] [--uploads /path/to/photos]
```

- `--bind` / `--port`：监听地址与端口，默认 `0.0.0.0:8084`
- `--data`：数据目录，默认 `/opt/album`；密码文件为 `<data>/password.hash`
- `--uploads`（别名 `--photos`）：相册根目录，默认 `<data>/uploads`；可指向外置照片目录

**wanos-album**

```text
usage: wanos-album [--bind 0.0.0.0] [--port 8085] [--data /opt/wanos-album] [--root /] [--album-path /path]
```

- `--bind` / `--port`：监听地址与端口，默认 `0.0.0.0:8085`
- `--data`：数据与索引目录，默认 `/opt/wanos-album`
- `--root`：文件系统访问根，默认 `/`
- `--album-path`：默认相册根路径；不指定时取 `<data>/settings.json` 中的 `album_path`

## 功能说明

### photoalbum

- 密码登录：`bcrypt`（cost 10）校验 + `HMAC-SHA256` 签名的 `HttpOnly` 会话 Cookie（有效期 24 小时），支持在设置页修改密码并写回 `password.hash`
- 相册管理：创建/删除相册、相册内递归列出子目录照片（最多 16 层）、图片上传与删除
- 目录符号链接：支持将外置磁盘目录以软链接方式放进相册根；删除软链接相册只删链接本身，不跟随删除目标目录
- 上传校验：仅接受 `jpg/jpeg/png/gif/webp`，按文件魔数校验真实图片格式，单文件上限 100 MB
- 路径安全：严格校验路径段与相对路径，校验符号链接解析结果不越出相册目录

### wanos-album

- SQLite 媒体索引：`<data>/db/sqlite.db`，`directory_entity` 记录目录 mtime 与 `lastScanned`，`media_entity` 记录媒体元数据与缩略图状态；启动时后台预建索引，目录 mtime 未变时直接读库，避免重复全盘扫描
- 两级缩略图缓存：按需生成 320 / 1080 两级（质量 80），缓存于 `<data>/tmp/tc/`，含 EXIF 方向纠正与文件签名失效检测
- 收藏、相册合集、分享、回收站、重复文件等元数据持久化在 `<data>/*.json`
- 主要接口：`/api/search`、`/api/thumbnail`、`/api/download`、`/api/upload`、`/api/albums*`、`/api/album-favorites`、`/api/album-duplicates`、`/api/trash/*`、`/api/share/*`、`/api/delete`、`/api/index/status`、`/api/index/rebuild`
- 注意：`wanos-album` 未内置登录鉴权，建议仅在内网使用，不要直接暴露到公网

## 构建与测试

`push` 到 `main` 或手动触发 `build-photoalbum` 工作流时，CI 会依次执行：

1. `photoalbum` 单元测试：`rustc --edition 2021 --test src/main.rs`
2. 原生 SQLite + 缩略图目标文件编译：`bash wanos-album/native/build.sh`
3. `wanos-album` 单元测试：`rustc --edition 2021 --test wanos-album/src/main.rs`（链接原生对象）
4. 前端 JS 语法检查：`node --check wanos-album/web/js/common.js` 与 `album.js`
5. 三盒子静态二进制交叉编译（共 6 个产物），汇总发布为 `v1.0-<short-sha>` Release

本地运行单元测试：

```sh
rustc --edition 2021 --test src/main.rs -o photoalbum_tests && ./photoalbum_tests
bash wanos-album/native/build.sh /tmp/wa_native_linux
rustc --edition 2021 --test wanos-album/src/main.rs \
  -C link-arg=/tmp/wa_native_linux/sqlite3.o \
  -C link-arg=/tmp/wa_native_linux/wa_native.o \
  -C link-arg=-lm -C link-arg=-lpthread -C link-arg=-ldl \
  -o wanos_album_tests && ./wanos_album_tests
```

## 许可证

未指定，按仓库默认设置。
