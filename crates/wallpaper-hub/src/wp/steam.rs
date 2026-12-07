// SPDX-License-Identifier: MIT
//
//! Steam 原生 QR 登录 + 创意工坊下载。
//!
//! 不依赖 Steam 客户端，也不使用 SteamCMD：
//!
//! 1. `LoginBuilder::with_qr()` 向 Steam 申请一个登录二维码；
//! 2. 界面直接渲染 QR，用 Steam 手机 App（Steam Guard → 扫描二维码）确认；
//! 3. 登录成功后只保存 **refresh token**（`~/.local/share/wallpaper-hub/steam_token.json`，
//!    权限 0600），密码和 Steam Guard 从不经过本程序；
//! 4. 之后的下载用 token 登录 Steam 客户端协议，直接从 Steam CDN 拉取工坊内容。
//!
//! 下载先落在隔离目录，通过结构校验后才移进壁纸库。`application` / `web` 类型、
//! 可执行文件、脚本、压缩包、符号链接一律不导入 —— 自研内核本来也不播这些类型。

use std::fs::{self, File};
use std::io::{Cursor, Read};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cosmic::iced::Subscription;
use cosmic::iced::futures::{self, SinkExt};
use prost::Message as _;
use steamroom::cdn::CdnClient;
use steamroom::depot::manifest::DepotManifest;
use steamroom::depot::{AppId, CellId, DepotId, ManifestId};
use steamroom_client::download::{CdnChunkFetcher, DepotJob};
use steamroom_client::event::DownloadEvent;
use steamroom_client::login::LoginBuilder;
use tokio::sync::mpsc::UnboundedSender;

use crate::app::Message;
use crate::wp::native;

/// Wallpaper Engine 的 Steam appid。
pub const APPID: u32 = crate::wp::library::WE_APPID;

/// 二维码会话的最长等待时间（Steam 自己的二维码也会过期）。
const QR_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// 单次下载的总超时。
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(2 * 60 * 60);

/// 隔离目录里的安全上限（防止异常包把磁盘/内存拖死）。
const MAX_TREE_FILES: usize = 100_000;
const MAX_TREE_BYTES: u64 = 25 * 1024 * 1024 * 1024;

/// 这些扩展名对 scene/video/image 壁纸没有正当用途，出现即拒绝。
const DENY_EXTS: &[&str] = &[
    "exe", "dll", "so", "dylib", "bat", "cmd", "ps1", "psm1", "vbs", "vbe", "scr", "msi", "com",
    "jar", "sh", "bash", "zsh", "fish", "py", "pl", "rb", "js", "mjs", "wasm", "desktop",
    "service", "appimage", "lnk",
    // 已知恶意样本会用“带密码的压缩包”藏载荷；scene/video/image 不需要这些。
    "zip", "rar", "7z", "tar", "gz", "bz2", "xz", "cab",
];

/// 下载阶段（只用于界面显示）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Starting,
    Downloading,
    Verifying,
    Importing,
}

impl Phase {
    pub fn label(self) -> &'static str {
        match self {
            Phase::Starting => "准备中",
            Phase::Downloading => "下载中",
            Phase::Verifying => "校验中",
            Phase::Importing => "导入中",
        }
    }
}

/// 后台线程 → UI 的事件。
#[derive(Debug, Clone)]
pub enum Event {
    /// 二维码 URL（UI 直接渲染成 QR）。
    Qr { url: String },
    /// 扫码后等待手机确认。
    LoginStatus { line: String },
    LoginDone { account: String },
    LoginFailed { error: String },
    Phase { id: String, phase: Phase },
    Progress { id: String, bytes: u64, total: u64 },
    Done { id: String, dir: PathBuf },
    Failed { id: String, error: String },
}

static BUSY: AtomicBool = AtomicBool::new(false);
static TX: Mutex<Option<UnboundedSender<Event>>> = Mutex::new(None);

