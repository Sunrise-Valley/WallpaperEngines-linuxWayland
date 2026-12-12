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
use std::io::{Cursor, Read, Write};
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
use steamroom::enums::DepotFileFlags;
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
/// 登录/详情/depot key/CDN 列表/manifest 等元数据步骤的单步超时。
/// 内容下载有自己的 2 小时总超时；这些步骤卡住时不能无限占着下载线程。
const METADATA_TIMEOUT: Duration = Duration::from_secs(60);
/// manifest 可能几十 MB，慢网下给更宽松的超时（仍是有界的）。
const MANIFEST_TIMEOUT: Duration = Duration::from_secs(300);
/// 下载前至少保留的磁盘余量（元数据、临时文件、解包/导入都要空间）。
const DISK_HEADROOM: u64 = 512 * 1024 * 1024;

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
    Cancelling,
}

impl Phase {
    pub fn label(self) -> &'static str {
        match self {
            Phase::Starting => "准备中",
            Phase::Downloading => "下载中",
            Phase::Verifying => "校验中",
            Phase::Importing => "导入中",
            Phase::Cancelling => "正在取消",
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
    Cancelled { id: String },
}

/// 登录任务同一时刻只允许一个：二维码只有一张，界面也只有一个登录状态。
static LOGIN_BUSY: AtomicBool = AtomicBool::new(false);
static TX: Mutex<Option<UnboundedSender<Event>>> = Mutex::new(None);

/// 同时下载的上限。每个任务都会各开一条 Steam CM 会话；会话太多容易被限流，
/// 4 条足够让"一个很大的视频壁纸"不堵住其它下载。
const MAX_CONCURRENT_DOWNLOADS: usize = 4;

/// 正在下载的任务：id + 取消标志。取消键在下载循环里每 200 ms 只看一次原子量，
/// 发现后立刻丢掉下载 future（Steam 内容先落在隔离目录，随后整个删掉）。
struct Job {
    id: String,
    cancel: Arc<AtomicBool>,
}

static JOBS: Mutex<Vec<Job>> = Mutex::new(Vec::new());

/// 把"登录 Steam + 取详情/manifest"这一段串行化。内容下载（CDN 分块）仍然并行；
/// 但同一个 refresh token 同时建多条 CM 会话时，Steam 会踢掉其中一条
/// （实测：两条同时登录，后一条 `GetDetails` 直接 `disconnected`）。
/// 元数据阶段结束后立刻 `drop(client)`，让第一条的会话先消失，后一条再登录。
static LOGIN_GATE: Mutex<()> = Mutex::new(());

struct JobGuard {
    id: String,
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        let mut jobs = JOBS.lock().unwrap_or_else(|e| e.into_inner());
        jobs.retain(|j| j.id != self.id);
    }
}

/// 下载线程的结束状态：取消和出错要分开，界面才能显示"已取消"而不是红字报错。
enum DownloadError {
    Cancelled,
    Msg(String),
}

impl From<String> for DownloadError {
    fn from(s: String) -> Self {
        Self::Msg(s)
    }
}

impl From<&str> for DownloadError {
    fn from(s: &str) -> Self {
        Self::Msg(s.to_string())
    }
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), DownloadError> {
    if cancel.load(Ordering::SeqCst) {
        Err(DownloadError::Cancelled)
    } else {
        Ok(())
    }
}

/// 给一个元数据请求套超时；`Result<_, String>` 的错误原样保留。
async fn timed<F, T>(
    label: &str,
    timeout: Duration,
    fut: F,
) -> Result<T, DownloadError>
where
    F: std::future::Future<Output = Result<T, String>>,
{
    match tokio::time::timeout(timeout, fut).await {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(DownloadError::Msg(e)),
        Err(_) => Err(DownloadError::Msg(format!(
            "{label}超时（{} 秒）",
            timeout.as_secs()
        ))),
    }
}

/// 路径所在文件系统的可用字节数（`statvfs`）。
fn available_bytes(path: &Path) -> Option<u64> {
    #[cfg(unix)]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        let c = CString::new(path.as_os_str().as_bytes()).ok()?;
        let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
            return None;
        }
        Some((st.f_bavail as u64).saturating_mul(st.f_frsize as u64))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
}

