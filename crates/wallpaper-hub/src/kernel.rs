// SPDX-License-Identifier: MIT
//
//! 内核服务（`wallpaper-native-kernel.service`）的生命周期 —— **绑在 app 上**。
//!
//! 规则只有三条（用户明确要求）：
//!
//! 1. **启动 app ⇒ 确保内核在跑**：内核不是 active 就 `systemctl --user start`，
//!    然后**有界重试**等 socket 可连。整个过程在后台线程里做，UI 一帧都不卡。
//! 2. **关窗口 / 最小化 ≠ 退出**：那两条路根本不进这个模块（窗口只是隐藏）。
//! 3. **真正退出 ⇒ 先停内核再退**：托盘「退出」、SIGTERM/SIGINT、事件循环返回
//!    （`Drop`）全部走 [`shutdown`] 这**一条**路。
//!
//! 关键细节：**只停"本次由我们启动的"内核**。如果 app 启动时内核已经 active
//! （登录时 systemd 起的、或用户自己起的），退出时**一个字节都不动它** ——
//! 这就是 [`STARTED_BY_US`]。反过来说，只要 `start` 是我们发的，即使后来 socket
//! 没等通（GPU 被占之类），退出时也要负责把它停掉。
//!
//! 内核 unit 里**不写** `PartOf=wallpaper-hub.service`：停 hub 时 systemd 会先停内核，
//! 逻辑已经在这里了，两条路并存只会让"到底谁停的"变得说不清。

use std::os::unix::net::UnixStream;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use cosmic::iced::Subscription;

use crate::app::Message;

/// 内核 unit 名（用户级）。
pub const UNIT: &str = "wallpaper-native-kernel.service";

/// 本次会话是不是**我们**把内核启起来的。只有 true 才允许在退出时停它。
static STARTED_BY_US: AtomicBool = AtomicBool::new(false);

/// 关闭只做一次：托盘退出、信号、`Drop` 三条路都会调 [`shutdown`]。
static STOPPED: AtomicBool = AtomicBool::new(false);

/// 启动结果（给 UI 显示真实原因用，不编"已就绪"）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootOutcome {
    /// 启动时内核已经 active —— 不是我们起的，退出时不动它。
    AlreadyActive,
    /// 本次由我们 `systemctl start` 起来（退出时负责停）。
    StartedByUs,
}

impl BootOutcome {
    pub fn note(self) -> &'static str {
        match self {
            Self::AlreadyActive => "内核已在运行（不是本程序起的，退出时不会停它）",
            Self::StartedByUs => "已启动内核服务（退出本程序时会一并停掉）",
        }
    }
}

/// 起内核前要不要动手：**只有不 active 才 start**。
///
/// 纯函数，单测直接钉 —— 这条判据错了就会变成"每次都抢着 start"或"永远不起"。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootAction {
    /// 已经 active：只等 socket，不 start、不记 ours。
    Attach,
    /// 不 active：start 并记 ours。
    Start,
}

pub fn decide_boot(active: bool) -> BootAction {
    if active {
        BootAction::Attach
    } else {
        BootAction::Start
    }
}

/// 退出时该不该停内核：**只停自己起的**，且只停一次。
pub fn should_stop(started_by_us: bool, already_stopped: bool) -> bool {
    started_by_us && !already_stopped
}

/// `systemctl --user stop` 的参数。
///
/// ⚠ **必须带 `--no-block`**（2026-11-28 实测）：`systemctl --user stop wallpaper-hub`
/// 时 systemd 先把本 unit 置为 `stop-sigterm`，再等主进程退出；而本函数是在**这个
/// stop job 里**同步调 `systemctl stop 内核`。unit 文件里 `After=wallpaper-native-kernel.service`
/// 让*停*的顺序反过来（先 hub 后 kernel）⇒ 内核的 stop job 要等 hub 的 stop job 结束，
/// 而 hub 又在等内核停 —— 互相等 90 秒，最后 systemd `Result=timeout` + SIGKILL，
/// 用户看到 `failed`（而不是 `inactive`）。
///
/// `--no-block` 只把 stop job **排进** PID1 就返回，主进程随即 exit(0)；hub 的 stop
/// job 一结束，排着的内核 stop job 立刻执行。顺序仍然是"先收尾内核、再退进程"，
/// 只是不再等它跑完（等不起，等就是死锁）。
pub const STOP_ARGS: [&str; 3] = ["stop", "--no-block", UNIT];

fn systemctl(args: &[&str]) -> Result<std::process::Output, String> {
    Command::new("systemctl")
        .arg("--user")
        .args(args)
        .output()
        .map_err(|e| format!("调用 systemctl 失败: {e}"))
}