/// 常驻订阅：把后台登录/下载事件送进 UI。
pub fn subscription() -> Subscription<Message> {
    Subscription::run(|| {
        cosmic::iced::stream::channel(
            64,
            |mut out: futures::channel::mpsc::Sender<Message>| async move {
                let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Event>();
                if let Ok(mut slot) = TX.lock() {
                    *slot = Some(tx);
                }
                while let Some(ev) = rx.recv().await {
                    if out.send(Message::SteamEvent(ev)).await.is_err() {
                        break;
                    }
                }
            },
        )
    })
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// 下载隔离目录（不是壁纸库）。
pub fn cache_root() -> PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".cache"));
    base.join("wallpaper-hub").join("steam")
}

fn token_path() -> PathBuf {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".local/share"));
    base.join("wallpaper-hub").join("steam_token.json")
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct SavedToken {
    account: String,
    refresh_token: String,
}

fn load_token() -> Option<SavedToken> {
    let data = fs::read_to_string(token_path()).ok()?;
    serde_json::from_str(&data).ok()
}

/// 已登录的账号名（只用于界面显示；token 本身不出后台线程）。
pub fn saved_account() -> Option<String> {
    load_token().map(|t| t.account)
}

/// 是否已有可用的 refresh token。
pub fn has_token() -> bool {
    load_token().is_some()
}

fn save_token(tokens: &steamroom::auth::AuthTokens) -> Result<String, String> {
    let account = tokens
        .account_name
        .clone()
        .ok_or_else(|| "Steam 没有返回账号名".to_string())?;
    let saved = SavedToken {
        account: account.clone(),
        refresh_token: tokens.refresh_token.clone(),
    };
    let path = token_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("建不了 {}：{e}", parent.display()))?;
    }
    let json = serde_json::to_vec_pretty(&saved)
        .map_err(|e| format!("编码登录凭据失败：{e}"))?;
    fs::write(&path, json).map_err(|e| format!("写不了 {}：{e}", path.display()))?;
    let mut perms = fs::metadata(&path)
        .map_err(|e| format!("读不了登录凭据权限：{e}"))?
        .permissions();
    perms.set_mode(0o600);
    fs::set_permissions(&path, perms)
        .map_err(|e| format!("设置登录凭据权限失败：{e}"))?;
    Ok(account)
}

/// 退出登录：删掉保存的 token（下次下载需要重新扫码）。
pub fn logout() -> Result<(), String> {
    match fs::remove_file(token_path()) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("删不掉登录凭据：{e}")),
    }
}

fn runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| format!("起不了 Steam 网络运行时：{e}"))
}

/// 开始扫码登录。二维码通过 [`Event::Qr`] 送回 UI。
pub fn start_login() -> Result<(), String> {
    if BUSY
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("已有 Steam 登录/下载任务在跑，等它结束再试".into());
    }
    let Some(tx) = TX.lock().ok().and_then(|slot| slot.as_ref().cloned()) else {
        BUSY.store(false, Ordering::SeqCst);
        return Err("Steam 订阅还没准备好，重启程序后再试".into());
    };
    std::thread::Builder::new()
        .name("steam-login".into())
        .spawn(move || {
            let _busy = BusyGuard;
            let result = login_blocking(&tx);
            BUSY.store(false, Ordering::SeqCst);
            match result {
                Ok(account) => {
                    let _ = tx.send(Event::LoginDone { account });
                }
                Err(error) => {
                    let _ = tx.send(Event::LoginFailed { error });
                }
            }
        })
        .map_err(|e| {
            BUSY.store(false, Ordering::SeqCst);
            format!("起不了登录线程：{e}")
        })?;
    Ok(())
}