/// 预留余量后是否放得下（纯函数，好单测）。
fn disk_space_ok(free: u64, needed: u64) -> bool {
    free >= needed.saturating_add(DISK_HEADROOM)
}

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
    let data = crate::io_limits::read_string_limited(
        &token_path(),
        crate::io_limits::TOKEN_MAX,
    )?;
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

/// 以 0600 权限原子写入 token：先写同目录临时文件（`mode(0o600)`），
/// chmod/fsync 后 rename。避免旧实现 `fs::write` 后再 chmod 之间出现
/// 0644 的窗口（或中途被杀后永久 0644）。
fn write_token_file(path: &Path, json: &[u8]) -> Result<(), String> {
    use std::os::unix::fs::OpenOptionsExt;

    let parent = path
        .parent()
        .ok_or_else(|| format!("登录凭据路径没有父目录：{}", path.display()))?;
    fs::create_dir_all(parent).map_err(|e| format!("建不了 {}：{e}", parent.display()))?;
    let tmp = path.with_extension("tmp");
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(|e| format!("写不了 {}：{e}", tmp.display()))?;
    f.write_all(json)
        .map_err(|e| format!("写不了 {}：{e}", tmp.display()))?;
    let _ = f.sync_all();
    drop(f);
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("设置登录凭据权限失败：{e}"))?;
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("保存登录凭据失败：{e}"));
    }
    Ok(())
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
    let json = serde_json::to_vec_pretty(&saved)
        .map_err(|e| format!("编码登录凭据失败：{e}"))?;
    write_token_file(&path, &json)?;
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
    // reqwest 的 rustls 栈在特性统一后可能同时带 `aws-lc-rs` 和 `ring` 两个
    // provider；rustls 只在"恰好一个"时才自动选择，否则第一次建 TLS 连接就 panic
    // （表现为扫码/下载线程直接死掉）。这里显式装 aws-lc-rs，两个入口都会经过它。
    static INSTALL_TLS: std::sync::Once = std::sync::Once::new();
    INSTALL_TLS.call_once(|| {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    });
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| format!("起不了 Steam 网络运行时：{e}"))
}