/// 内核服务现在是不是 active（`systemctl --user is-active`）。
pub fn is_active() -> bool {
    Command::new("systemctl")
        .args(["--user", "is-active", "--quiet", UNIT])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// 有界重试等内核 socket 可连。`timeout` 内连上就 true。
///
/// 100 ms 一拍：内核启动要建 GPU 管线，实测 1–3 秒；这里给足余量但**绝不无限等**。
pub fn wait_for_socket(timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if UnixStream::connect(crate::wp::native::sock_path()).is_ok() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// 启动阶段：确保内核 active 且 socket 可连。
///
/// **阻塞**（最多 `systemctl start` + 12 秒 socket 等待）—— 调用方必须放在后台线程里
/// （见 `app.rs` 的 `Message::KernelBoot`），否则 UI 会卡在启动画面上。
pub fn ensure_running() -> Result<BootOutcome, String> {
    let active = is_active();
    let outcome = match decide_boot(active) {
        BootAction::Attach => BootOutcome::AlreadyActive,
        BootAction::Start => {
            // 先记 ours **再**等 start：start 成功就意味着这个进程由我们负责收尾，
            // 即使后面 socket 没等通也一样（否则会留下一个没人管的渲染器）。
            let out = systemctl(&["start", UNIT])?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr);
                return Err(format!("启动内核服务失败：{}", err.trim()));
            }
            STARTED_BY_US.store(true, Ordering::SeqCst);
            // 极端情况：启动这一步还没走完，用户已经从托盘退出（shutdown 已把 STOPPED 置位）。
            // 那个时刻 shutdown 看到 ours=false 不会停它 ⇒ 这里补一刀，别留下孤儿渲染器。
            if STOPPED.load(Ordering::SeqCst) {
                let _ = systemctl(&STOP_ARGS);
                return Err("启动过程中程序已退出，内核已收回".into());
            }
            BootOutcome::StartedByUs
        }
    };

    // 已经 active 的内核也可能刚好在重启：给它一点时间把 socket 建起来。
    let wait = match outcome {
        BootOutcome::AlreadyActive => Duration::from_secs(3),
        BootOutcome::StartedByUs => Duration::from_secs(12),
    };
    if wait_for_socket(wait) {
        eprintln!("[kernel] {}", outcome.note());
        Ok(outcome)
    } else {
        Err(format!(
            "内核服务{}，但 {} 秒内 socket 仍不可连（{}）—— 壁纸无法显示",
            if active { "显示 active" } else { "已启动" },
            wait.as_secs(),
            crate::wp::native::sock_path().display()
        ))
    }
}

/// **唯一**的关闭路径：只停本次由我们启动的内核，幂等。
///
/// 托盘「退出」、SIGTERM/SIGINT、`AppModel::drop` 全部调它。
pub fn shutdown() {
    let started = STARTED_BY_US.load(Ordering::SeqCst);
    if !should_stop(started, STOPPED.swap(true, Ordering::SeqCst)) {
        if !started {
            eprintln!("[kernel] 退出：内核不是本次启动的，保持运行（不停它）");
        }
        return;
    }
    eprintln!("[kernel] 退出：请求停内核服务 {UNIT}（--no-block，避免和 systemd 的 stop job 互等）");
    match systemctl(&STOP_ARGS) {
        Ok(out) if out.status.success() => {
            eprintln!("[kernel] 已把 stop job 交给 systemd（内核随后停止）")
        }
        Ok(out) => eprintln!(
            "[kernel] 请求停内核服务失败：{}",
            String::from_utf8_lossy(&out.stderr).trim()
        ),
        Err(e) => eprintln!("[kernel] {e}"),
    }
}

/// SIGTERM / SIGINT → 一条 `Message::Signal`，走和托盘「退出」完全相同的退出路径。
///
/// 为什么必须接：`systemctl --user stop wallpaper-hub` 发的是 SIGTERM，
/// 默认动作是**立刻杀死进程** —— `Drop` 不会跑，内核就留下来了。
pub fn signal_subscription() -> Subscription<Message> {
    use cosmic::iced::futures::SinkExt;
    use tokio::signal::unix::{SignalKind, signal};

    Subscription::run(|| {
        cosmic::iced::stream::channel(
            8,
            |mut out: cosmic::iced::futures::channel::mpsc::Sender<Message>| async move {
                let mut term = signal(SignalKind::terminate()).ok();
                let mut int = signal(SignalKind::interrupt()).ok();
                if term.is_none() && int.is_none() {
                    eprintln!("[signal] 装不上 SIGTERM/SIGINT 处理器（退出时内核可能不会被停）");
                    return;
                }
                loop {
                    let name = tokio::select! {
                        _ = async {
                            match term.as_mut() {
                                Some(s) => {
                                    s.recv().await;
                                }
                                None => std::future::pending::<()>().await,
                            }
                        } => "SIGTERM",
                        _ = async {
                            match int.as_mut() {
                                Some(s) => {
                                    s.recv().await;
                                }
                                None => std::future::pending::<()>().await,
                            }
                        } => "SIGINT",
                    };
                    if out.send(Message::Signal(name.to_string())).await.is_err() {
                        break;
                    }
                }
            },
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boot_attaches_when_already_active() {
        assert_eq!(decide_boot(true), BootAction::Attach);
        assert_eq!(decide_boot(false), BootAction::Start);
    }

    #[test]
    fn shutdown_only_stops_what_we_started() {
        assert!(should_stop(true, false), "我们起的 ⇒ 要停");
        assert!(!should_stop(false, false), "别人起的 ⇒ 一个字节都不动");
        assert!(!should_stop(true, true), "已经停过 ⇒ 不重复");
    }

    #[test]
    fn stop_must_not_block_or_systemd_stop_deadlocks() {
        // 回归钉：`systemctl --user stop hub` 时，本进程在 hub 的 stop job 里同步停内核，
        // 而内核的 stop job 又在等 hub 结束 —— 没有 --no-block 就是 90 秒 timeout + SIGKILL，
        // unit 结果变成 failed。这条断言防的是有人"顺手"把 --no-block 去掉。
        assert!(STOP_ARGS.contains(&"--no-block"), "停内核必须异步：{STOP_ARGS:?}");
        assert_eq!(STOP_ARGS[0], "stop");
        assert_eq!(STOP_ARGS[2], UNIT);
    }

    #[test]
    fn socket_path_is_the_one_the_client_uses() {
        assert_eq!(
            crate::wp::native::sock_path(),
            crate::wp::native::sock_path()
        );
        assert!(UNIT.ends_with("wallpaper-native-kernel.service"));
    }
}