fn login_blocking(tx: &UnboundedSender<Event>) -> Result<String, String> {
    let rt = runtime()?;
    rt.block_on(async {
        let flow = LoginBuilder::new()
            .device_name("wallpaper-hub")
            .with_qr()
            .begin()
            .await
            .map_err(|e| format!("连接 Steam 失败：{e}"))?;
        let url = flow.challenge_url().to_string();
        let _ = tx.send(Event::Qr { url });
        let approved = tokio::time::timeout(QR_TIMEOUT, flow.wait_for_scan())
            .await
            .map_err(|_| "二维码已过期（5 分钟），请重新扫码".to_string())?
            .map_err(|e| format!("扫码登录失败：{e}"))?;
        let account = save_token(approved.tokens())?;
        let _ = tx.send(Event::LoginStatus {
            line: "已确认登录，正在保存凭据…".into(),
        });
        // 不调用 ApprovedAuth::finish()：拿到 refresh token 就够了；真正下载时
        // 用 TokenLogin 重新建立 CM 会话，避免把长连接状态跨线程带进 UI。
        Ok(account)
    })
}

/// 开始下载一个工坊条目（用已保存的 refresh token 登录 Steam）。
pub fn start_download(id: String, target_root: PathBuf) -> Result<(), String> {
    if !valid_id(&id) {
        return Err(format!("工坊 id 不合法：{id:?}"));
    }
    if load_token().is_none() {
        return Err("还没登录 Steam：先扫码登录一次".into());
    }
    if BUSY
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("已有 Steam 登录/下载任务在跑，等它结束再试".into());
    }
    let Some(tx) = TX.lock().ok().and_then(|slot| slot.as_ref().cloned()) else {
        BUSY.store(false, Ordering::SeqCst);
        return Err("Steam 订阅还没准备好，重启程序后再试".into());
    };
    let cache = cache_root();
    if let Err(e) = fs::create_dir_all(&cache) {
        BUSY.store(false, Ordering::SeqCst);
        return Err(format!("建不了下载缓存目录 {}：{e}", cache.display()));
    }
    std::thread::Builder::new()
        .name("steam-download".into())
        .spawn(move || {
            let _busy = BusyGuard;
            let item_dir = cache.join(&id);
            let _ = fs::remove_dir_all(&item_dir);
            let result = download_blocking(&id, &item_dir, &target_root, &tx);
            BUSY.store(false, Ordering::SeqCst);
            match result {
                Ok(dir) => {
                    let _ = tx.send(Event::Done { id, dir });
                }
                Err(error) => {
                    let _ = fs::remove_dir_all(&item_dir);
                    let _ = tx.send(Event::Failed { id, error });
                }
            }
        })
        .map_err(|e| {
            BUSY.store(false, Ordering::SeqCst);
            format!("起不了下载线程：{e}")
        })?;
    Ok(())
}

struct BusyGuard;

impl Drop for BusyGuard {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::SeqCst);
    }
}

/// 工坊 id 只允许十进制数字（同时防止路径穿越）。
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 20 && id.chars().all(|c| c.is_ascii_digit())
}

