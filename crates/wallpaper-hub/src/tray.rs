// SPDX-License-Identifier: MIT
//
//! 托盘（StatusNotifierItem）：窗口隐藏之后**唯一**能把它找回来的入口。
//!
//! 菜单只有两项 —— `显示主窗口` / `退出`：
//!
//! * 点图标（左键 Activate）也等于「显示主窗口」；
//! * `退出` 只发一条 [`Message::Quit`]，真正的收尾（停内核 → 退事件循环）在 app 里
//!   走**同一条** `quit()` 路径，托盘自己不碰 systemctl（否则退出逻辑就有两份）。
//!
//! ksni 的 blocking API 在**自己的线程**里跑 D-Bus 服务，回调只做一次 `mpsc::send`
//! （非阻塞），不会把菜单卡住。

use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};

use cosmic::iced::futures::SinkExt;
use cosmic::iced::Subscription;
use ksni::blocking::{Handle, TrayMethods};

use crate::app::Message;

/// 托盘 → app 的命令（只有两条，和菜单一一对应）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmd {
    Show,
    Quit,
}

/// app 侧收命令的那一端（subscription 启动后从这里取）。
static RX: OnceLock<Mutex<mpsc::Receiver<Cmd>>> = OnceLock::new();
/// 托盘服务的句柄：放着别 drop（drop 不会立刻停服务，但留着能显式 shutdown）。
static HANDLE: Mutex<Option<Handle<HubTray>>> = Mutex::new(None);

struct HubTray {
    tx: mpsc::Sender<Cmd>,
}

impl ksni::Tray for HubTray {
    fn id(&self) -> String {
        // 与 APP_ID 一致：同一个 app 只有一个托盘项，重启后位置也稳定
        "io.github.wallpaperhub.WallpaperHub".into()
    }

    fn title(&self) -> String {
        "Wallpaper Hub".into()
    }

    fn icon_name(&self) -> String {
        // 已安装到 hicolor 的应用图标（resources/icons/.../icon.svg）
        "io.github.wallpaperhub.WallpaperHub".into()
    }

    /// 左键点图标 = 显示主窗口（和菜单第一项同一条命令）。
    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.tx.send(Cmd::Show);
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::*;
        vec![
            StandardItem {
                label: "显示主窗口".into(),
                icon_name: "window-restore-symbolic".into(),
                activate: Box::new(|t: &mut Self| {
                    let _ = t.tx.send(Cmd::Show);
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "退出".into(),
                icon_name: "application-exit-symbolic".into(),
                activate: Box::new(|t: &mut Self| {
                    // 只发命令：停内核 + 退事件循环在 app 的 quit() 里统一做
                    let _ = t.tx.send(Cmd::Quit);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

/// 注册托盘（幂等）。失败只留一行日志 —— 没有托盘时窗口仍可用，只是隐藏后
/// 得靠 `systemctl --user stop wallpaper-hub` 结束。
pub fn spawn() {
    let (tx, rx) = mpsc::channel();
    if RX.set(Mutex::new(rx)).is_err() {
        return; // 已经起过
    }
    match (HubTray { tx }).spawn() {
        Ok(handle) => {
            if let Ok(mut slot) = HANDLE.lock() {
                *slot = Some(handle);
            }
            eprintln!(
                "[tray] 托盘已注册：COSMIC 面板右侧「通知托盘」里（点图标=显示主窗口；菜单：显示主窗口 / 退出）"
            );
        }
        Err(e) => eprintln!("[tray] 托盘注册失败：{e}（隐藏窗口后只能用 systemctl 结束本程序）"),
    }
}

/// 退出时把图标摘掉（进程退出 D-Bus 也会掉，但主动摘不会在面板上留一个死图标）。
///
/// ⚠ **不能 `.wait()`**：那是阻塞等待 D-Bus 服务收尾，托盘线程一旦卡住就会把
/// `quit()`/`Drop` 拖住 —— 进程停在内核已停、事件循环还没退的状态（实测踩过）。
/// 只把 shutdown 请求丢出去就返回，剩下的交给进程退出时关闭的 D-Bus 连接。
pub fn shutdown() {
    if let Ok(mut slot) = HANDLE.lock()
        && let Some(handle) = slot.take()
    {
        drop(handle.shutdown());
    }
}

/// 托盘命令 → app 消息。阻塞 recv 放进 `spawn_blocking`，不占执行器线程。
pub fn subscription() -> Subscription<Message> {
    Subscription::run(|| {
        cosmic::iced::stream::channel(
            8,
            |mut out: cosmic::iced::futures::channel::mpsc::Sender<Message>| async move {
                let Some(rx) = RX.get() else { return };
                let rx = rx;
                loop {
                    let got = tokio::task::spawn_blocking(move || {
                        rx.lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .recv()
                            .ok()
                    })
                    .await;
                    let cmd = match got {
                        Ok(Some(cmd)) => cmd,
                        _ => break,
                    };
                    let msg = match cmd {
                        Cmd::Show => Message::ShowWindow,
                        Cmd::Quit => Message::Quit,
                    };
                    if out.send(msg).await.is_err() {
                        break;
                    }
                }
            },
        )
    })
}
