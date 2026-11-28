// SPDX-License-Identifier: MIT
//
//! **单实例 + 唤醒**：任务栏/启动器图标再点一次，不是开第二个窗口，而是把**原来那个**拿回来。
//!
//! 背景（用户实测）：关窗口只是最小化，进程还在；但再点启动器图标时桌面环境又
//! `exec` 了一次 `wallpaper-hub` ⇒ 第二个进程、第二个窗口，两个都"点不动"，
//! 也退不干净。这里用一个固定 socket 把"第二次启动"变成一条 `show` 请求。
//!
//! 协议只有一个来回，纯文本一行：
//!
//! ```text
//! 客户端 → $XDG_RUNTIME_DIR/wallpaper-hub-ui.sock : "show\n"
//! 服务端 → 客户端                                  : "ok\n"
//! ```
//!
//! 判定顺序（[`claim_at`]）：
//!
//! 1. `bind` 成功 ⇒ 本进程是**唯一实例**，起一个线程 `accept`；
//! 2. `bind` 报 `AddrInUse` ⇒ 先 `connect` 问一句：
//!    * 连上并收到 `ok` ⇒ 老实例已经把窗口叫回来了，本进程 **exit(0)**（不再开窗口）；
//!    * 连上但没回话 ⇒ 老实例卡住了；仍然 exit(0)，绝不叠第二个窗口；
//!    * 连不上（`ECONNREFUSED`）⇒ socket 是上次崩溃留下的**死文件**，删掉重新 `bind`。
//!
//! 唤醒本身复用 [`crate::app::Message::ShowWindow`]，也就是托盘「显示主窗口」那条路
//! （`win_activate` 从子进程发 `zcosmic_toplevel_manager_v1.activate`）。

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// socket 文件名（放在 `$XDG_RUNTIME_DIR` 下：登录会话内有效，重启自动清理）。
pub const SOCK_NAME: &str = "wallpaper-hub-ui.sock";

/// 客户端等回话的上限：本机 unix socket，正常是微秒级；超过就是对面卡住了。
const REPLY_TIMEOUT: Duration = Duration::from_millis(800);

/// 单实例命令（目前只有一条：把主窗口叫回来）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmd {
    Show,
}

/// 本进程启动时的身份判定结果。
#[derive(Debug)]
pub enum Startup {
    /// 抢到了 socket：本进程是唯一实例，必须调用 [`serve`] 起监听。
    Primary(UnixListener),
    /// 已有实例，并且它回了 `ok`（窗口正在被叫回来）⇒ 本进程应立刻 exit(0)。
    AlreadyRunning,
    /// 已有实例但没回话（卡住/正在启动）⇒ 也 exit(0)，不许再开第二个窗口。
    AlreadyRunningSilent,
    /// socket 目录建不了 / 删不掉死文件之类的硬错误：照常启动（宁可多一个窗口也别开不了）。
    Failed(String),
}

/// socket 路径：优先 `$XDG_RUNTIME_DIR`，没有就退回 `~/.cache/wallpaper-hub/`。
pub fn sock_path() -> PathBuf {
    sock_path_in(
        std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from),
        std::env::var_os("HOME").map(PathBuf::from),
    )
}

/// 纯函数版本（单测不碰真实环境变量）。
fn sock_path_in(runtime: Option<PathBuf>, home: Option<PathBuf>) -> PathBuf {
    if let Some(dir) = runtime.filter(|d| !d.as_os_str().is_empty()) {
        return dir.join(SOCK_NAME);
    }
    let base = home.unwrap_or_else(|| PathBuf::from("."));
    base.join(".cache").join("wallpaper-hub").join("ui.sock")
}

/// 启动时调用：抢 socket 或通知老实例。
pub fn claim() -> Startup {
    claim_at(&sock_path())
}

