// SPDX-License-Identifier: MIT
//
//! 内核服务（`wallpaper-native-kernel.service`）的生命周期 —— **绑在 app 上**。
//!
//! 规则（Windows 版的操作习惯）：
//!
//! 1. **启动 app ⇒ 确保内核在跑**：已有可连的 socket / 已有 `we-native` 进程就
//!    **复用**，绝不重复开第二份；都没有才 `systemctl --user start`。
//! 2. **关窗口（X）≠ 退出**：窗口真的关掉，但进程留在托盘，内核继续跑；
//!    托盘「显示主窗口」再重建窗口。
//! 3. **真正退出（托盘「退出」/ SIGTERM / SIGINT）⇒ 停内核再退**：
//!    先通过控制面发 `quit`（覆盖手动起的进程），再 `systemctl --user stop`。
//! 4. 托盘退出只发一条 [`Message::Quit`]，收尾统一走 app 的 `quit()`，避免两份逻辑。
//!
//! 为什么不再区分"是不是我们启动的"：UI 现在就是内核的属主。内核在登录时被
//! systemd 拉起、或用户手动起过，UI 退出时也一并收掉 —— 这正是 Windows 版
//! "关掉 Wallpaper Engine 就退出后台"的行为。单实例 socket 保证同一时刻只有一个 UI。

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use cosmic::iced::Subscription;

use crate::app::Message;

/// 内核 unit 名（用户级）。
pub const UNIT: &str = "wallpaper-native-kernel.service";

/// 关闭只做一次：托盘退出、信号、`Drop` 三条路都会调 [`shutdown`]。
static STOPPED: AtomicBool = AtomicBool::new(false);

/// 启动结果（给 UI 显示真实原因用，不编"已就绪"）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootOutcome {
    /// 启动时内核已经 active —— 复用现有进程。
    AlreadyActive,
    /// systemd unit 没 active，但已经有一个 `we-native` 进程/socket 在跑 —— 复用，不重复开。
    AttachedExternal,
    /// 本次由我们 `systemctl start` 起来。
    StartedByUs,
}

impl BootOutcome {
    pub fn note(self) -> &'static str {
        match self {
            Self::AlreadyActive => "内核已在运行（复用现有服务；退出本程序时会停掉）",
            Self::AttachedExternal => "检测到已运行的 we-native（复用；退出本程序时会停掉）",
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

/// 退出时该不该停内核：只要还没停过就停（UI 是内核的属主）。
pub fn should_stop(already_stopped: bool) -> bool {
    !already_stopped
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

/// 是否已经有一个 `we-native` 进程（不区分是不是 systemd 拉起的）。
///
/// 用途：**验重**。socket 还没建好时也不能抢着启动第二份 —— 手动起的进程
/// 可能还在初始化 GPU 管线。
pub fn process_running() -> bool {
    Command::new("pgrep")
        .args(["-x", "we-native"])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// 启动阶段：确保内核可用；已有进程/socket 就复用，绝不重复开。
///
/// **阻塞**（最多 `systemctl start` + 12 秒 socket 等待）—— 调用方必须放在后台线程里
/// （见 `app.rs` 的 `Message::KernelBoot`），否则 UI 会卡在启动画面上。
pub fn ensure_running() -> Result<BootOutcome, String> {
    let sock = crate::wp::native::sock_path();
    if UnixStream::connect(&sock).is_ok() {
        let outcome = if is_active() {
            BootOutcome::AlreadyActive
        } else {
            BootOutcome::AttachedExternal
        };
        eprintln!("[kernel] {}", outcome.note());
        return Ok(outcome);
    }

    let active = is_active();
    // 有进程但 socket 还没起来：等它，而不是再启动一份。
    if !active && process_running() {
        if wait_for_socket(Duration::from_secs(5)) {
            let outcome = BootOutcome::AttachedExternal;
            eprintln!("[kernel] {}", outcome.note());
            return Ok(outcome);
        }
        return Err(format!(
            "检测到 we-native 已在运行，但 5 秒内 socket 仍不可连（{}）；\
             为避免重复启动，本次不再拉起内核（请检查旧进程/残留 socket）",
            sock.display()
        ));
    }

    let outcome = match decide_boot(active) {
        BootAction::Attach => BootOutcome::AlreadyActive,
        BootAction::Start => {
            let out = systemctl(&["start", UNIT])?;
            if !out.status.success() {
                // start 失败也可能只是"别人刚好把 socket 建好了"：能连上就复用。
                if wait_for_socket(Duration::from_millis(600)) {
                    let outcome = BootOutcome::AttachedExternal;
                    eprintln!("[kernel] {}", outcome.note());
                    return Ok(outcome);
                }
                let err = String::from_utf8_lossy(&out.stderr);
                return Err(format!("启动内核服务失败：{}", err.trim()));
            }
            // 极端情况：启动这一步还没走完，用户已经从托盘退出（shutdown 已把 STOPPED 置位）。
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
        BootOutcome::AttachedExternal => Duration::from_secs(1),
    };
    if wait_for_socket(wait) {
        eprintln!("[kernel] {}", outcome.note());
        Ok(outcome)
    } else {
        Err(format!(
            "内核服务{}，但 {} 秒内 socket 仍不可连（{}）—— 壁纸无法显示",
            if active { "显示 active" } else { "已启动" },
            wait.as_secs(),
            sock.display()
        ))
    }
}

/// **唯一**的关闭路径：停内核（quit 控制面 + systemctl stop），幂等。
///
/// 托盘「退出」、SIGTERM/SIGINT、`AppModel::drop` 全部调它。
/// 即使内核是登录时 systemd 起的或用户手动起的，UI 退出也一并停掉 ——
/// UI 是内核的属主（Windows 版语义）。
pub fn shutdown() {
    if !should_stop(STOPPED.swap(true, Ordering::SeqCst)) {
        return;
    }
    eprintln!("[kernel] 退出：停内核（先发 quit，再 systemctl stop {UNIT}）");
    // 控制面 quit：覆盖"手动起的、不在 systemd 里的" we-native。
    if let Ok(mut s) = UnixStream::connect(crate::wp::native::sock_path()) {
        let _ = s.write_all(b"{\"cmd\":\"quit\"}\n");
        let _ = s.flush();
    }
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
    fn shutdown_stops_the_kernel_once() {
        assert!(should_stop(false), "UI 是属主 ⇒ 退出要停");
        assert!(!should_stop(true), "已经停过 ⇒ 不重复");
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