fn download_blocking(
    id: &str,
    item_dir: &Path,
    target_root: &Path,
    tx: &UnboundedSender<Event>,
) -> Result<PathBuf, String> {
    let saved = load_token().ok_or_else(|| "还没登录 Steam：先扫码登录一次".to_string())?;
    let id_num: u64 = id.parse().map_err(|_| format!("工坊 id 不合法：{id:?}"))?;
    let rt = runtime()?;
    rt.block_on(async {
        let _ = tx.send(Event::Phase {
            id: id.to_string(),
            phase: Phase::Starting,
        });
        let client = LoginBuilder::new()
            .device_name("wallpaper-hub")
            .with_refresh_token(saved.account, saved.refresh_token)
            .login()
            .await
            .map_err(|e| format!("Steam 登录态失效（请重新扫码登录）：{e}"))?;

        let _ = tx.send(Event::Phase {
            id: id.to_string(),
            phase: Phase::Downloading,
        });
        let req = steamroom::generated::CPublishedFileGetDetailsRequest {
            publishedfileids: vec![id_num],
            includechildren: Some(true),
            ..Default::default()
        };
        let resp = client
            .call_service_method("PublishedFile.GetDetails#1", &req.encode_to_vec())
            .await
            .map_err(|e| format!("读取工坊详情失败：{e}"))?;
        let details: steamroom::generated::CPublishedFileGetDetailsResponse = resp
            .decode()
            .map_err(|e| format!("解析工坊详情失败：{e}"))?;
        let item = details
            .publishedfiledetails
            .first()
            .ok_or_else(|| "Steam 没有返回这个工坊条目".to_string())?;
        let hcontent = item.hcontent_file.unwrap_or(0);
        if hcontent == 0 {
            return Err("这个工坊条目没有可下载的 Steam 内容（可能是外链或已失效）".into());
        }
        let consumer_app = item.consumer_appid.unwrap_or(APPID);
        let app_id = AppId(consumer_app);
        let depot_id = DepotId(consumer_app);
        let manifest_id = ManifestId(hcontent);
        let title = item.title.as_deref().unwrap_or(id);

        let depot_key = client
            .get_depot_decryption_key(depot_id, app_id)
            .await
            .map_err(|e| format!("拿不到内容密钥（账号可能没有 Wallpaper Engine）：{e}"))?;
        let cdn_servers = client
            .get_cdn_servers(CellId(0), Some(5))
            .await
            .map_err(|e| format!("拿不到 Steam CDN 列表：{e}"))?;
        if cdn_servers.is_empty() {
            return Err("Steam 没有返回可用的 CDN 服务器".into());
        }
        let cdn_pool = steamroom::cdn::CdnServerPool::new(cdn_servers);
        let cdn = CdnClient::new().map_err(|e| format!("初始化 CDN 客户端失败：{e}"))?;
        let request_code = client
            .get_manifest_request_code(app_id, depot_id, manifest_id, None, None)
            .await
            .map_err(|e| format!("拿不到 manifest request code：{e}"))?
            .unwrap_or(0);
        let manifest_data = cdn
            .download_manifest_pooled(&cdn_pool, depot_id, manifest_id, request_code, None)
            .await
            .map_err(|e| format!("下载 manifest 失败：{e}"))?;
        let manifest_bytes = decompress_manifest(&manifest_data)?;
        let mut manifest =
            DepotManifest::parse(&manifest_bytes).map_err(|e| format!("解析 manifest 失败：{e}"))?;
        if manifest.filenames_encrypted {
            manifest
                .decrypt_filenames(&depot_key)
                .map_err(|e| format!("解密文件名失败：{e}"))?;
        }

        std::fs::create_dir_all(item_dir)
            .map_err(|e| format!("建不了隔离目录 {}：{e}", item_dir.display()))?;
        let (event_tx, mut event_rx) = tokio::sync::mpsc::unbounded_channel();
        let forward_tx = tx.clone();
        let forward_id = id.to_string();
        let forward = tokio::spawn(async move {
            while let Some(ev) = event_rx.recv().await {
                if let DownloadEvent::DepotProgress {
                    completed_bytes,
                    total_bytes,
                } = ev
                {
                    let _ = forward_tx.send(Event::Progress {
                        id: forward_id.clone(),
                        bytes: completed_bytes,
                        total: total_bytes,
                    });
                }
            }
        });
        let fetcher = CdnChunkFetcher::new(cdn, cdn_pool, None);
        {
            let job = DepotJob::builder()
                .depot_id(depot_id)
                .depot_key(depot_key)
                .install_dir(item_dir.to_path_buf())
                .event_sender(event_tx)
                .verify(true)
                .build()
                .map_err(|e| format!("创建下载任务失败：{e}"))?;
            let download = job.download(&manifest, Arc::new(fetcher));
            tokio::time::timeout(DOWNLOAD_TIMEOUT, download)
                .await
                .map_err(|_| "下载超过 2 小时，已取消".to_string())?
                .map_err(|e| format!("下载 {title} 失败：{e}"))?;
        }
        let _ = tokio::time::timeout(Duration::from_secs(2), forward).await;

        let _ = tx.send(Event::Phase {
            id: id.to_string(),
            phase: Phase::Verifying,
        });
        let report = validate_item(item_dir)?;
        let _ = tx.send(Event::Phase {
            id: id.to_string(),
            phase: Phase::Importing,
        });
        let target = import(id, item_dir, target_root)?;
        eprintln!(
            "[steam] 工坊 {id} 下载并校验完成（{}，{} 个文件 / {:.1} MB）→ {}",
            report.kind.as_str(),
            report.files,
            report.bytes as f64 / (1024.0 * 1024.0),
            target.display()
        );
        Ok(target)
    })
}

