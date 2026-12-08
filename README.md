<p align="center">
  <img src="docs/assets/logo.svg" width="120" alt="Wallpaper Hub logo">
</p>

# Wallpaper Hub

**[中文](README.md) | [English](README.en.md)**

**Linux 原生的 Wallpaper Engine「场景」壁纸引擎 —— 在 Wayland 上是真正的 layer-shell
壁纸层，不用 Wine、不用 Electron、不用 WebView。**

Wallpaper Hub 自己解析 Wallpaper Engine（下称 WE）随壁纸附带的 `scene.pkg`，用自研的
GL/EGL 渲染器把画面画到 `wlr-layer-shell` 背景层上，并提供一个轻量的 libcosmic 桌面应用
（KDE / wlroots / COSMIC 可用），用来浏览、应用和调整壁纸。

它不是套壳：没有 Proton 前缀，没有内置 Chromium，没有 CEF，运行时不调用 Valve 的任何
代码。场景格式由壁纸包自身的结构定义，并与公开的重实现交叉验证；渲染器是在 Rust 里
从零写的，底层是 `glow` + EGL/GLES。

**引擎不依赖 Steam 客户端。** 它不需要装 Steam；可选的工坊下载直接走 Steam 客户端
协议，用 Steam 手机 App 扫码登录（需要拥有 WE 的账号）。默认只读磁盘上普通目录里的
场景壁纸 —— 见[壁纸从哪来](#壁纸从哪来)。

**版本：** 1.0.0 · **Changelog：** [CHANGELOG.md](CHANGELOG.md) —— 改了什么，以及各发行版
包与兼容性说明。

壁纸层依赖合成器的 `wlr-layer-shell`：KDE Plasma、Sway/Hyprland 等 wlroots 合成器与
COSMIC 完整支持；GNOME 只能使用 hub 界面（详见[桌面兼容性](#桌面兼容性v10)）。

## v1.0 亮点

* **场景图统一到 OWE/Windows 原始约定** —— `world = 父世界 × 对象 TRS`，不再混用逐层
  y 镜像、父链折叠和半尺度锚点；人物场景的脸、头花、刘海、披肩发与 preview 对齐。
* **眼睛与静态脸** —— 眼睛三角形按贴图颜色分层（眼白 → 虹膜 → 睫毛），瞳孔不再被眼白
  盖住；静态脸模式冻结剩余时间特效，脸区时差 7.9 → 1.3。
* **创意工坊下载** —— Steam 手机 App 扫码登录，下载先进隔离区，通过结构校验才入库；
  只接受 `scene` / `video` / `image`。
* **官方包** —— Debian 13、Ubuntu 24.04、Debian forky/sid（COSMIC 测试环境）三套。

---

## 壁纸从哪来

一条场景壁纸就是一个目录：`project.json`（WE 工程文件）+ `scene.pkg`（打包后的场景）+
一张预览图。引擎扫描**本地壁纸库根目录**，把找到的目录列出来。

| 来源 | 默认值 | 说明 |
|---|---|---|
| **本地壁纸库根目录** | `~/Templates` | 主要来源；每个子目录就是一条壁纸 |
| Steam 创意工坊内容 | `~/.local/share/Steam/steamapps/workshop/content/431960` | **可选**；只在它存在时才扫 |

库根目录里的布局 —— 三种形态都支持：

```
~/Templates/
├── 3704273480/         # 目录名就是工坊 id（Steam 当初的命名）
│   ├── project.json
│   ├── scene.pkg
│   └── preview.gif
├── my-favourite-scene/ # 任意名字；显示名取自 project.json 里的 "title"
│   └── …
└── one-more/           # 根目录本身就是一个工程，也可以
    ├── project.json
    └── scene.pkg
```

配置根目录（优先级从高到低）：

1. 环境变量 `WPHUB_LIBRARY_DIRS` —— 冒号分隔，`~` 会被展开：
   `WPHUB_LIBRARY_DIRS=~/Templates:/mnt/walls`
2. 应用里的 `library_dirs` 列表（COSMIC 设置 → **壁纸库 / Library**）
3. `~/.local/share/wallpaper-hub/library_dirs`，一行一个路径 —— 界面写这个文件，常驻内核
   读它，所以改根目录不需要重启内核
4. 什么都没配 ⇒ `~/Templates`

内核的 `apply` 既接受绝对路径，也接受只给壁纸 id；给 id 时它会在同一批根目录里查找，
所以一条壁纸从 Steam 目录挪到 `~/Templates` 之后照样能用。

目录一律**只读**打开，不会往 Steam 库目录里写任何东西。本程序不读取或保存 Steam 密码、
Steam Guard 或 SteamID；可选的扫码登录只把 **refresh token** 存在本机
`~/.local/share/wallpaper-hub/steam_token.json`（权限 0600）。

### 从创意工坊下载（可选，手机 App 扫码）

内置的「下载到壁纸库」使用 Steam 客户端协议 + **Steam 手机 App 扫码登录**，不需要
输入密码，也不启动或绑定 Steam 客户端：

1. 准备一个**拥有 Wallpaper Engine** 的 Steam 账号，以及已登录该账号的 Steam 手机 App。
2. 在创意工坊详情面板点「下载到壁纸库」；应用内会显示二维码。用手机 Steam App →
   **Steam Guard → 扫描二维码**，确认登录。
3. 登录成功后只在本机保存 **refresh token**
   （`~/.local/share/wallpaper-hub/steam_token.json`，权限 0600）；密码和 Steam Guard
   从不经过本程序。
4. 下载先进入 `~/.cache/wallpaper-hub/steam` 隔离目录，结构校验通过后才移进
   `~/Templates/<id>/`（已有同 id 目录时绝不覆盖）。

导入闸门只接受 `scene` / `video` / `image`；`application` / `web` 类型、可执行文件、
脚本、压缩包和符号链接会被拒绝。

## 它能做什么

* **播放 `scene` 壁纸** —— 读 `scene.pkg`（PKGV 容器）、里面的 `.tex` 贴图容器和
  `scene.json`，然后渲染场景图。创意工坊下载来的和手工拷来的目录同等对待。
* **Wayland 上真正的壁纸层** —— 每个输出一个 `zwlr_layer_shell_v1` surface，放在
  *background* 层，按输出的物理像素定尺寸，所以窗口、面板和合成器自己的特效照常叠在它
  上面。
* **鼠标交互** —— 指针位置会喂给渲染器，所以 X-Ray 类特效、视差层和鼠标驱动的粒子发射器
  会跟着光标反应，即使指针正压在别的窗口上（合成器支持时走 `ext_image_copy_capture` 的
  cursor session，否则走 `wl_pointer`）。
* **用户属性** —— 作者在 WE 里暴露的逐壁纸属性（`text`、`color`、`bool`、`combo`、
  `slider`）可以在界面里编辑并实时生效：颜色走圆形色轮，文本属性用场景自带的布局框，
  脚本属性执行作者内嵌的 JavaScript。
* **逐壁纸帧率、时间倍率与音量** —— 帧率 15–60、默认 25，单一真源：只认控制面的
  `set fps=`（热改，不重建），每张壁纸可在自己目录的 `.wallpaper-hub.json` 里覆盖。
  播放速度是 0.25–3.0 的倍率，音频音量/静音也是逐壁纸的。
* **换壁纸不中断** —— 换源时给渲染器一套全新 `wl_surface`，旧画面留在合成器里，直到
  新壁纸首帧真的上屏才撤掉：连续切换不挂、不黑屏（实测 0 帧黑屏）。
* **感知遮挡的休眠** —— 全屏窗口盖住输出（或会话锁屏）时，内核停止渲染并对 ffmpeg
  子进程发 `SIGSTOP`；CPU 占用降到几乎为零，桌面重新可见后恢复。
* **音频响应场景** —— 从 PipeWire/PulseAudio 取 16 段频谱，来源可以是选定的 sink，也可
  以从控制面推入。
* **视频与图片壁纸也支持** —— `video` 壁纸经 ffmpeg 解码（可选进程内 VAAPI 零拷贝路径），
  图片按原样绘制并正确处理宽高比。
* **内置创意工坊浏览与下载** —— 工坊页可搜索、排序、按分辨率/类型筛选；详情面板支持
  Steam 手机 App 扫码登录，把工坊内容下载到隔离区，结构校验通过才入库（只接受
  `scene` / `video` / `image`）。

## 为什么不一样

| | 常见的 Linux WE 播放器 | Wallpaper Hub |
|---|---|---|
| 运行时 | Wine + D3D 转译，或 Electron/CEF 外壳 | 原生 Rust、EGL/GLES，没有要一起分发的运行时 |
| 承载面 | 一个藏在图标后面的普通窗口，或 X11 root pixmap | 每输出一个 `zwlr_layer_shell_v1` 背景层 |
| 场景支持 | 只重实现一个子集，或者依赖 Windows 运行时 | 自研的 `scene.pkg` / `scene.json` / `MDLV` / `TEX` 解析器 |
| 桌面支持 | 通常只在 wlroots/KDE 上可用，GNOME 需要额外扩展 | 同样走 layer-shell；KDE/wlroots/COSMIC 完整支持，GNOME 仅 hub 界面 |
| 可复现性 | 靠眼睛看 | 单帧离线渲染器（`we-scene-render`），构造上就是确定性的 |

具体到今天引擎实现了什么：

* **`scene.pkg` 解析** —— PKGV 容器（magic 前有 4 字节长度前缀，entry 偏移相对 header
  末尾）、TEX 贴图容器（TEXV/TEXI/TEXB、DXT/BC 与 raw 格式、repeat-wrap 标志），以及
  `scene.json` 对象图（camera、general、image/particle/text/puppet 对象、特效）。
* **带渲染目标的 pass 管线** —— 场景被编译成一串 draw pass，每个带目标（屏幕或离屏
  RT）、shader、uniform 和混合模式；RT 引用计数，生命周期不重叠的会做别名复用。
* **puppet / 骨骼动画** —— 解析 MDLV 网格，加上逐帧骨骼矩阵（MDLSv2），所以网格层是变形
  的，而不是当平面四边形画。
* **特效链** —— WE 的特效列表被组合成一串全屏 pass，包括 WE 自己也会合并的融合情形（同
  shader、不同 uniform），每个特效的 combo 从场景的 `combos` 表解析。
* **遮罩与链接层** —— 遮罩几何烘焙到帧空间的 mask buffer；「链接层」的 RT 用显式的依赖
  图解析，好让一层能采样另一层的输出。
* **文本对象** —— 作者文本按场景自带的布局框排版，用 `ab_glyph` 光栅化，再按特效链期望
  的方式上色。
* **帧率单一真源** —— 15–60、默认 25；只认控制面 `set fps`（越界夹取并回报原始请求），
  改帧率不重建渲染器。逐壁纸覆盖写在 `<壁纸目录>/.wallpaper-hub.json` 的 `fps`，
  没有文件就用全局默认，绝不偷偷写盘。

---

## 架构设计

三块，一个控制面，一个渲染器：

```
                       ┌──────────────────────────────────────────────┐
                       │  UI  —  crates/wallpaper-hub (libcosmic)     │
                       │  浏览 / 应用 / 属性 / 设置                    │
                       └───────────────┬──────────────────────────────┘
                                       │  $XDG_RUNTIME_DIR/we-native.sock
                                       │  一行一个 JSON，一行一个回复
                       ┌───────────────▼──────────────────────────────┐
                       │  内核  —  crates/we-native                   │
                       │  每输出一个 layer-shell surface              │
                       │  apply/pause/quit、属性、fps、鼠标、音频      │
                       │  watchdog + display/commit 守卫              │
                       └───────────────┬──────────────────────────────┘
                                       │  进程内调用 (SceneRenderer)
                       ┌───────────────▼──────────────────────────────┐
                       │  渲染器  —  crates/we-scene-render           │
                       │  scene.pkg → pass 列表 → GL/EGL → dmabuf     │
                       │  puppet、特效、遮罩、链接层、文本             │
                       └───────────────┬──────────────────────────────┘
                                       │
                       ┌───────────────▼──────────────────────────────┐
                       │  wl_surface（layer-shell 背景层）             │
                       │  → 合成器 → 显示器                            │
                       └──────────────────────────────────────────────┘
```

一条壁纸的数据流：

```
UI：用户点「应用」
  → {"cmd":"apply","kind":"scene","path":"<壁纸目录>"}            (unix socket)
内核：解析场景，先丢掉上一份渲染器状态
  → we_scene::pkg::open()        PKGV → entries
  → we_scene::scene::parse()     scene.json → objects/effects
  → SceneRenderer::open(dir)     上传贴图、编译 pass
  → 逐帧：更新 uniform → 画第 N 趟 pass → … → 屏幕
  → 状态回复：{"ok":true,"kind":"scene","playing":true,"fps":60,…}
UI：定时轮询状态，用户改属性也走同一条路推下去
```

### 仓库目录

| 路径 | 里面有什么 |
|---|---|
| `crates/we-scene/` | 格式解析：PKGV 容器、TEX 贴图、`scene.json` 模型、容错的 JSON 读取。不含 GL、不含 Wayland —— 可独立单元测试。 |
| `crates/we-scene-render/` | 渲染器：pass 编译、GL 上下文（`gl_ctx`）、shader 管线（`shader`、`fuse`）、粒子、puppet 网格（`mdl`）、文本（`text`）、属性脚本（`propscript`）、音频频谱、视差，以及一些小诊断程序和离线单帧 CLI（`we-scene-render`）。 |
| `crates/we-native/` | 内核：Wayland 连接、每输出一个 layer surface、控制面 socket、视频解码宿主、音频 sink、休眠/遮挡逻辑、watchdog、display 与 commit 守卫、应用状态恢复。 |
| `crates/wallpaper-hub/` | COSMIC 应用：库扫描、工坊元数据浏览、带用户属性的详情面板、设置、逐场景性能表。 |
| `scripts/` | 独立小工具：`we-ctl`（控制面客户端）、`raw2png.py`、`png_crop.py`、`img_region_diff.py`、`sharpness.py`、`checker_png.py`、`row_displacement.py`、`scene_health.py`、sysroot 辅助脚本。 |
| `packaging/` | systemd user unit 和 `build-deb.sh`（`.deb` 构建脚本）。 |
| `docs/` | `BUILDING.md`（怎么构建、怎么跑）。`ARCHITECTURE.md` 在仓库根。 |

`ARCHITECTURE.md` 详细讲了渲染器的 pass 模型、遮罩/RT 图、控制协议和故障处理守卫。

---

## 构建

```sh
# 每个 crate 都独立（各带 Cargo.lock）：从仓库根用 --manifest-path
cargo build --release --manifest-path crates/we-scene/Cargo.toml
cargo build --release --manifest-path crates/we-scene-render/Cargo.toml
cargo build --release --manifest-path crates/we-native/Cargo.toml

# COSMIC 应用从 git 拉 libcosmic，需要常规的 libcosmic 开发依赖
cargo build --release --manifest-path crates/wallpaper-hub/Cargo.toml
```

四个 crate 在依赖缓存热的情况下都能过 `cargo check --offline`。完整前置条件、EGL/驱动
说明、ffmpeg 头文件要求和离线构建配方都在 [`docs/BUILDING.md`](docs/BUILDING.md)。短版：
一套 Rust 工具链、EGL + GLES 3 驱动、`libwayland`，以及界面需要的 libcosmic 系统依赖。

运行：

```sh
# 内核的控制 socket 放在 $XDG_RUNTIME_DIR
crates/we-native/target/release/we-native --serve "$XDG_RUNTIME_DIR/we-native.sock" &
scripts/we-ctl status
scripts/we-ctl apply-scene ~/Templates/<id>       # 只给 id 也行

# 或者直接用 GUI，它说的是同一个 socket
crates/wallpaper-hub/target/release/wallpaper-hub
```

## 安装（Debian 13 / Ubuntu 24.04 / Debian forky/sid）

从 [Releases](https://github.com/Sunrise-Valley/WallpaperEngines-linuxWayland/releases)
下载与你系统匹配的包 —— 三个包**不能互换**：

| 系统 | 包 | 依赖 |
|---|---|---|
| Debian 13 (trixie) | `wallpaper-hub_1.0.0_amd64_debian13.deb` | `libav*61`（ffmpeg 7.1），glibc ≥ 2.39 |
| Ubuntu 24.04 (noble) | `wallpaper-hub_1.0.0_amd64_ubuntu24.04.deb` | `libav*60`（ffmpeg 6.1），glibc ≥ 2.39 |
| Debian forky/sid（COSMIC 测试环境） | `wallpaper-hub_1.0.0_amd64_forky-cosmic.deb` | `libav*63`（ffmpeg 9），glibc ≥ 2.43 |

```sh
# 例：Debian 13
sudo apt install ./wallpaper-hub_1.0.0_amd64_debian13.deb

# 给当前用户启动；unit 都是 user unit，不需要 root
systemctl --user daemon-reload
systemctl --user enable --now wallpaper-hub.service
```

用 `apt install ./file.deb`（而不是 `dpkg -i`）是有意的：apt 会解析由 `dpkg-shlibdeps`
从二进制算出来的 `Depends`，一步把 Wayland、EGL、ffmpeg 等依赖拉齐。

其它发行版（Arch、Fedora、openSUSE…）或需要修改代码时：按
[`docs/BUILDING.md`](docs/BUILDING.md) 从源码构建，或在本机运行
`packaging/build-deb.sh` 生成 `Depends` 匹配的包（glibc 基线由构建宿主决定）。

哪些东西装到哪：

| 路径 | 内容 |
|---|---|
| `/usr/bin/we-native` | layer-shell 内核 |
| `/usr/bin/wallpaper-hub` | COSMIC 前端 |
| `/usr/lib/systemd/user/wallpaper-native-kernel.service` | 内核 unit（`--serve %t/we-native.sock`） |
| `/usr/lib/systemd/user/wallpaper-hub.service` | 界面 unit，会拉起内核 unit |
| `/usr/share/applications/io.github.wallpaperhub.WallpaperHub.desktop` | 启动器条目 |
| `/usr/share/icons/hicolor/scalable/apps/io.github.wallpaperhub.WallpaperHub.svg` | 图标 |
| `/usr/share/doc/wallpaper-hub/` | `README.md`（中文）、`README.en.md`、`ARCHITECTURE.md`、`CHANGELOG.md`、`copyright` |

内核 unit **默认不随登录启动**：`wallpaper-hub` 启动时会检查 socket 与 `we-native`
进程（有就复用，绝不重复开），没有才 `systemctl --user start`；托盘「退出」或
SIGTERM 时会先发控制面 `quit`，再停内核 unit。这就是 Windows 版“关掉界面 = 关掉后台”的
行为。想要登录后直接出现界面，可以启用 UI unit：
`systemctl --user enable --now wallpaper-hub.service`（它会一并拉起内核）。
不要只启用内核 unit —— 那样内核会在没有 UI 的情况下常驻，和这套生命周期相悖。

重启策略是故意不同的。`wallpaper-hub.service` 是 `Restart=on-failure` 加
`SuccessExitStatus=0`，所以**正常退出（托盘「退出」/ SIGTERM）不会被重新拉起**；只有崩溃
（非零退出）才重启。注意**关窗口不是退出进程**：X 会真正关闭主窗口（从任务栏消失），
但程序留在托盘、内核继续跑，托盘「显示主窗口」会重建窗口（见下一节）。
`wallpaper-native-kernel.service` 同样是 `Restart=on-failure`，但内核
非零退出一定意味着真出事了 —— 渲染器 watchdog 卡死时就以非零退出 —— 所以崩掉的内核会被
拉回来。

## 窗口、托盘与单实例

**关窗口（X）= 真正关闭窗口，不是退出进程。** 窗口会从任务栏消失，前台不留任何
隐藏/保活窗口；进程、托盘、内核、壁纸都继续。托盘「显示主窗口」或再次启动程序会
重建主窗口。真正退出只有两条路：

* 托盘菜单「退出」；
* `systemctl --user stop wallpaper-hub`（等价于 `kill -TERM <pid>`）。

**再点一次任务栏/启动器图标 = 把原来那个窗口拿回来，不会开第二个进程。** 程序在
`$XDG_RUNTIME_DIR/wallpaper-hub-ui.sock`（没有 `XDG_RUNTIME_DIR` 时用
`~/.cache/wallpaper-hub/ui.sock`）上做单实例：

* 第二个实例 `connect` 成功 ⇒ 发一行 `show`，自己 **立刻 `exit(0)`**，不开窗口；
* 老实例收到 `show` ⇒ 走和托盘「显示主窗口」完全相同的路：窗口还在就
  `zcosmic_toplevel_manager_v1.activate` 还原并聚焦；窗口已被 X 关闭就重建一个；
* socket 是上次崩溃留下的死文件（连不上）⇒ 删掉、由新进程接管，不会卡住启动。

所以随便点多少次图标，`pgrep -x wallpaper-hub | wc -l` 始终是 1。

**托盘图标在哪：** COSMIC 面板**右侧的「通知托盘 / Notifications Tray」**小程序里
（StatusNotifierItem；通常和网络/音量/电池挤在一起，可能折叠在弹层里，要先点开那一块）。
点图标本身 = 显示主窗口，菜单里是「显示主窗口」「退出」。面板上没有这一块时，右键面板 →
「添加小程序」→「通知托盘 / Notifications Tray」。托盘不是必需的：再点一次启动器图标同样
能把窗口叫回来，退出也可以用 `systemctl --user stop wallpaper-hub`。

从源码重建包（不用 sudo、不用 `/tmp`，产物在 `dist/`）。用它来处理上一个 release 留下的
旧 `.deb`，或者任何 `libc6`/Wayland/ffmpeg soname 与构建宿主不同的发行版：脚本会重编两个
二进制并在你运行它的机器上重算 `Depends`，结果就匹配你的系统。

```sh
./packaging/build-deb.sh             # 构建两个二进制，然后 dpkg-deb
./packaging/build-deb.sh --no-build  # 复用 crates/*/target/release
```

卸载：

```sh
systemctl --user disable --now wallpaper-hub.service
sudo apt remove wallpaper-hub
```

## 桌面兼容性（v1.0）

本项目用 `wlr-layer-shell` 把渲染画面放到壁纸层，支持程度取决于合成器是否实现该协议：

| 桌面 / 合成器 | 支持程度 | 说明 |
| --- | --- | --- |
| KDE Plasma 6 / 5.27（Wayland） | ✅ 完整支持 | 推荐的非 COSMIC 桌面；KWin 支持 layer-shell |
| Sway / Hyprland / Wayfire / Niri 等 wlroots 合成器 | ✅ 完整支持 | |
| COSMIC | ✅ 完整支持 | 原生目标平台（托盘、迷你面板、窗口激活集成最完整） |
| GNOME（Mutter） | ⚠️ 仅 hub 界面 | GNOME 不实现 `wlr-layer-shell`，动态壁纸无法上屏；hub 能打开但不能应用壁纸 |
| X11 会话 | ❌ 不支持 | 本项目仅支持 Wayland |

- 托盘是 StatusNotifierItem：KDE 原生支持；GNOME 需要 AppIndicator 扩展。
- 迷你属性面板、托盘“显示主窗口”的窗口激活依赖 layer-shell / COSMIC 协议，在非 COSMIC 桌面上能力有限。
- 预编译包按发行版区分：Debian 13（ffmpeg 7.1 / `libav*61`）和 Ubuntu 24.04（ffmpeg 6.1 / `libav*60`）要求 glibc ≥ 2.39；Debian forky/sid（COSMIC 测试环境）使用 `libav*63` 且要求 glibc ≥ 2.43；其它发行版请从源码构建。

## 状态与已知限制

* **测试样本有限。** 渲染器没有在整个创意工坊上验证过，**无法保证所有壁纸都能完全还原**。
  哪条场景看起来不对，欢迎带工坊 id 提 issue。
* **渲染开销随场景增长。** 满屏、特效趟数多的场景很吃 GPU；自适应帧率逻辑就是为此存在
  的。
* **仅 Wayland**；KDE Plasma / wlroots / COSMIC 完整支持，GNOME 仅 hub 界面，X11 没有实现
  （详见[桌面兼容性](#桌面兼容性v10)）。
* **不依赖 Steam 客户端。** 界面扫描本地壁纸库目录（默认 `~/Templates`），以及
  Steam 创意工坊内容目录 —— 仅当它恰好存在。可选下载直接使用 Steam 客户端协议 +
  手机 App 扫码，不启动也不绑定 Steam 客户端；不下载时，没有 Steam 的机器是完全受支持
  的用法。下载只做结构校验（类型/可执行文件/脚本/符号链接）；查毒引擎集成仍在计划中。

## 环境变量

这些是功能，不是调试残留 —— 按改变什么分组。

**性能 / 画质**

| 变量 | 作用 |
|---|---|
| `WE_FPS` / `WE_SCENE_FPS` | **已忽略**：帧率只认控制面 `set`（15–60，默认 25） |
| `WE_RENDER_SCALE` | `physical`（清晰）或 `logical`（更省）的渲染尺寸 |
| `WE_EFFECTS` | 开/关特效链 |
| `WE_SLEEP_MODE` | `never` / `fullscreen` / `maximized` 休眠策略 |
| `WE_SCENE_ZEROCOPY`、`WE_VIDEO_ZEROCOPY` | dmabuf 零拷贝路径 |
| `WE_PROFILE_PASSES`、`WE_PERF_SCISSOR`、`WE_PERF_RES_SCALE` | 渲染器剖析与带宽节省 |
| `WE_SETPROP_FAST`、`WE_SETPROP_RECT` | 只改属性时做局部刷新 |

**行为 / 集成**

| 变量 | 作用 |
|---|---|
| `WE_FFMPEG`、`WE_FFPROBE`、`WE_FFMPEG_LIB`、`WE_VAAPI_DEVICE` | ffmpeg 在哪、用哪个 VAAPI 节点 |
| `WE_AUDIO_SOURCE`、`WE_AUDIO_DEVICE`、`WE_AUDIO_SPECTRUM` | 音频频谱输入 |
| `WE_PROP_<NAME>=<value>` | 预置一个用户属性 |
| `WE_POINTER`、`WE_POINTER_GLOBAL`、`WE_MOUSE_OVERRIDE_MS` | 指针输入来源 |
| `WE_RESTORE_APP_STATE` | 内核重启后恢复逐场景的属性/fps |
| `WPHUB_LIBRARY_DIRS` | 冒号分隔的本地壁纸根目录（默认 `~/Templates`）；覆盖配置列表和状态文件 |
| `WPHUB_NO_AUTO_APPLY` | 内核空闲时不要重新应用上一条壁纸 |
| `WE_WATCHDOG*`、`WE_FADE*` | stall watchdog 与淡入淡出行为 |

**诊断（默认关闭，热路径上零开销）** —— `WE_MOUSE_DEBUG`、`WE_LOOP_SLOW_MS`、
`WE_WATCHDOG_DUMP`、`WE_COMMIT_DEADLINE_MS`、`docs/BUILDING.md` 里的 `--debug-*` 故障
注入开关，以及特效链回归测试用的 `WE_FUSE_DUMP_DIR`。可以让内核假装主循环卡住或合成器
死掉，这样不用搞崩真实会话也能测恢复路径；这些开关只在显式传入时才生效。

## 法律

* **本仓库不含任何 Steam 内容，也不含任何壁纸资源。** 没有 `scene.pkg`、没有 `.tex`、
  没有扒出来的 shader、没有工坊文件、没有别人壁纸的截图。
* **壁纸是你自己带来的。** 引擎只播放你磁盘上已经存在的场景目录，默认不联网获取壁纸。
  可选下载由你主动触发，只获取你的 Steam 账号**有权访问**的工坊内容；本仓库不打包、
  不分发这些内容。具体用哪些目录由你决定（见[壁纸从哪来](#壁纸从哪来)）；
  Steam 只是可选来源之一，不是必需的。
* **没有使用也没有包含 Wallpaper Engine 的代码。** 这里的格式知识来自数据文件和公开的
  重实现项目；没有分发 Valve 或 Wallpaper Engine 的任何二进制、shader 或源码。
  Wallpaper Engine 是其各自所有者的商标；本项目与 Valve 或 Wallpaper Engine 作者无关，
  也未获其背书。
* 内置的 `proto/control.proto` 数据模式来自 MIT 许可的 `waywallen` 项目（见
  `crates/wallpaper-hub/proto/NOTICE`）；它只描述数据模型。
* 项目代码为 MIT（见 `LICENSE`）。依赖各自保留自己的许可（`libcosmic` 是 MPL-2.0，
  `glow`/`khronos-egl`/`smithay-client-toolkit` 是 MIT/Apache-2.0）。

## 参与贡献

带场景 id 和「哪里看起来不对」描述的 bug 报告是最有用的东西。开 PR 之前请先读
[`CONTRIBUTING.md`](CONTRIBUTING.md) —— 尤其是那条不要附带受版权保护的壁纸资源的规则。

---

英文版：[**README.en.md（English）**](README.en.md) · 版本 1.0.0 · [CHANGELOG.md](CHANGELOG.md)
