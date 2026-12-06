// SPDX-License-Identifier: MIT
//
//! COSMIC 合成器专用的小工具 —— `zcosmic_toplevel_manager_v1` 的
//! `activate` / `set_minimized` / `close`，以及 `--toplevels` 诊断。
//!
//! 为什么不能只用 iced：
//!
//! * winit 的 Wayland 后端把 `focus_window` / `set_minimized` / `set_visible` 都实现成
//!   **空操作**（源码注释：`You can't unminimize the window on Wayland.`）；
//! * 迷你模式要把主窗口真的最小化（只留右侧 layer-shell 属性条），托盘/单实例要把
//!   窗口还原并聚焦，新重建的窗口要主动请求激活 —— 都得走合成器协议。
//!
//! `activate(toplevel, seat)` 就是任务栏点一下时用的那条请求；COSMIC 会还原并聚焦。
//! 它必须从**外部进程**发（合成器会忽略窗口属主自己激活自己），所以
//! [`request_activate`] 起一个 `--activate-window` 子进程去发。
//!
//! 实现上开**第二个 Wayland 连接**（同一进程可以有多个 `wl_display`），在后台线程里
//! 找 `app_id` 对应的 toplevel。失败只留一行日志，绝不影响退出/内核。

use cosmic_protocols::toplevel_info::v1::client::{
    zcosmic_toplevel_handle_v1, zcosmic_toplevel_info_v1,
};
use cosmic_protocols::toplevel_management::v1::client::zcosmic_toplevel_manager_v1;
use wayland_client::{
    Connection, Dispatch, QueueHandle, event_created_child,
    protocol::{wl_registry, wl_seat},
};

