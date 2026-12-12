<p align="center">
  <img src="docs/assets/logo.svg" width="120" alt="Wallpaper Hub logo">
</p>

# Wallpaper Hub

**[中文](README.md) | [English](README.en.md)**

**Linux 原生的 Wallpaper Engine「场景」壁纸引擎：在 Wayland 的 `wlr-layer-shell` 背景层上
渲染 `scene.pkg`，不用 Wine、Electron 或 WebView。**

- 自研 Rust 解析器 + GL/EGL 渲染器：scene / video / image 壁纸都能放。
- libcosmic 前端：本地库浏览、工坊搜索/筛选、属性编辑、逐壁纸帧率/音量。
- 可选工坊下载：Steam 手机 App 扫码，隔离区结构校验通过后才入库。

**版本：** 1.1.0 · [CHANGELOG](CHANGELOG.md) ·
[Releases](https://github.com/Sunrise-Valley/WallpaperEngines-linuxWayland/releases) ·
[架构](ARCHITECTURE.md) · [构建](docs/BUILDING.md)

## 桌面兼容性

| 桌面 / 合成器 | 支持 |
|---|---|
| KDE Plasma 6 / 5.27（Wayland） | ✅ 完整支持 |
| Sway / Hyprland / Wayfire / Niri 等 wlroots | ✅ 完整支持 |
| COSMIC | ✅ 完整支持（原生目标） |
| GNOME（Mutter） | ⚠️ 仅 hub 界面；不能挂动态壁纸 |
| X11 | ❌ 不支持 |

壁纸层依赖 `wlr-layer-shell`，GNOME 不实现该协议。托盘是 StatusNotifierItem（KDE 原生，
GNOME 需 AppIndicator 扩展）；迷你属性面板与窗口激活在非 COSMIC 桌面上能力有限。

## 安装

按发行版选择包（**不能互换**），从 [Releases](https://github.com/Sunrise-Valley/WallpaperEngines-linuxWayland/releases) 下载：

| 系统 | 包 | 依赖 |
|---|---|---|
| Debian 13 | `wallpaper-hub_1.1.0_amd64_debian13.deb` | `libav*61` / glibc ≥ 2.39 |
| Kubuntu 24.04 | `wallpaper-hub_1.1.0_amd64_kubuntu24.04.deb` | `libav*60` / glibc ≥ 2.39 |
| Debian forky/sid（COSMIC 测试环境） | `wallpaper-hub_1.1.0_amd64_forky-cosmic.deb` | `libav*63` / glibc ≥ 2.43 |

```sh
sudo apt install ./wallpaper-hub_1.1.0_amd64_debian13.deb
systemctl --user daemon-reload
systemctl --user enable --now wallpaper-hub.service
```

其它发行版或需要改代码：按 [docs/BUILDING.md](docs/BUILDING.md) 构建，或在本机运行
`packaging/build-deb.sh` 生成依赖匹配的包。

## 快速使用

- 壁纸库默认 `~/Templates`（每个子目录一条壁纸）；用 `WPHUB_LIBRARY_DIRS` 覆盖（冒号分隔）。
- 也可以用 `scripts/we-ctl apply-scene <id|路径>` 从命令行应用。
- 关闭主窗口后应用留在托盘；托盘「退出」才会停止内核。
- 工坊下载：详情面板 →「下载到壁纸库」→ 手机 Steam App 扫码；只接受 scene / video / image。

## 功能

- **场景渲染**：`scene.pkg`（PKGV / TEX / scene.json）、带渲染目标的 pass 管线、
  puppet 骨骼动画、特效链、遮罩与链接层、文本对象。
- **交互与属性**：鼠标驱动特效/视差/粒子；作者暴露的 text/color/bool/combo/slider 属性
  可实时编辑，脚本属性执行内嵌 JavaScript。
- **播放控制**：逐壁纸帧率（24–60）、时间倍率（0.25–3.0）、音量/静音；换壁纸不黑屏。
- **视频/图片**：ffmpeg 解码，可选进程内 VAAPI 零拷贝；图片保持宽高比。
- **音频响应**：PipeWire/PulseAudio 16 段频谱。
- **遮挡休眠**：全屏窗口/锁屏时停止渲染并暂停 ffmpeg，CPU 占用接近零。
- **离线渲染**：`we-scene-render` 单帧输出，便于对拍和回归测试。

## 与常见方案的区别

| | 常见 Linux WE 播放器 | Wallpaper Hub |
|---|---|---|
| 运行时 | Wine + D3D 转译，或 Electron/CEF | 原生 Rust、EGL/GLES，无内置浏览器 |
| 承载面 | 普通窗口 / X11 root | 每输出一个 `zwlr_layer_shell_v1` 背景层 |
| 格式 | 只重实现子集或依赖 Windows 运行时 | 自研 PKGV/TEX/scene.json/MDLV 解析器 |
| 验证 | 靠肉眼 | 确定性单帧离线渲染 |

## 从源码构建

```sh
cargo build --release --manifest-path crates/we-native/Cargo.toml
cargo build --release --manifest-path crates/wallpaper-hub/Cargo.toml
```

依赖、离线构建、ffmpeg 头文件与打包说明见 [docs/BUILDING.md](docs/BUILDING.md)；渲染器
内部见 [ARCHITECTURE.md](ARCHITECTURE.md)。

## 已知限制

- 测试样本有限，不保证所有工坊壁纸完全还原；有问题请带工坊 id 提 issue。
- 仅 Wayland；GNOME 只能使用 hub 界面，X11 不支持。
- `effects/shimmer` 仍会被跳过（shader 的 vec4/vec3 隐式截断）。
- 下载只做结构校验，不含杀毒引擎。

## 法律

本仓库不含 Steam/WE 资产、shader 或代码；Wallpaper Engine 是其所有者商标；壁纸由你自行
提供。场景格式知识来自数据文件与公开重实现。

## 参与贡献

Issue 请附工坊 id / 场景日志；构建与测试见 [docs/BUILDING.md](docs/BUILDING.md)。