/// 开始扫码登录。二维码通过 [`Event::Qr`] 送回 UI。
pub fn start_login() -> Result<(), String> {
    if LOGIN_BUSY
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("已有 Steam 登录任务在跑，等它结束再试".into());
    }
    let Some(tx) = TX.lock().ok().and_then(|slot| slot.as_ref().cloned()) else {
        LOGIN_BUSY.store(false, Ordering::SeqCst);
        return Err("Steam 订阅还没准备好，重启程序后再试".into());
    };
    std::thread::Builder::new()
        .name("steam-login".into())
        .spawn(move || {
            let _busy = LoginGuard;
            let result = login_blocking(&tx);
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
            LOGIN_BUSY.store(false, Ordering::SeqCst);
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

/// 取消一个正在下载的任务：只置位取消标志，后台线程在下一个 200 ms 检查点退出，
/// 已落盘的隔离目录随之删掉。任务已经结束时返回 `false`。
pub fn cancel_download(id: &str) -> bool {
    let jobs = JOBS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(job) = jobs.iter().find(|j| j.id == id) {
        job.cancel.store(true, Ordering::SeqCst);
        true
    } else {
        false
    }
}

/// 开始下载一个工坊条目（用已保存的 refresh token 登录 Steam）。
///
/// 允许多个条目同时下载（上限 [`MAX_CONCURRENT_DOWNLOADS`]）：每个任务有独立的
/// 取消标志和自己的隔离目录，一个很大的视频壁纸不会再堵住其它下载。
pub fn start_download(id: String, target_root: PathBuf) -> Result<(), String> {
    if !valid_id(&id) {
        return Err(format!("工坊 id 不合法：{id:?}"));
    }
    if load_token().is_none() {
        return Err("还没登录 Steam：先扫码登录一次".into());
    }
    {
        let jobs = JOBS.lock().unwrap_or_else(|e| e.into_inner());
        if jobs.iter().any(|j| j.id == id) {
            return Err("这个壁纸已经在下载了".into());
        }
        if jobs.len() >= MAX_CONCURRENT_DOWNLOADS {
            return Err(format!(
                "同时下载的任务已达上限（{MAX_CONCURRENT_DOWNLOADS} 个），等一个完成或取消后再试"
            ));
        }
    }
    let Some(tx) = TX.lock().ok().and_then(|slot| slot.as_ref().cloned()) else {
        return Err("Steam 订阅还没准备好，重启程序后再试".into());
    };
    let cache = cache_root();
    if let Err(e) = fs::create_dir_all(&cache) {
        return Err(format!("建不了下载缓存目录 {}：{e}", cache.display()));
    }
    let cancel = Arc::new(AtomicBool::new(false));
    JOBS.lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(Job {
            id: id.clone(),
            cancel: cancel.clone(),
        });
    let spawn_id = id.clone();
    std::thread::Builder::new()
        .name(format!("steam-download-{id}"))
        .spawn(move || {
            let _guard = JobGuard { id: id.clone() };
            let item_dir = cache.join(&id);
            let _ = fs::remove_dir_all(&item_dir);
            match download_blocking(&id, &item_dir, &target_root, &tx, &cancel) {
                Ok(dir) => {
                    let _ = tx.send(Event::Done { id, dir });
                }
                Err(DownloadError::Cancelled) => {
                    let _ = fs::remove_dir_all(&item_dir);
                    let _ = tx.send(Event::Cancelled { id });
                }
                Err(DownloadError::Msg(error)) => {
                    let _ = fs::remove_dir_all(&item_dir);
                    let _ = tx.send(Event::Failed { id, error });
                }
            }
        })
        .map_err(|e| {
            let mut jobs = JOBS.lock().unwrap_or_else(|e| e.into_inner());
            jobs.retain(|j| j.id != spawn_id);
            format!("起不了下载线程：{e}")
        })?;
    Ok(())
}

struct LoginGuard;

impl Drop for LoginGuard {
    fn drop(&mut self) {
        LOGIN_BUSY.store(false, Ordering::SeqCst);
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
    cancel: &AtomicBool,
) -> Result<PathBuf, DownloadError> {
    let saved = load_token().ok_or_else(|| "还没登录 Steam：先扫码登录一次".to_string())?;
    let id_num: u64 = id.parse().map_err(|_| format!("工坊 id 不合法：{id:?}"))?;
    let rt = runtime()?;
    let result = rt.block_on(async {
        check_cancel(cancel)?;
        let _ = tx.send(Event::Phase {
            id: id.to_string(),
            phase: Phase::Starting,
        });
        // 同一账号的 CM 会话**串行建**；拿到 manifest 后立刻关掉会话再放开下一单。
        let login_gate = LOGIN_GATE.lock().unwrap_or_else(|e| e.into_inner());
        check_cancel(cancel)?;
        let client = timed("Steam 登录", METADATA_TIMEOUT, async {
            LoginBuilder::new()
                .device_name("wallpaper-hub")
                .with_refresh_token(saved.account, saved.refresh_token)
                .login()
                .await
                .map_err(|e| format!("Steam 登录态失效（请重新扫码登录）：{e}"))
        })
        .await?;
        check_cancel(cancel)?;

        let req = steamroom::generated::CPublishedFileGetDetailsRequest {
            publishedfileids: vec![id_num],
            includechildren: Some(true),
            ..Default::default()
        };
        let resp = timed("读取工坊详情", METADATA_TIMEOUT, async {
            client
                .call_service_method("PublishedFile.GetDetails#1", &req.encode_to_vec())
                .await
                .map_err(|e| format!("读取工坊详情失败：{e}"))
        })
        .await?;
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
        check_cancel(cancel)?;

        let depot_key = timed("获取内容密钥", METADATA_TIMEOUT, async {
            client
                .get_depot_decryption_key(depot_id, app_id)
                .await
                .map_err(|e| format!("拿不到内容密钥（账号可能没有 Wallpaper Engine）：{e}"))
        })
        .await?;
        let cdn_servers = timed("获取 Steam CDN 列表", METADATA_TIMEOUT, async {
            client
                .get_cdn_servers(CellId(0), Some(5))
                .await
                .map_err(|e| format!("拿不到 Steam CDN 列表：{e}"))
        })
        .await?;
        if cdn_servers.is_empty() {
            return Err("Steam 没有返回可用的 CDN 服务器".into());
        }
        let cdn_pool = steamroom::cdn::CdnServerPool::new(cdn_servers);
        let cdn = CdnClient::new().map_err(|e| format!("初始化 CDN 客户端失败：{e}"))?;
        let request_code = timed("获取 manifest request code", METADATA_TIMEOUT, async {
            client
                .get_manifest_request_code(app_id, depot_id, manifest_id, None, None)
                .await
                .map_err(|e| format!("拿不到 manifest request code：{e}"))
        })
        .await?
        .unwrap_or(0);
        let manifest_data = timed("下载 manifest", MANIFEST_TIMEOUT, async {
            cdn.download_manifest_pooled(&cdn_pool, depot_id, manifest_id, request_code, None)
                .await
                .map_err(|e| format!("下载 manifest 失败：{e}"))
        })
        .await?;
        let manifest_bytes = decompress_manifest(&manifest_data)?;
        let mut manifest =
            DepotManifest::parse(&manifest_bytes).map_err(|e| format!("解析 manifest 失败：{e}"))?;
        if manifest.filenames_encrypted {
            manifest
                .decrypt_filenames(&depot_key)
                .map_err(|e| format!("解密文件名失败：{e}"))?;
        }
        // 必须在任何写盘之前：文件名来自工坊作者的包，不能直接当本地路径用。
        validate_manifest_paths(&manifest)?;
        let declared_bytes = manifest
            .total_uncompressed_size
            .filter(|v| *v > 0)
            .or(item.file_size)
            .unwrap_or(0);
        if declared_bytes > MAX_TREE_BYTES {
            return Err(DownloadError::Msg(format!(
                "条目解包后约 {} GB，超过 {} GB 上限",
                declared_bytes / (1024 * 1024 * 1024),
                MAX_TREE_BYTES / (1024 * 1024 * 1024)
            )));
        }
        if let Some(free) = available_bytes(item_dir.parent().unwrap_or(item_dir))
            && !disk_space_ok(free, declared_bytes)
        {
            return Err(DownloadError::Msg(format!(
                "磁盘空间不足：需要约 {} MB（含 {} MB 余量），剩余 {} MB",
                declared_bytes.saturating_add(DISK_HEADROOM) / (1024 * 1024),
                DISK_HEADROOM / (1024 * 1024),
                free / (1024 * 1024)
            )));
        }
        check_cancel(cancel)?;
        // 元数据齐了：关掉这条 CM 会话，让排队的那一单去登录；内容走 CDN，不需要它。
        drop(client);
        drop(login_gate);
        let _ = tx.send(Event::Phase {
            id: id.to_string(),
            phase: Phase::Downloading,
        });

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
            tokio::pin!(download);
            let started = std::time::Instant::now();
            loop {
                tokio::select! {
                    r = &mut download => {
                        r.map_err(|e| format!("下载 {title} 失败：{e}"))?;
                        break;
                    }
                    _ = tokio::time::sleep(Duration::from_millis(200)) => {
                        if cancel.load(Ordering::SeqCst) {
                            return Err(DownloadError::Cancelled);
                        }
                        if started.elapsed() >= DOWNLOAD_TIMEOUT {
                            return Err(DownloadError::Msg(
                                "下载超过 2 小时，已取消".into(),
                            ));
                        }
                    }
                }
            }
        }
        let _ = tokio::time::timeout(Duration::from_secs(2), forward).await;
        check_cancel(cancel)?;

        let _ = tx.send(Event::Phase {
            id: id.to_string(),
            phase: Phase::Verifying,
        });
        let report = validate_item(item_dir)?;
        check_cancel(cancel)?;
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
    });
    // 取消/失败时 `block_on` 会立刻返回，但 steamroom 内部 `tokio::spawn` 出去的
    // 分块任务不会因为丢掉外层 future 自动停止 ⇒ 显式关掉整个运行时，把它们一起
    // 中止，免得它们继续往马上要被删掉的隔离目录里写。
    rt.shutdown_timeout(Duration::from_millis(0));
    result
}

fn decompress_manifest(data: &[u8]) -> Result<Vec<u8>, String> {
    decompress_manifest_limit(data, crate::io_limits::MANIFEST_MAX)
}

/// `decompress_manifest` 的可测版本：解压后最多 `max` 字节。
/// manifest 来自 Steam CDN，但内容是工坊作者上传的；zip bomb 不能把下载线程 OOM。
fn decompress_manifest_limit(data: &[u8], max: u64) -> Result<Vec<u8>, String> {
    if data.len() as u64 > max {
        return Err(format!("manifest 超过 {} MB", max / (1024 * 1024)));
    }
    if data.len() > 2 && data[0] == 0x50 && data[1] == 0x4B {
        let mut archive = zip::ZipArchive::new(Cursor::new(data))
            .map_err(|e| format!("manifest zip 解析失败：{e}"))?;
        if archive.is_empty() {
            return Err("manifest zip 是空的".into());
        }
        let file = archive
            .by_index(0)
            .map_err(|e| format!("manifest zip 读取失败：{e}"))?;
        if file.size() > max {
            return Err(format!("manifest 解压后超过 {} MB", max / (1024 * 1024)));
        }
        let mut out = Vec::new();
        file.take(max.saturating_add(1))
            .read_to_end(&mut out)
            .map_err(|e| format!("manifest 解压失败：{e}"))?;
        if out.len() as u64 > max {
            return Err(format!("manifest 解压后超过 {} MB", max / (1024 * 1024)));
        }
        Ok(out)
    } else {
        Ok(data.to_vec())
    }
}

/// **下载前**的 manifest 路径闸门。
///
/// `steamroom` 写盘时直接用 `install_dir.join(file.normalized_path())`，而
/// `normalized_path()` 只把反斜杠换成斜杠：`..`、绝对路径都能穿出隔离目录；
/// 它还会按 `link_target` 创建符号链接，后续条目的父目录 `create_dir_all`
/// 会跟着链接走。两者都发生在 `validate_item` 之前，所以不能指望下载后的
/// 类型/符号链接扫描来兜底 —— 必须在交给 `DepotJob` 前校验。
///
/// 规则：只允许普通相对路径（`Component::Normal`）；拒绝空路径、NUL、
/// 绝对路径、`..`/`.` 根组件，以及所有符号链接条目。scene/video/image
/// 不需要符号链接，`validate_item` 本来也会拒绝它们。
fn validate_manifest_paths(manifest: &DepotManifest) -> Result<(), String> {
    use std::path::Component;
    for file in &manifest.files {
        let path = file.normalized_path();
        if path.is_empty() {
            return Err("拒绝下载：manifest 里有空路径".into());
        }
        if path.contains('\0') {
            return Err(format!("拒绝下载：manifest 路径含 NUL：{path:?}"));
        }
        if Path::new(&path).is_absolute()
            || !Path::new(&path)
                .components()
                .all(|c| matches!(c, Component::Normal(_)))
        {
            return Err(format!(
                "拒绝下载：manifest 路径越界（只允许普通相对路径）：{path}"
            ));
        }
        let flags = DepotFileFlags::from_bits_retain(file.flags);
        if flags.is_symlink() || file.link_target.is_some() {
            return Err(format!("拒绝下载：manifest 包含符号链接：{path}"));
        }
    }
    Ok(())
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
    let text = crate::io_limits::read_string_limited(
        &project_path,
        crate::io_limits::PROJECT_JSON_MAX,
    )
    .ok_or_else(|| {
        format!(
            "缺少可读的 project.json（不存在、不是普通文件或超过 {} MB）：{}",
            crate::io_limits::PROJECT_JSON_MAX / (1024 * 1024),
            project_path.display()
        )
    })?;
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

    /// 磁盘余量闸门：需要空间 + 固定余量。
    #[test]
    fn disk_space_check_reserves_headroom() {
        assert!(disk_space_ok(DISK_HEADROOM, 0));
        assert!(!disk_space_ok(DISK_HEADROOM - 1, 0));
        assert!(disk_space_ok(DISK_HEADROOM + 100, 100));
        assert!(!disk_space_ok(DISK_HEADROOM, u64::MAX));
    }

    /// 元数据请求超时/错误要变成可读的 DownloadError::Msg。
    #[tokio::test]
    async fn metadata_timeout_is_reported() {
        let pending = std::future::pending::<Result<(), String>>();
        match timed("测试请求", Duration::from_millis(10), pending).await {
            Err(DownloadError::Msg(m)) => assert!(m.contains("超时"), "{m}"),
            _ => panic!("应当超时"),
        }
        match timed("测试请求", METADATA_TIMEOUT, async {
            Err::<(), String>("boom".into())
        })
        .await
        {
            Err(DownloadError::Msg(m)) => assert_eq!(m, "boom"),
            _ => panic!("应当保留原始错误"),
        }
        match timed("测试请求", METADATA_TIMEOUT, async { Ok::<_, String>(7) }).await {
            Ok(v) => assert_eq!(v, 7),
            Err(_) => panic!("应当成功"),
        }
    }

    /// token 必须从创建起就是 0600，且用同目录 rename 覆盖旧文件。
    #[test]
    fn token_is_written_atomically_with_0600() {
        let d = tmpdir("token");
        let p = d.join("steam_token.json");
        fs::write(&p, b"old").unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o644)).unwrap();

        write_token_file(&p, b"new-token").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"new-token");
        assert_eq!(
            fs::metadata(&p).unwrap().permissions().mode() & 0o777,
            0o600,
            "旧文件的 0644 不能被保留"
        );
        assert!(!d.join("steam_token.tmp").exists(), "临时文件必须被 rename 掉");
        fs::remove_dir_all(d).ok();
    }

    /// 下载前的 manifest 闸门：作者包里的文件名不能穿出隔离目录。
    #[test]
    fn manifest_paths_must_stay_inside_install_dir() {
        use steamroom::depot::manifest::{DepotManifest, ManifestFile};
        let mk = |name: &str| DepotManifest::new(vec![ManifestFile::new(name.into(), 1)]);

        // 普通相对路径、反斜杠（normalized_path 会换成 /）、目录条目都要放行。
        for ok in ["scene.pkg", "models/hero.json", "a\\b.json", "dir/"] {
            assert!(validate_manifest_paths(&mk(ok)).is_ok(), "应允许：{ok:?}");
        }
        for bad in [
            "",
            ".",
            "./scene.pkg",
            "../scene.pkg",
            "..\\..\\evil",
            "models/../../scene.pkg",
            "../../../../.bashrc",
            "a/../b",
            "/etc/passwd",
            "//host/share",
        ] {
            assert!(
                validate_manifest_paths(&mk(bad)).is_err(),
                "必须拒绝越界路径：{bad:?}"
            );
        }
        let err = validate_manifest_paths(&mk("models/../../scene.pkg")).unwrap_err();
        assert!(err.contains("路径越界"), "{err}");
    }

    /// manifest 里的符号链接同样能穿出隔离目录（父目录 create_dir_all 会跟着走）。
    #[test]
    fn manifest_symlink_entries_are_rejected() {
        use steamroom::depot::manifest::{DepotManifest, ManifestFile};

        let mut by_target = ManifestFile::new("link".into(), 0);
        by_target.link_target = Some("../../.bashrc".into());
        let err = validate_manifest_paths(&DepotManifest::new(vec![by_target])).unwrap_err();
        assert!(err.contains("符号链接"), "{err}");

        let mut by_flag = ManifestFile::new("link2".into(), 0);
        by_flag.flags = DepotFileFlags::SYMLINK.bits();
        let err = validate_manifest_paths(&DepotManifest::new(vec![by_flag])).unwrap_err();
        assert!(err.contains("符号链接"), "{err}");

        // 普通目录条目不能误伤。
        let mut dir = ManifestFile::new("materials".into(), 0);
        dir.flags = DepotFileFlags::DIRECTORY.bits();
        assert!(validate_manifest_paths(&DepotManifest::new(vec![dir])).is_ok());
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
    fn validate_rejects_oversized_project_json() {
        let d = tmpdir("bigpj");
        fs::write(
            d.join("project.json"),
            vec![b' '; crate::io_limits::PROJECT_JSON_MAX as usize + 1],
        )
        .unwrap();
        fs::write(d.join("scene.pkg"), b"PKGV0001").unwrap();
        let err = validate_item(&d).unwrap_err();
        assert!(err.contains("超过 4 MB"), "{err}");
        fs::remove_dir_all(d).ok();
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

    /// zip bomb：压缩容器很小，但单条解压后可以任意大 ⇒ 必须按上限拒绝。
    #[test]
    fn manifest_decompression_rejects_zip_bombs() {
        let mut buf = Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buf);
            zip.start_file("manifest", zip::write::SimpleFileOptions::default())
                .unwrap();
            std::io::Write::write_all(&mut zip, &[b'x'; 4096]).unwrap();
            zip.finish().unwrap();
        }
        assert!(
            decompress_manifest_limit(buf.get_ref(), 512).is_err(),
            "解压后 4096 字节，上限 512 必须拒绝"
        );
        assert!(
            decompress_manifest_limit(buf.get_ref(), 4096).is_ok(),
            "正好等于上限应允许"
        );
        assert!(decompress_manifest_limit(b"plain", 4).is_err());
        assert_eq!(decompress_manifest_limit(b"plain", 5).unwrap(), b"plain");
    }

    /// 真网络测试（**默认忽略**）：用本机已保存的账号下载一个较大的工坊条目，
    /// 收到第一笔进度后取消，确认取消事件、任务表清空、隔离目录被删。
    ///
    /// 运行：`cargo test --release -p wallpaper-hub -- --ignored manual_download_can_be_cancelled`
    /// 条目可用 `WPHUB_TEST_DOWNLOAD_ID` 覆盖（默认 3662790108，约 570 MB）。
    #[test]
    #[ignore = "hits Steam with the saved account and downloads a few MB"]
    fn manual_download_can_be_cancelled() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        *TX.lock().unwrap() = Some(tx);
        JOBS.lock().unwrap().clear();
        let id = std::env::var("WPHUB_TEST_DOWNLOAD_ID")
            .unwrap_or_else(|_| "3662790108".to_string());
        let root = std::env::temp_dir().join("wphub-cancel-test-lib");
        start_download(id.clone(), root.clone()).expect("start download");

        let got_progress = rt
            .block_on(async {
                tokio::time::timeout(Duration::from_secs(120), async {
                    loop {
                        match rx.recv().await {
                            Some(Event::Progress { id: rid, bytes, .. })
                                if rid == id && bytes > 0 =>
                            {
                                return true;
                            }
                            Some(Event::Failed { id: rid, error }) if rid == id => {
                                panic!("下载在收到进度前失败：{error}");
                            }
                            Some(Event::Done { id: rid, .. }) if rid == id => return false,
                            Some(_) => {}
                            None => return false,
                        }
                    }
                })
                .await
                .expect("120 秒内没收到下载进度")
            });
        assert!(got_progress, "下载在取消前就完成了；换一个更大的测试条目");
        assert!(cancel_download(&id), "任务必须还在运行");

        let cancelled = rt
            .block_on(async {
                tokio::time::timeout(Duration::from_secs(60), async {
                    loop {
                        match rx.recv().await {
                            Some(Event::Cancelled { id: rid }) if rid == id => return true,
                            Some(Event::Failed { id: rid, error }) if rid == id => {
                                panic!("取消变成了失败：{error}");
                            }
                            Some(Event::Done { id: rid, .. }) if rid == id => return false,
                            Some(_) => {}
                            None => return false,
                        }
                    }
                })
                .await
                .expect("60 秒内没收到取消事件")
            });
        assert!(cancelled, "下载在取消生效前完成了");
        assert!(!JOBS.lock().unwrap().iter().any(|j| j.id == id));
        assert!(
            !cache_root().join(&id).exists(),
            "取消后隔离目录必须删掉"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 真网络测试（**默认忽略**）：同时下载两个较大的工坊条目，确认两条任务都在跑
    /// （各自收到进度），然后一起取消。
    ///
    /// 运行：`cargo test --release -p wallpaper-hub -- --ignored manual_two_downloads`
    /// 条目可用 `WPHUB_TEST_DOWNLOAD_ID_A/B` 覆盖。
    #[test]
    #[ignore = "hits Steam with the saved account and downloads a few MB per item"]
    fn manual_two_downloads_run_concurrently_and_cancel() {
        use std::collections::HashSet;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        *TX.lock().unwrap() = Some(tx);
        JOBS.lock().unwrap().clear();
        let ids = vec![
            std::env::var("WPHUB_TEST_DOWNLOAD_ID_A")
                .unwrap_or_else(|_| "3662790108".to_string()),
            std::env::var("WPHUB_TEST_DOWNLOAD_ID_B")
                .unwrap_or_else(|_| "3147346398".to_string()),
        ];
        let root = std::env::temp_dir().join("wphub-two-download-test-lib");
        for id in &ids {
            start_download(id.clone(), root.clone()).expect("start download");
        }
        assert_eq!(JOBS.lock().unwrap().len(), 2, "两个任务必须同时在跑");

        let both = rt
            .block_on(async {
                tokio::time::timeout(Duration::from_secs(180), async {
                    let mut seen = HashSet::new();
                    loop {
                        match rx.recv().await {
                            Some(Event::Progress { id, bytes, .. })
                                if ids.contains(&id) && bytes > 0 =>
                            {
                                seen.insert(id);
                                if seen.len() == ids.len() {
                                    return true;
                                }
                            }
                            Some(Event::Failed { id, error }) if ids.contains(&id) => {
                                panic!("下载 {id} 失败：{error}");
                            }
                            Some(Event::Done { id, .. }) if ids.contains(&id) => {
                                panic!("下载 {id} 在取消前就完成了；换更大的条目");
                            }
                            Some(_) => {}
                            None => return false,
                        }
                    }
                })
                .await
                .expect("180 秒内没收到两条下载的进度")
            });
        assert!(both, "两条下载必须都产生了进度");

        for id in &ids {
            assert!(cancel_download(id), "任务 {id} 必须还在运行");
        }
        let cancelled = rt
            .block_on(async {
                tokio::time::timeout(Duration::from_secs(60), async {
                    let mut n = 0;
                    loop {
                        match rx.recv().await {
                            Some(Event::Cancelled { id }) if ids.contains(&id) => {
                                n += 1;
                                if n == ids.len() {
                                    return true;
                                }
                            }
                            Some(Event::Failed { id, error }) if ids.contains(&id) => {
                                panic!("取消下载 {id} 变成了失败：{error}");
                            }
                            Some(Event::Done { id, .. }) if ids.contains(&id) => {
                                panic!("下载 {id} 在取消生效前完成了");
                            }
                            Some(_) => {}
                            None => return false,
                        }
                    }
                })
                .await
                .expect("60 秒内没收到两条取消事件")
            });
        assert!(cancelled, "两条下载都必须收到取消事件");
        assert!(JOBS.lock().unwrap().is_empty());
        for id in &ids {
            assert!(!cache_root().join(id).exists(), "{id} 的隔离目录必须删掉");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn cancel_targets_only_the_named_job_and_guard_removes_it() {
        let a = Arc::new(AtomicBool::new(false));
        let b = Arc::new(AtomicBool::new(false));
        JOBS.lock().unwrap().clear();
        JOBS.lock().unwrap().push(Job {
            id: "111".into(),
            cancel: a.clone(),
        });
        JOBS.lock().unwrap().push(Job {
            id: "222".into(),
            cancel: b.clone(),
        });
        assert!(cancel_download("111"));
        assert!(a.load(Ordering::SeqCst));
        assert!(!b.load(Ordering::SeqCst), "取消 111 不能影响 222");
        assert!(!cancel_download("333"));
        {
            let _guard = JobGuard { id: "111".into() };
        }
        assert!(!JOBS.lock().unwrap().iter().any(|j| j.id == "111"));
        assert!(JOBS.lock().unwrap().iter().any(|j| j.id == "222"));
        JOBS.lock().unwrap().clear();
    }
}