struct Finder {
    info: Option<zcosmic_toplevel_info_v1::ZcosmicToplevelInfoV1>,
    mgr: Option<zcosmic_toplevel_manager_v1::ZcosmicToplevelManagerV1>,
    seat: Option<wl_seat::WlSeat>,
    handles: Vec<(
        zcosmic_toplevel_handle_v1::ZcosmicToplevelHandleV1,
        Option<String>,
        Option<String>,
        Vec<u8>,
    )>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for Finder {
    fn event(
        st: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name, interface, ..
        } = event
        {
            match &*interface {
                "zcosmic_toplevel_info_v1" => st.info = Some(registry.bind(name, 1, qh, ())),
                "zcosmic_toplevel_manager_v1" => st.mgr = Some(registry.bind(name, 1, qh, ())),
                "wl_seat" => {
                    if st.seat.is_none() {
                        st.seat = Some(registry.bind(name, 1, qh, ()));
                    }
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<zcosmic_toplevel_info_v1::ZcosmicToplevelInfoV1, ()> for Finder {
    event_created_child!(Finder, zcosmic_toplevel_info_v1::ZcosmicToplevelInfoV1, [
        zcosmic_toplevel_info_v1::EVT_TOPLEVEL_OPCODE => (zcosmic_toplevel_handle_v1::ZcosmicToplevelHandleV1, ()),
    ]);

    fn event(
        st: &mut Self,
        _info: &zcosmic_toplevel_info_v1::ZcosmicToplevelInfoV1,
        event: zcosmic_toplevel_info_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zcosmic_toplevel_info_v1::Event::Toplevel { toplevel } = event {
            st.handles.push((toplevel, None, None, Vec::new()));
        }
    }
}

impl Dispatch<zcosmic_toplevel_handle_v1::ZcosmicToplevelHandleV1, ()> for Finder {
    fn event(
        st: &mut Self,
        handle: &zcosmic_toplevel_handle_v1::ZcosmicToplevelHandleV1,
        event: zcosmic_toplevel_handle_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some((_, title, app_id, states)) = st.handles.iter_mut().find(|(h, ..)| h == handle) else {
            return;
        };
        match event {
            zcosmic_toplevel_handle_v1::Event::Title { title: t } => *title = Some(t),
            zcosmic_toplevel_handle_v1::Event::AppId { app_id: a } => *app_id = Some(a),
            zcosmic_toplevel_handle_v1::Event::State { state } => *states = state,
            _ => {}
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for Finder {
    fn event(
        _st: &mut Self,
        _s: &wl_seat::WlSeat,
        _e: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<zcosmic_toplevel_manager_v1::ZcosmicToplevelManagerV1, ()> for Finder {
    fn event(
        _st: &mut Self,
        _m: &zcosmic_toplevel_manager_v1::ZcosmicToplevelManagerV1,
        _e: zcosmic_toplevel_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

/// 打开一条独立的 Wayland 连接，并拿到 registry（调用方自己 roundtrip 收全局）。
fn open() -> Result<
    (
        Connection,
        wayland_client::EventQueue<Finder>,
        wl_registry::WlRegistry,
    ),
    String,
> {
    let conn = Connection::connect_to_env().map_err(|e| format!("连不上 Wayland：{e}"))?;
    let q = conn.new_event_queue();
    let qh = q.handle();
    let registry = conn.display().get_registry(&qh, ());
    Ok((conn, q, registry))
}

/// 请求合成器激活 `app_id` 对应的窗口（还原最小化 + 置前 + 聚焦）。
///
/// 阻塞（两次 roundtrip，毫秒级）—— 调用方放后台线程。返回是否真的发出了请求。
pub fn activate(app_id: &str) -> Result<(), String> {
    let (conn, mut q, _registry) = open()?;
    let mut st = Finder {
        info: None,
        mgr: None,
        seat: None,
        handles: Vec::new(),
    };

    q.roundtrip(&mut st).map_err(|e| format!("roundtrip 1: {e}"))?;
    q.roundtrip(&mut st).map_err(|e| format!("roundtrip 2: {e}"))?;

    let Some(mgr) = st.mgr.clone() else {
        return Err("合成器没有 zcosmic_toplevel_manager_v1".into());
    };
    let Some(seat) = st.seat.clone() else {
        return Err("没有 wl_seat".into());
    };

    // 重试：主窗口可能是**刚刚重建**的，toplevel 还没被合成器的 toplevel_info
    // 广播出来。每轮 roundtrip 都会把新到的 toplevel 收进 `st.handles`，最多等 1.5 秒。
    let mut target = None;
    for _ in 0..20 {
        q.roundtrip(&mut st).map_err(|e| format!("roundtrip: {e}"))?;
        target = st
            .handles
            .iter()
            .find(|(_, _, id, _)| id.as_deref() == Some(app_id))
            .map(|(h, ..)| h.clone());
        if target.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(75));
    }
    let Some(target) = target else {
        return Err(format!("没找到 app_id={app_id} 的窗口"));
    };

    mgr.activate(&target, &seat);
    conn.flush().map_err(|e| format!("flush: {e}"))?;
    // 把请求送出去就够了；这里再 roundtrip 一次确保它真的到了合成器。
    q.roundtrip(&mut st).ok();
    Ok(())
}

/// 直接请求合成器最小化/还原 `app_id` 对应的窗口。
///
/// 为什么不用 winit 的 `set_minimized`：这个 Wayland 后端对普通 toplevel 同样是空实现。
/// 迷你模式把主窗藏起来、只留右侧 layer-shell 属性面板，必须真的最小化。
pub fn set_minimized(app_id: &str, minimized: bool) -> Result<(), String> {
    let (conn, mut q, _registry) = open()?;
    let mut st = Finder {
        info: None,
        mgr: None,
        seat: None,
        handles: Vec::new(),
    };
    q.roundtrip(&mut st).map_err(|e| format!("roundtrip 1: {e}"))?;
    q.roundtrip(&mut st).map_err(|e| format!("roundtrip 2: {e}"))?;

    let Some(mgr) = st.mgr.clone() else {
        return Err("合成器没有 zcosmic_toplevel_manager_v1".into());
    };
    let Some(target) = st
        .handles
        .iter()
        .find(|(_, _, id, _)| id.as_deref() == Some(app_id))
        .map(|(h, ..)| h.clone())
    else {
        return Err(format!("没找到 app_id={app_id} 的窗口"));
    };
    if minimized {
        mgr.set_minimized(&target);
    } else {
        mgr.unset_minimized(&target);
    }
    conn.flush().map_err(|e| format!("flush: {e}"))?;
    q.roundtrip(&mut st).ok();
    Ok(())
}

/// 请求合成器关闭 `app_id` 对应的窗口（`zcosmic_toplevel_manager_v1.close`）。
///
/// 给 `--close-window` 验收用：本机没有输入模拟工具，点不到标题栏的 X；
/// 合成器关闭请求和 X 在应用里走同一条 `Message::WindowClose`。
pub fn request_close(app_id: &str) -> Result<(), String> {
    let (conn, mut q, _registry) = open()?;
    let mut st = Finder {
        info: None,
        mgr: None,
        seat: None,
        handles: Vec::new(),
    };
    q.roundtrip(&mut st).map_err(|e| format!("roundtrip 1: {e}"))?;
    q.roundtrip(&mut st).map_err(|e| format!("roundtrip 2: {e}"))?;

    let Some(mgr) = st.mgr.clone() else {
        return Err("合成器没有 zcosmic_toplevel_manager_v1".into());
    };
    let Some(target) = st
        .handles
        .iter()
        .find(|(_, _, id, _)| id.as_deref() == Some(app_id))
        .map(|(h, ..)| h.clone())
    else {
        return Err(format!("没找到 app_id={app_id} 的窗口"));
    };
    mgr.close(&target);
    conn.flush().map_err(|e| format!("flush: {e}"))?;
    q.roundtrip(&mut st).ok();
    Ok(())
}

/// 诊断：把合成器里**所有** toplevel 的 app_id / 标题 / 状态打出来（`--toplevels`）。
///
/// 用来验证关窗/重建/单实例：主窗口的 app_id 消失说明窗口真的关了（托盘进程还在）；
/// 再次 Show 后同一个 app_id 重新出现且没有重复条目。
pub fn dump_toplevels() -> Result<(), String> {
    let (_conn, mut q, _registry) = open()?;
    let mut st = Finder {
        info: None,
        mgr: None,
        seat: None,
        handles: Vec::new(),
    };
    q.roundtrip(&mut st).map_err(|e| format!("roundtrip 1: {e}"))?;
    q.roundtrip(&mut st).map_err(|e| format!("roundtrip 2: {e}"))?;

    for (_, title, app_id, states) in &st.handles {
        // 协议里 state 是 `array`，wire 上是若干 little-endian u32；wayland-client 给的是
        // 原始字节，必须按 4 字节一组解，否则会打成 "minimized,?,?,?"。
        let names: Vec<&str> = states
            .chunks_exact(4)
            .map(|c| match u32::from_le_bytes([c[0], c[1], c[2], c[3]]) {
                1 => "minimized",
                2 => "activated",
                3 => "maximized",
                4 => "fullscreen",
                _ => "?",
            })
            .collect();
        println!(
            "{}\t{}\t{}",
            app_id.as_deref().unwrap_or("<none>"),
            title.as_deref().unwrap_or("<none>"),
            if names.is_empty() {
                "-".to_string()
            } else {
                names.join(",")
            }
        );
    }
    Ok(())
}

/// 本程序的 app_id（toplevel 的 app_id 也是它）。
pub const APP_ID: &str = "io.github.wallpaperhub.WallpaperHub";

/// 后台线程版本：失败只打日志。
pub fn activate_in_background(app_id: &'static str) {
    std::thread::Builder::new()
        .name("win-activate".into())
        .spawn(move || match activate(app_id) {
            Ok(()) => eprintln!("[window] 已请求合成器激活 {app_id}"),
            Err(e) => eprintln!("[window] 激活 {app_id} 失败：{e}"),
        })
        .ok();
}

/// 托盘「显示主窗口」用：**起一个自己的子进程**去发 activate。
///
/// 为什么不直接在本进程里发：COSMIC 会忽略"窗口属主自己激活自己"的请求
/// （防自我置前），实测同一份协议代码从外部进程发就生效、在本进程内发没反应。
/// 子进程（`--activate-window`）没有 toplevel，在合成器眼里是普通客户端，请求被接受。
pub fn request_activate() {
    use std::process::{Command, Stdio};
    let exe = std::env::current_exe().unwrap_or_else(|_| "wallpaper-hub".into());
    match Command::new(exe)
        .arg("--activate-window")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
    {
        Ok(mut child) => {
            // 不阻塞 UI：等它退出交给后台线程
            std::thread::Builder::new()
                .name("win-activate-wait".into())
                .spawn(move || {
                    let _ = child.wait();
                })
                .ok();
        }
        Err(e) => {
            eprintln!("[window] 起不了激活子进程（{e}），退回本进程内 activate");
            activate_in_background(APP_ID);
        }
    }
}