fn decompress_manifest(data: &[u8]) -> Result<Vec<u8>, String> {
    if data.len() > 2 && data[0] == 0x50 && data[1] == 0x4B {
        let mut archive = zip::ZipArchive::new(Cursor::new(data))
            .map_err(|e| format!("manifest zip 解析失败：{e}"))?;
        if archive.is_empty() {
            return Err("manifest zip 是空的".into());
        }
        let mut file = archive
            .by_index(0)
            .map_err(|e| format!("manifest zip 读取失败：{e}"))?;
        let mut out = Vec::new();
        file.read_to_end(&mut out)
            .map_err(|e| format!("manifest 解压失败：{e}"))?;
        Ok(out)
    } else {
        Ok(data.to_vec())
    }
}

/// 校验结果（只用于日志/界面）。
#[derive(Debug, Clone)]
pub struct Report {
    pub kind: native::Kind,
    pub files: usize,
    pub bytes: u64,
}

/// **导入闸门**：只允许自研内核支持的 scene / video / image 工程，
/// 拒绝 application/web、符号链接、脚本和可执行文件。
pub fn validate_item(dir: &Path) -> Result<Report, String> {
    if !dir.is_dir() {
        return Err(format!("下载目录不存在：{}", dir.display()));
    }
    let project_path = dir.join("project.json");
    let text =
        fs::read_to_string(&project_path).map_err(|e| format!("缺少可读的 project.json：{e}"))?;
    let project: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("project.json 解析失败：{e}"))?;
    let declared = project
        .get("type")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if matches!(declared.as_str(), "application" | "web") {
        return Err(format!(
            "拒绝导入 {declared} 类型壁纸：这类内容会携带可执行代码，而且本内核本来就不支持。"
        ));
    }
    let (kind, _) = native::find_playable(dir).ok_or_else(|| {
        "下载目录里没有可播放的 scene.pkg / 视频 / 图片，可能是损坏或不完整的工程。".to_string()
    })?;
    if !declared.is_empty() {
        let expected = match declared.as_str() {
            "scene" => Some(native::Kind::Scene),
            "video" => Some(native::Kind::Video),
            "image" => Some(native::Kind::Image),
            _ => None,
        };
        if let Some(expected) = expected
            && expected != kind
        {
            return Err(format!(
                "project.json 声明 {declared}，实际内容是 {}，拒绝导入。",
                kind.as_str()
            ));
        }
    }

    let mut files = 0usize;
    let mut bytes = 0u64;
    scan_tree(dir, dir, &mut files, &mut bytes)?;
    Ok(Report { kind, files, bytes })
}