/// [`claim`] 的可注入路径版本（单测用临时 socket）。
pub fn claim_at(path: &Path) -> Startup {
    if let Some(dir) = path.parent()
        && let Err(e) = std::fs::create_dir_all(dir)
    {
        return Startup::Failed(format!("建不了 socket 目录 {}：{e}", dir.display()));
    }

    match bind(path) {
        Ok(listener) => Startup::Primary(listener),
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => match notify_at(path) {
            Notify::Shown => Startup::AlreadyRunning,
            Notify::NoReply => Startup::AlreadyRunningSilent,
            Notify::NotRunning => {
                // 死文件：没有进程在 listen。删掉重抢一次。
                if let Err(e) = std::fs::remove_file(path) {
                    return Startup::Failed(format!(
                        "socket {} 存在但没人监听，且删不掉：{e}",
                        path.display()
                    ));
                }
                match bind(path) {
                    Ok(listener) => Startup::Primary(listener),
                    Err(e) => Startup::Failed(format!("重抢 socket {} 失败：{e}", path.display())),
                }
            }
        },
        Err(e) => Startup::Failed(format!("bind {} 失败：{e}", path.display())),
    }
}

fn bind(path: &Path) -> std::io::Result<UnixListener> {
    let listener = UnixListener::bind(path)?;
    // 只允许本用户连（$XDG_RUNTIME_DIR 本身已是 0700，这里再钉一道）。
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    Ok(listener)
}

/// 通知老实例时的三种结局。
#[derive(Debug, PartialEq, Eq)]
enum Notify {
    /// 连上且对面回了 `ok`。
    Shown,
    /// 连上但没回话（超时/写失败）。
    NoReply,
    /// 连不上：socket 是死的。
    NotRunning,
}

fn notify_at(path: &Path) -> Notify {
    let Ok(mut stream) = UnixStream::connect(path) else {
        return Notify::NotRunning;
    };
    let _ = stream.set_read_timeout(Some(REPLY_TIMEOUT));
    let _ = stream.set_write_timeout(Some(REPLY_TIMEOUT));
    if stream.write_all(b"show\n").is_err() || stream.flush().is_err() {
        return Notify::NoReply;
    }
    let mut reply = String::new();
    match BufReader::new(&stream).read_line(&mut reply) {
        Ok(n) if n > 0 && reply.trim() == "ok" => Notify::Shown,
        _ => Notify::NoReply,
    }
}

// ── 服务端：accept 线程 → app 的消息通道 ────────────────────────────────────

/// app 侧收命令的那一端（subscription 启动后从这里取）。
static RX: OnceLock<Mutex<mpsc::Receiver<Cmd>>> = OnceLock::new();

/// 起 accept 线程（幂等）。命令经 channel 交给 iced 的 subscription，不直接碰 UI。
pub fn serve(listener: UnixListener) {
    let (tx, rx) = mpsc::channel();
    if RX.set(Mutex::new(rx)).is_err() {
        return; // 已经起过
    }
    let spawned = std::thread::Builder::new()
        .name("single-instance".into())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let _ = stream.set_read_timeout(Some(REPLY_TIMEOUT));
                let _ = stream.set_write_timeout(Some(REPLY_TIMEOUT));
                let mut line = String::new();
                let read = {
                    let mut reader = BufReader::new(&stream);
                    reader.read_line(&mut line)
                };
                if read.is_err() {
                    continue;
                }
                let reply = match line.trim() {
                    "show" => {
                        // 老实例收到了：把"显示主窗口"塞进 app 的消息队列。
                        let _ = tx.send(Cmd::Show);
                        "ok"
                    }
                    "" => continue, // 探活连接（只 connect 不发东西）
                    _ => "unknown",
                };
                let _ = stream.write_all(format!("{reply}\n").as_bytes());
                let _ = stream.flush();
            }
        });
    if let Err(e) = spawned {
        eprintln!("[single] 起不了 socket 监听线程：{e}（再点启动器会开第二个窗口）");
    } else {
        eprintln!("[single] 单实例 socket 已监听：{}", sock_path().display());
    }
}

