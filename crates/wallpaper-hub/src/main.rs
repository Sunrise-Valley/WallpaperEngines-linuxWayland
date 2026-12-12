// SPDX-License-Identifier: MIT

mod app;
mod color_wheel;
mod config;
mod i18n;
mod io_limits;
mod kernel;
mod promo;
mod wallpaper_prefs;
mod single;
mod tray;
mod ui;
mod we_ui;
mod win_activate;
mod wp;

fn main() -> cosmic::iced::Result {
    // --version / --help answer without starting the UI, so a package smoke test
    // (`wallpaper-hub --version`) works in a headless shell with no display.
    if let Some(first) = std::env::args().nth(1) {
        match first.as_str() {
            "--version" | "-V" => {
                println!("wallpaper-hub {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            // 内部辅助：托盘「显示主窗口」用它起一个**没有窗口的子进程**去请求合成器
            // 激活主窗口（COSMIC 会忽略窗口属主自己激活自己的请求，外部客户端才生效）。
            "--activate-window" => {
                let code = match win_activate::activate(win_activate::APP_ID) {
                    Ok(()) => 0,
                    Err(e) => {
                        eprintln!("[window] 激活失败：{e}");
                        1
                    }
                };
                std::process::exit(code);
            }
            // 诊断：请求合成器关闭主窗口 —— 和标题栏 X 走同一条关闭路径。
            // 本机没有输入模拟工具，用 `--close-window` 验收"关窗留托盘、再开能重建"。
            "--close-window" => {
                let code = match win_activate::request_close(win_activate::APP_ID) {
                    Ok(()) => 0,
                    Err(e) => {
                        eprintln!("[window] 关闭失败：{e}");
                        1
                    }
                };
                std::process::exit(code);
            }
            // 诊断：按 app_id 最小化/还原任意 toplevel（截图壁纸时把其它窗口挪开）。
            "--minimize-app" | "--unminimize-app" => {
                let on = first == "--minimize-app";
                let app_id = std::env::args().nth(2).unwrap_or_default();
                if app_id.is_empty() {
                    eprintln!("用法：wallpaper-hub --minimize-app <app_id>");
                    std::process::exit(2);
                }
                let code = match win_activate::set_minimized(&app_id, on) {
                    Ok(()) => 0,
                    Err(e) => {
                        eprintln!("[window] {} 失败：{e}", if on { "最小化" } else { "还原" });
                        1
                    }
                };
                std::process::exit(code);
            }
            // 诊断：列出合成器里所有 toplevel（app_id / 标题 / 状态）。
            // 验收"关窗口是否真的从任务栏消失、再开是否重建同一个 app_id"用它。
            "--toplevels" => {
                let code = match win_activate::dump_toplevels() {
                    Ok(()) => 0,
                    Err(e) => {
                        eprintln!("[window] 列 toplevel 失败：{e}");
                        1
                    }
                };
                std::process::exit(code);
            }
            "--help" | "-h" => {
                println!(
                    "wallpaper-hub {} — COSMIC front-end for the native Wallpaper Engine kernel\n\n\
                     Usage: wallpaper-hub [--page <name>] [--apply-first] [--win-w N] [--win-h N] [--mini]\n\n\
                     The UI talks to the kernel over $XDG_RUNTIME_DIR/we-native.sock;\n\
                     it starts the kernel service on launch (reusing an existing one) and\n\
                     stops it when you quit from the tray. Closing the window keeps the\n\
                     app in the tray; use the tray to show it again or quit.",
                    env!("CARGO_PKG_VERSION")
                );
                std::process::exit(0);
            }
            _ => {}
        }
    }

    // ★ 单实例：任务栏/启动器图标再点一次 ≠ 开第二个窗口。
    //   抢不到 socket 就说明已经有一个在跑 —— 给它发一条 `show`（它走托盘「显示主窗口」
    //   同一条路把窗口从最小化里叫回来），本进程**立刻退出**，绝不叠第二个窗口。
    //   放在 i18n / 主题 / 事件循环之前：第二实例的开销就是一次 connect + 一行文本。
    match single::claim() {
        single::Startup::Primary(listener) => single::serve(listener),
        single::Startup::AlreadyRunning => {
            eprintln!("[single] 已有实例在运行，已请求它显示主窗口 ⇒ 本进程退出（不开第二个窗口）");
            std::process::exit(0);
        }
        single::Startup::AlreadyRunningSilent => {
            eprintln!(
                "[single] 已有实例占着 socket 但没回话（可能正在启动）⇒ 本进程退出，避免开出第二个窗口"
            );
            std::process::exit(0);
        }
        single::Startup::Failed(e) => {
            eprintln!("[single] {e} ⇒ 继续启动（这次可能有两个窗口）");
        }
    }

    // Get the system's preferred languages.
    let requested_languages = i18n_embed::DesktopLanguageRequester::requested_languages();

    // Enable localizations to be applied.
    i18n::init(&requested_languages);

    // 支持 --page <名字> 直接打开某一页（脚本化验证）；--apply-first 自动应用第一个壁纸
    let flags = std::env::args().skip(1).collect::<Vec<_>>().join(" ");

    // Settings for configuring the application window and iced runtime.
    // 默认尺寸 = app::WIN_DEFAULT（1488×900）：默认档（中 280）刚好一排 3 列、
    // 右侧只留 16 px 余量（1400 只能排 2 列 + 一小列空白，见 app.rs 里那段推导）。
    let mut settings = cosmic::app::Settings::default()
        .size(cosmic::iced::Size::new(
            app::WIN_DEFAULT.0,
            app::WIN_DEFAULT.1,
        ))
        .size_limits(
            cosmic::iced::Limits::NONE
                // 主窗口的布局下限：再窄右栏和缩略图网格就排不开了。
                .min_width(app::WIN_MIN.0)
                .min_height(app::WIN_MIN.1),
        )
        // ★ 关窗口 ≠ 退出进程：X 会真的销毁窗口（从任务栏消失），桌面上不留任何
        //   本程序窗口；程序留在托盘、内核照常跑，托盘「显示主窗口」重建窗口。
        //   libcosmic 用 iced::daemon 起事件循环，零窗口时事件循环不会退出。
        //   真正退出只有一条路：托盘「退出」或 SIGTERM/SIGINT（见 app::quit）。
        .exit_on_close(false);

    // --win-w / --win-h <像素>：只给**截图**用 —— 把窗口放到想要的尺寸再截
    // （本机没有输入模拟工具，改不了窗口大小）。两个都省 = 用默认尺寸。
    let argv: Vec<String> = std::env::args().collect();
    let arg_of = |name: &str| -> Option<f32> {
        argv.iter()
            .position(|a| a == name)
            .and_then(|i| argv.get(i + 1))
            .and_then(|s| s.parse::<f32>().ok())
    };
    let win_w = arg_of("--win-w");
    let win_h = arg_of("--win-h");
    if win_w.is_some() || win_h.is_some() {
        let w = win_w.unwrap_or(app::WIN_DEFAULT.0);
        let h = win_h.unwrap_or(app::WIN_DEFAULT.1);
        settings = settings.size(cosmic::iced::Size::new(w, h));
    }

    // 诊断：`WPHUB_DUMP_THEME=1` 打印主题各层的 alpha（核对半透明用的是哪一档）
    we_ui::dump_theme_layers();

    // 诊断：任何线程 panic 都要留下痕迹（std 默认只打 panic! 那一行到 stderr，
    // 而 systemd 下 stderr 也可能被 journal 吞掉；这里显式带线程名 + backtrace）。
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        eprintln!(
            "[panic] 线程 {:?}: {info}",
            std::thread::current().name().unwrap_or("<unnamed>")
        );
        default_hook(info);
    }));

    // Starts the application's event loop with the CLI flags as flags.
    let t0 = std::time::Instant::now();
    let res = cosmic::app::run::<app::AppModel>(settings, flags);
    // 事件循环**返回**是"静默退出"的唯一看不见的出口：run 正常返回 ⇒ 进程退出码 0、
    // 没有任何 panic/error（journal 里只剩 systemd 的 Consumed 行）。这里把它钉出来。
    //
    // 退出闸门：AppModel::drop 已经调过 `kernel::shutdown()`（停掉 UI 属主的内核）；
    // 这里再调一次是因为 `run` 返回的路径上 Drop 的时机依赖实现，而 shutdown
    // 是幂等的 —— 多这一下不会重复停，只会保证"进程走之前内核一定处理完"。
    kernel::shutdown();
    tray::shutdown();
    single::cleanup();
    eprintln!(
        "[exit] cosmic::app::run 返回 {:?} · 存活 {:.1}s",
        res.as_ref().map(|_| ()).map_err(|e| e.to_string()),
        t0.elapsed().as_secs_f64()
    );
    res
}