fn scan_tree(root: &Path, dir: &Path, files: &mut usize, bytes: &mut u64) -> Result<(), String> {
    let rd = fs::read_dir(dir).map_err(|e| format!("读不了 {}：{e}", dir.display()))?;
    for entry in rd {
        let entry = entry.map_err(|e| format!("读目录项失败：{e}"))?;
        let path = entry.path();
        let rel = path.strip_prefix(root).unwrap_or(&path).display();
        let md =
            fs::symlink_metadata(&path).map_err(|e| format!("读不了 {rel} 的元数据：{e}"))?;
        if md.file_type().is_symlink() {
            return Err(format!("拒绝导入：包含符号链接 {rel}"));
        }
        if md.is_dir() {
            scan_tree(root, &path, files, bytes)?;
            continue;
        }
        if !md.is_file() {
            return Err(format!("拒绝导入：{rel} 不是普通文件"));
        }
        *files += 1;
        *bytes = bytes.saturating_add(md.len());
        if *files > MAX_TREE_FILES {
            return Err(format!("拒绝导入：文件数超过 {MAX_TREE_FILES}"));
        }
        if *bytes > MAX_TREE_BYTES {
            return Err(format!(
                "拒绝导入：解包后超过 {} GB",
                MAX_TREE_BYTES / (1024 * 1024 * 1024)
            ));
        }
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if let Some(ext) = name.rsplit_once('.').map(|(_, e)| e)
            && DENY_EXTS.contains(&ext)
        {
            return Err(format!("拒绝导入：发现可执行/脚本文件 {rel}"));
        }
        let mut head = [0u8; 4];
        let n = File::open(&path)
            .and_then(|mut f| f.read(&mut head))
            .unwrap_or(0);
        if n >= 2 && &head[..2] == b"#!" {
            return Err(format!("拒绝导入：{rel} 是脚本（#!）"));
        }
        if n >= 2 && &head[..2] == b"MZ" {
            return Err(format!("拒绝导入：{rel} 是 Windows 可执行文件（MZ）"));
        }
        if n >= 4 && head == [0x7f, b'E', b'L', b'F'] {
            return Err(format!("拒绝导入：{rel} 是 ELF 可执行文件"));
        }
        if n >= 4
            && matches!(
                head,
                [0xfe, 0xed, 0xfa, 0xce]
                    | [0xfe, 0xed, 0xfa, 0xcf]
                    | [0xce, 0xfa, 0xed, 0xfe]
                    | [0xcf, 0xfa, 0xed, 0xfe]
            )
        {
            return Err(format!("拒绝导入：{rel} 是 Mach-O 可执行文件"));
        }
    }
    Ok(())
}

/// 把校验通过的内容移进用户壁纸库根目录（`<root>/<id>/`），绝不覆盖已有目录。
fn import(id: &str, item_dir: &Path, target_root: &Path) -> Result<PathBuf, String> {
    if !valid_id(id) {
        return Err("工坊 id 不合法".into());
    }
    fs::create_dir_all(target_root)
        .map_err(|e| format!("建不了壁纸库目录 {}：{e}", target_root.display()))?;
    let target = target_root.join(id);
    if target.exists() {
        return Err(format!(
            "本地已经有 {} 了，没有覆盖。要重新下载请先手动移走它。",
            target.display()
        ));
    }
    if let Err(rename_err) = fs::rename(item_dir, &target) {
        // 跨文件系统时 rename 会失败：复制后再删隔离目录。
        copy_tree(item_dir, &target).map_err(|e| {
            format!(
                "移动到壁纸库失败（rename: {rename_err}；复制: {e}）。源目录还在 {}",
                item_dir.display()
            )
        })?;
        fs::remove_dir_all(item_dir).ok();
    }
    Ok(target)
}

