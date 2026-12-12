<p align="center">
  <img src="docs/assets/logo.svg" width="120" alt="Wallpaper Hub logo">
</p>

<h1 align="center">Wallpaper Hub</h1>

<p align="center"><strong><a href="README.md">中文</a> | <a href="README.en.md">English</a></strong></p>

<p align="center">
  <a href="https://sunrise-valley.github.io/wallpaper-hub/"><img alt="Official website" src="https://img.shields.io/badge/website-wallpaper--hub-0f766e"></a>
  <a href="https://github.com/Sunrise-Valley/wallpaper-hub/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/Sunrise-Valley/wallpaper-hub/actions/workflows/ci.yml/badge.svg?branch=main"></a>
  <a href="https://github.com/Sunrise-Valley/wallpaper-hub/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/Sunrise-Valley/wallpaper-hub"></a>
  <img alt="License: MIT" src="https://img.shields.io/github/license/Sunrise-Valley/wallpaper-hub">
  <img alt="Platform: Linux / Wayland" src="https://img.shields.io/badge/platform-Linux%20%2F%20Wayland-informational">
</p>

**Linux 原生的 Wallpaper Engine「场景」壁纸引擎：在 Wayland 的 `wlr-layer-shell`
背景层上渲染 `scene.pkg`，不用 Wine、Electron 或 WebView。**

- 自研 Rust 解析器 + GL/EGL 渲染器：scene / video / image 壁纸都能放。
- libcosmic 前端：本地库浏览、工坊搜索/筛选、属性编辑、逐壁纸帧率/音量。
- 下载页：最多 4 个并发任务、逐任务取消、完成/失败/取消历史。
- 可选工坊下载：Steam 手机 App 扫码，隔离区结构校验通过后才入库。

<p align="center">
  <img src="docs/assets/hub-ui.png" width="1200" alt="Wallpaper Hub 主界面：已安装壁纸、右侧详情与属性面板">
</p>

