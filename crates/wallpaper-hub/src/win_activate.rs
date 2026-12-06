// SPDX-License-Identifier: MIT
//
//! 把主窗口从"最小化"里拿回来 —— 走合成器的 `zcosmic_toplevel_manager_v1.activate`。
//!
//! 为什么不能只用 iced：
//!
//! * Wayland **没有** "隐藏窗口" 这个动作（winit 的 `set_visible` 在 Wayland 是空实现），
//!   所以关窗口只能**最小化**（这是 Wayland 的"藏起来"）；
//! * 而 winit 的 `set_minimized(false)` 在 Wayland 上也是**空实现**
//!   （源码注释：`You can't unminimize the window on Wayland.`）。
//!
//! 唯一能把它拿回来的，就是任务栏点一下时用的那条协议请求：`activate(toplevel, seat)`。
//! COSMIC 会把它还原并聚焦（实测：最小化后截图里窗口消失，activate 后原样回来）。
//!
//! 实现上开**第二个 Wayland 连接**（同一进程可以有多个 `wl_display`），在后台线程里
//! 找 `app_id` 对应的 toplevel 然后 activate。失败只留一行日志，绝不影响退出/内核。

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
    let Some(target) = st
        .handles
        .iter()
        .find(|(_, _, id, _)| id.as_deref() == Some(app_id))
        .map(|(h, ..)| h.clone())
    else {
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

/// 诊断：把合成器里**所有** toplevel 的 app_id / 标题 / 状态打出来（`--toplevels`）。
///
/// 用来验证"关窗口只是最小化、再启动只是唤醒同一个窗口"：状态里的 `minimized`
/// 出现/消失是证据，同一 app_id 出现两次就是"开了第二个窗口"。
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