fn copy_tree(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("建 {} 失败：{e}", dst.display()))?;
    for entry in fs::read_dir(src).map_err(|e| format!("读 {} 失败：{e}", src.display()))? {
        let entry = entry.map_err(|e| format!("读目录项失败：{e}"))?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        let md =
            fs::symlink_metadata(&from).map_err(|e| format!("读 {} 失败：{e}", from.display()))?;
        if md.file_type().is_symlink() {
            return Err(format!("拒绝复制符号链接 {}", from.display()));
        }
        if md.is_dir() {
            copy_tree(&from, &to)?;
        } else if md.is_file() {
            fs::copy(&from, &to)
                .map_err(|e| format!("复制 {} → {} 失败：{e}", from.display(), to.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    fn tmpdir(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "wphub-steam-{tag}-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, AtomicOrdering::Relaxed)
        ));
        fs::create_dir_all(&p).unwrap();
        p
    }

    fn scene_item(dir: &Path, ty: &str) {
        fs::write(
            dir.join("project.json"),
            format!(r#"{{"title":"t","type":"{ty}","file":"scene.pkg"}}"#),
        )
        .unwrap();
        fs::write(dir.join("scene.pkg"), b"PKGV0001").unwrap();
    }

    #[test]
    fn id_validation() {
        assert!(valid_id("2481886649"));
        assert!(!valid_id(""));
        assert!(!valid_id("../../x"));
        assert!(!valid_id("12a"));
    }

    #[test]
    fn accepts_plain_scene() {
        let d = tmpdir("scene");
        scene_item(&d, "scene");
        let r = validate_item(&d).unwrap();
        assert_eq!(r.kind, native::Kind::Scene);
        assert_eq!(r.files, 2);
        fs::remove_dir_all(d).ok();
    }

    #[test]
    fn rejects_application_and_web() {
        for ty in ["application", "web"] {
            let d = tmpdir(ty);
            scene_item(&d, ty);
            let err = validate_item(&d).unwrap_err();
            assert!(err.contains("拒绝导入"), "{err}");
            fs::remove_dir_all(d).ok();
        }
    }

    #[test]
    fn rejects_embedded_executables() {
        let d = tmpdir("exe");
        scene_item(&d, "scene");
        fs::write(d.join("helper.dat"), b"MZ\x90\x00").unwrap();
        let err = validate_item(&d).unwrap_err();
        assert!(err.contains("可执行"), "{err}");
        fs::remove_dir_all(d).ok();
    }

    #[test]
    fn rejects_scripts_by_extension_and_shebang() {
        let d = tmpdir("script");
        scene_item(&d, "scene");
        fs::write(d.join("evil.sh"), b"#!/bin/sh\necho hi\n").unwrap();
        let err = validate_item(&d).unwrap_err();
        assert!(err.contains("可执行/脚本"), "{err}");
        fs::remove_dir_all(d).ok();
    }

    #[test]
    fn rejects_archive_payloads() {
        let d = tmpdir("archive");
        scene_item(&d, "scene");
        fs::write(d.join("payload.zip"), b"PK\x03\x04").unwrap();
        let err = validate_item(&d).unwrap_err();
        assert!(err.contains("可执行/脚本"), "{err}");
        fs::remove_dir_all(d).ok();
    }

    #[test]
    fn import_refuses_to_overwrite() {
        let src = tmpdir("src");
        scene_item(&src, "scene");
        let root = tmpdir("root");
        fs::create_dir_all(root.join("123")).unwrap();
        let err = import("123", &src, &root).unwrap_err();
        assert!(err.contains("没有覆盖"), "{err}");
        assert!(src.is_dir(), "拒绝覆盖时源目录必须保留");
        fs::remove_dir_all(src).ok();
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn import_moves_into_library() {
        let src = tmpdir("src2");
        scene_item(&src, "scene");
        let root = tmpdir("root2");
        let out = import("42", &src, &root).unwrap();
        assert_eq!(out, root.join("42"));
        assert!(out.join("project.json").is_file());
        assert!(!src.exists());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn manifest_decompression_handles_plain_and_zip() {
        assert_eq!(decompress_manifest(b"plain").unwrap(), b"plain");
        let mut buf = Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buf);
            zip.start_file("manifest", zip::write::SimpleFileOptions::default())
                .unwrap();
            std::io::Write::write_all(&mut zip, b"inside").unwrap();
            zip.finish().unwrap();
        }
        assert_eq!(decompress_manifest(buf.get_ref()).unwrap(), b"inside");
    }
}