**版本：** 1.1.2 ·
[官网](https://sunrise-valley.github.io/wallpaper-hub/) ·
[Releases](https://github.com/Sunrise-Valley/wallpaper-hub/releases) ·
[CHANGELOG](CHANGELOG.md) ·
[文档](docs/README.md)

## 文档

| 文档 | 内容 |
|---|---|
| [官网](https://sunrise-valley.github.io/wallpaper-hub/) | 功能介绍、安装包、兼容性矩阵与常见问题 |
| [架构](docs/ARCHITECTURE.md) | 解析器、渲染器、内核、控制面和磁盘数据 |
| [构建](docs/BUILDING.md) | 依赖、逐 crate 构建、运行、测试 |
| [打包](docs/PACKAGING.md) | Debian/Kubuntu/forky 三个包、验证与发布流程 |
| [兼容性](docs/COMPATIBILITY.md) | 桌面/合成器支持、GNOME/Ubuntu 说明 |
| [安全](docs/SECURITY.md) | 威胁模型、输入限制、漏洞报告方式 |
| [第三方许可](THIRD_PARTY_NOTICES.md) | vendored 代码、Rust 依赖和 artwork 的许可证清单 |
| [参与贡献](CONTRIBUTING.md) | 规则、测试、代码约定 |

## 桌面兼容性

壁纸层依赖 `zwlr_layer_shell_v1`。Wayland 本身不够：合成器必须实现这个扩展协议。

| 桌面 / 合成器 | 壁纸层 | Hub 界面 |
|---|---|---|
| KDE Plasma 6 / 5.27（Wayland） | ✅ | ✅ |
| Sway / Hyprland / Wayfire / Niri 等 wlroots | ✅ | ✅ |
| COSMIC | ✅ | ✅（原生目标） |
| GNOME（Mutter），含 Ubuntu 24.04 / 26.04 | ❌ | ⚠️ 仅界面 |
| X11 | ❌ | ❌ |

GNOME 不实现 `wlr-layer-shell`；Ubuntu 26.04 还是 Wayland-only，已经没有 Xorg
会话可以回退。Ubuntu 用户请使用 Kubuntu / Plasma 会话，详见
[兼容性](docs/COMPATIBILITY.md)。

## 安装

按发行版选择包（**不能互换**），从
[Releases](https://github.com/Sunrise-Valley/wallpaper-hub/releases) 下载：

| 系统 | 包 | 依赖 |
|---|---|---|
| Debian 13 | `wallpaper-hub_1.1.2_amd64_debian13.deb` | `libav*61` / glibc ≥ 2.39 |
| Kubuntu 24.04 | `wallpaper-hub_1.1.2_amd64_kubuntu24.04.deb` | `libav*60` / glibc ≥ 2.39 |
| Debian forky/sid（COSMIC 测试环境） | `wallpaper-hub_1.1.2_amd64_forky-cosmic.deb` | `libav*63` / glibc ≥ 2.43 |

```sh
sudo apt install ./wallpaper-hub_1.1.2_amd64_debian13.deb
systemctl --user daemon-reload
systemctl --user enable --now wallpaper-hub.service
```

其它发行版或需要改代码：按 [构建](docs/BUILDING.md) 编译，或在本机运行
`packaging/build-deb.sh` 生成依赖匹配的包。

## 快速使用

- 壁纸库默认 `~/Templates`（每个子目录一条壁纸）；用 `WPHUB_LIBRARY_DIRS`
  覆盖（冒号分隔）。
- 界面：壁纸 / 创意工坊 / 下载 / 设置；工坊结果可直接下载到壁纸库。
- 命令行：`scripts/we-ctl apply-scene <id|路径>`、`pause`、`status`。
- 关闭主窗口后应用留在托盘；托盘「退出」才会停止内核。
- 下载只接受 scene / video / image；`application` / `web`、脚本、压缩包、符号链接
  和可执行文件会在导入前被拒绝。

## 功能

- **场景渲染**：`scene.pkg`（PKGV / TEX / scene.json）、带渲染目标的 pass 管线、
  puppet 骨骼动画、特效链、遮罩与链接层、文本对象。
- **交互与属性**：鼠标驱动特效/视差/粒子；作者的 text/color/bool/combo/slider
  属性可实时编辑，脚本属性执行内嵌 JavaScript（带资源上限）。
- **播放控制**：逐壁纸帧率（24–60）、时间倍率（0.25–3.0）、音量/静音；
  换壁纸不黑屏。
- **视频/图片**：ffmpeg 解码，可选进程内 VAAPI 零拷贝；图片保持宽高比。
- **音频响应**：PipeWire/PulseAudio 16 段频谱。
- **遮挡休眠**：全屏窗口/锁屏时停止渲染并暂停 ffmpeg，CPU 占用接近零。
- **下载**：Steam 原生协议扫码登录，内容先落隔离目录，通过结构校验才入库；
  最多 4 个并发任务，可逐任务取消。
- **离线渲染**：`we-scene-render` 单帧输出，便于对拍和回归测试。

## 与常见方案的区别

| | 常见 Linux WE 播放器 | Wallpaper Hub |
|---|---|---|
| 运行时 | Wine + D3D 转译，或 Electron/CEF | 原生 Rust、EGL/GLES，无内置浏览器 |
| 承载面 | 普通窗口 / X11 root | 每输出一个 `zwlr_layer_shell_v1` 背景层 |
| 格式 | 只重实现子集或依赖专有运行时 | 自研 PKGV/TEX/scene.json/MDLV 解析器 |
| 验证 | 靠肉眼 | 确定性单帧离线渲染 |

## 已知限制

- 测试样本有限，不保证所有工坊壁纸完全还原；有问题请带工坊 id 提 issue。
- 仅 Wayland；GNOME 只能使用 hub 界面，X11 不支持。
- 多显示器：图片壁纸会铺到所有输出；scene / video 目前只在第一个输出渲染，
  多输出同步、逐输出壁纸和逐输出遮挡休眠尚未实现。
- 部分场景会引用引擎内置 shader / model。项目不打包这些资产，也不会自动读取某个
  安装目录；需要时用 `WE_ASSETS_DIR` 指向你有权使用的目录。
- `effects/shimmer` 仍会被跳过（shader 的 vec4/vec3 隐式截断）。
- 下载只做结构校验，不含杀毒引擎；详细威胁模型见 [安全](docs/SECURITY.md)。

## 法律

本仓库不含 Steam/WE 的资产、shader 或代码；Wallpaper Engine 是其所有者商标，本项目与
Valve / Wallpaper Engine 无关联。壁纸由你自行提供，请只使用你有权使用的内容；场景格式
知识来自公开数据文件与独立验证。

可选的工坊下载使用你自己的 Steam 账号，需遵守 Valve 的 Steam 订阅协议和 Wallpaper
Engine 的条款；本项目不修改订阅/账号状态，也不提供绕过 Steam 认证或 DRM 的功能。

第三方组件与许可证清单见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。

## 参与贡献

Issue 请附工坊 id / 场景日志；构建、测试和代码约定见
[CONTRIBUTING.md](CONTRIBUTING.md) 与 [构建](docs/BUILDING.md)。