/// 命令 → app 消息。阻塞 recv 放进 `spawn_blocking`，不占执行器线程。
pub fn subscription() -> cosmic::iced::Subscription<crate::app::Message> {
    use cosmic::iced::futures::SinkExt;
    use crate::app::Message;

    cosmic::iced::Subscription::run(|| {
        cosmic::iced::stream::channel(
            8,
            |mut out: cosmic::iced::futures::channel::mpsc::Sender<Message>| async move {
                let Some(rx) = RX.get() else { return };
                loop {
                    let got = tokio::task::spawn_blocking(move || {
                        rx.lock().unwrap_or_else(|e| e.into_inner()).recv().ok()
                    })
                    .await;
                    match got {
                        Ok(Some(Cmd::Show)) => {
                            eprintln!("[single] 收到第二次启动的 show 请求 → 唤醒主窗口");
                            if out.send(Message::ShowWindow).await.is_err() {
                                break;
                            }
                        }
                        _ => break,
                    }
                }
            },
        )
    })
}

/// 退出时把 socket 文件删掉（进程退出不会自动删）。
///
/// 只删**自己的**：先看文件还在不在、连不连得上。删失败也无所谓 —— 下次
/// [`claim_at`] 会认出死文件并接管。
pub fn cleanup() {
    let path = sock_path();
    if path.exists() {
        let _ = std::fs::remove_file(&path);
        eprintln!("[single] 已删除 socket {}", path.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_sock(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "wphub-single-{}-{tag}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("ui.sock")
    }

    #[test]
    fn path_prefers_xdg_runtime_dir() {
        let p = sock_path_in(Some("/run/user/1000".into()), None);
        assert_eq!(p, PathBuf::from("/run/user/1000").join(SOCK_NAME));
        let p = sock_path_in(None, Some("/home/dev".into()));
        assert_eq!(
            p,
            PathBuf::from("/home/dev/.cache/wallpaper-hub/ui.sock")
        );
        // 空字符串的 XDG_RUNTIME_DIR 当没有（不能拼出相对路径 "ui.sock"）
        let p = sock_path_in(Some("".into()), Some("/home/dev".into()));
        assert!(p.ends_with(".cache/wallpaper-hub/ui.sock"), "{p:?}");
    }

    #[test]
    fn first_claim_is_primary_and_stale_file_is_taken_over() {
        let path = tmp_sock("stale");
        let _ = std::fs::remove_file(&path);

        // 第一次：抢到
        let first = claim_at(&path);
        assert!(matches!(first, Startup::Primary(_)), "{first:?}");
        assert!(path.exists());
        // 监听没起就走掉 ⇒ 留下一个死 socket 文件（正是崩溃后的状态）
        drop(first);

        // 第二次：认出死文件 ⇒ 删掉、重新当主实例
        let second = claim_at(&path);
        assert!(matches!(second, Startup::Primary(_)), "{second:?}");
        drop(second);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn second_instance_notifies_the_first_and_exits() {
        let path = tmp_sock("notify");
        let _ = std::fs::remove_file(&path);

        let Startup::Primary(listener) = claim_at(&path) else {
            panic!("第一次应该抢到 socket");
        };
        serve(listener);

        // "第二次启动"发 show：服务端线程必须回 ok，并把 Show 交到 app 侧通道
        assert_eq!(notify_at(&path), Notify::Shown);
        let got = RX
            .get()
            .unwrap()
            .lock()
            .unwrap()
            .recv_timeout(Duration::from_secs(2));
        assert_eq!(got, Ok(Cmd::Show), "老实例必须收到 Show");

        // 再走一遍完整判定：只通知，不许再当主实例
        let second = claim_at(&path);
        assert!(matches!(second, Startup::AlreadyRunning), "{second:?}");

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn notify_on_missing_socket_is_not_running() {
        let path = tmp_sock("missing");
        let _ = std::fs::remove_file(&path);
        assert_eq!(notify_at(&path), Notify::NotRunning);
    }
}
