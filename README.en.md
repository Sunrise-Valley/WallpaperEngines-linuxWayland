<p align="center">
  <img src="docs/assets/logo.svg" width="120" alt="Wallpaper Hub logo">
</p>

# Wallpaper Hub

[中文](README.md) | **English**

**A native Linux engine for Wallpaper Engine *scene* wallpapers — real layer-shell
wallpaper on Wayland, no Wine, no Electron, no WebView.**

Wallpaper Hub parses the `scene.pkg` files that Wallpaper Engine (WE) ships, plays them
back with its own GL/EGL renderer on a `wlr-layer-shell` background surface, and exposes
a small libcosmic desktop app (usable on KDE, wlroots and COSMIC) for browsing, applying
and tuning them.

It is not a wrapper. There is no Proton prefix, no bundled Chromium, no CEF, and no
call into Valve's code at runtime. The scene format is defined by the wallpaper packages
themselves and cross-checked against public reimplementations; the renderer is written
from scratch in Rust on top of `glow` + EGL/GLES.

**The engine does not depend on the Steam client.** Steam does not need to be installed;
optional workshop downloads speak the Steam client protocol directly and sign in with a
Steam Mobile App QR code (an account that owns WE is required). By default it reads scene
wallpapers from plain directories on your disk — see
[Where wallpapers come from](#where-wallpapers-come-from).

**Version:** 1.0.0 · **Changelog:** [CHANGELOG.md](CHANGELOG.md) — what changed, plus the
per-distribution packages and compatibility notes.

The wallpaper layer needs the compositor to implement `wlr-layer-shell`: KDE Plasma,
Sway/Hyprland and other wlroots compositors, and COSMIC are fully supported; GNOME gets
the hub UI only (see [Desktop compatibility](#desktop-compatibility-v10)).

## What's new in v1.0

* **Scene graph on the OWE/Windows raw convention** — `world = parent × object TRS`, with
  no mixed per-layer y mirrors, parent folding or half-scale anchors; the face, head
  flower, bangs and shawl hair line up with the preview.
* **Eyes and static face** — eye triangles are layered by texture colour (sclera → iris →
  lashes), so the pupil is no longer covered by the sclera; static-face mode freezes the
  remaining time effects (face-region delta 7.9 → 1.3).
* **Workshop downloads** — Steam Mobile App QR login, quarantine first, structural import
  gate (scene / video / image only).
* **Official packages** — Debian 13, Ubuntu 24.04 and Debian forky/sid (COSMIC test
  environment).

---

## Where wallpapers come from

A scene wallpaper is just a directory: `project.json` (the WE project file) plus
`scene.pkg` (the packed scene) and a preview image. The engine scans **local library
directories** for those directories and lists whatever it finds.

| Source | Default | Notes |
|---|---|---|
| **Local library roots** | `~/Templates` | the primary source; each subdirectory is one wallpaper |
| Steam workshop content | `~/.local/share/Steam/steamapps/workshop/content/431960` | **optional**; scanned only if it exists |

Layout inside a library root — all three shapes work:

```
~/Templates/
├── 3704273480/         # workshop id as the directory name (what Steam used)
│   ├── project.json
│   ├── scene.pkg
│   └── preview.gif
├── my-favourite-scene/ # any name; the display name comes from project.json "title"
│   └── …
└── one-more/           # a root that IS a single project also works
    ├── project.json
    └── scene.pkg
```

Configure the roots (highest precedence first):

1. environment variable `WPHUB_LIBRARY_DIRS` — colon-separated, `~` is expanded:
   `WPHUB_LIBRARY_DIRS=~/Templates:/mnt/walls`
2. the app's `library_dirs` list (COSMIC settings → **壁纸库 / Library**)
3. `~/.local/share/wallpaper-hub/library_dirs`, one path per line — the UI writes this
   file, the resident kernel reads it, so changing the roots does not require a kernel
   restart
4. nothing configured ⇒ `~/Templates`

The kernel accepts either an absolute path in `apply` or just a wallpaper id; for an id
it looks through the same roots, so a wallpaper that moved from the Steam directory to
`~/Templates` keeps working.

Directories are opened **read-only**. Nothing is written into a Steam library. The app
never reads or stores a Steam password, Steam Guard code or SteamID; optional QR login
stores only a **refresh token** in
`~/.local/share/wallpaper-hub/steam_token.json` (mode 0600).

### Workshop downloads (optional, QR login)

The built-in *Download to library* button uses the Steam client protocol with a
**Steam Mobile App QR login**. It does not ask for a password and does not install or
bind a Steam client:

1. Use a Steam account that **owns Wallpaper Engine**, with the Steam Mobile App signed
   in to it.
2. In a workshop item's detail panel, click *Download to library*. A QR code appears in
   the app; scan it with Steam Mobile → **Steam Guard → Scan QR Code** and approve.
3. Only a **refresh token** is stored locally
   (`~/.local/share/wallpaper-hub/steam_token.json`, mode 0600). Passwords and Steam
   Guard codes never reach this app.
4. Content lands in the `~/.cache/wallpaper-hub/steam` quarantine first and is moved
   into `~/Templates/<id>/` only after structural validation (an existing id is never
   overwritten).

The import gate accepts only `scene` / `video` / `image`. `application` / `web`
wallpapers, executables, scripts, archives and symlinks are rejected.


## What it does

* **Plays `scene` wallpapers** — reads `scene.pkg` (PKGV container), the `.tex` texture
  containers inside it, and `scene.json`, then renders the scene graph. Workshop
  downloads and hand-copied directories are treated identically.
* **Real wallpaper layer on Wayland** — one `zwlr_layer_shell_v1` surface per output on
  the *background* layer, sized to the output's physical pixels, so windows, panels and
  the compositor's own effects composite on top of it as usual.
* **Mouse interaction** — pointer position is fed into the renderer, so X-ray style
  effects, parallax layers and mouse-driven particle emitters react to the cursor even
  while the pointer is over other windows (via `ext_image_copy_capture`'s cursor session
  where the compositor supports it, `wl_pointer` otherwise).
* **User properties** — the per-wallpaper properties the author exposed in WE
  (`text`, `color`, `bool`, `combo`, `slider`) are editable in the UI and applied live:
  colours go through a circular colour wheel, text properties use the scene's own
  layout boxes, and scripted properties run the author's embedded JavaScript.
* **Per-wallpaper FPS, time scale and volume** — frame rate is 15–60, default 25, with a
  single source of truth: only the control plane's `set fps=` changes it (hot, no renderer
  rebuild), and each wallpaper can override it in `.wallpaper-hub.json` in its own
  directory. Playback speed is a 0.25–3.0 multiplier, and audio volume/mute is per
  wallpaper.
* **Switching wallpapers without a gap** — every source change hands the renderer a fresh
  `wl_surface`, while the old picture stays in the compositor until the first frame of the
  new wallpaper is actually presented: repeated switches neither hang nor flash black
  (measured zero black frames).
* **Occlusion-aware sleeping** — when a fullscreen window covers the output (or the
  session locks), the kernel stops rendering and `SIGSTOP`s the ffmpeg child; CPU use
  drops to roughly nothing until the desktop is visible again.
* **Audio-reactive scenes** — 16-band spectrum from PipeWire/PulseAudio, either from a
  chosen sink or pushed in over the control plane.
* **Video and image wallpapers too** — `video` wallpapers decode through ffmpeg (with an
  optional in-process VAAPI zero-copy path), images are drawn as-is with correct
  aspect handling.
* **Built-in workshop browsing and downloads** — search, sort and filter by resolution or
  type; the detail panel signs in with a Steam Mobile App QR code, downloads into a
  quarantine directory and only imports after structural validation (scene / video /
  image only).

## Why it is different

| | Typical Linux WE players | Wallpaper Hub |
|---|---|---|
| Runtime | Wine + D3D translation, or an Electron/CEF shell | native Rust, EGL/GLES, no runtime to ship |
| Surface | a normal window parked behind icons, or an X11 root pixmap | `zwlr_layer_shell_v1` background layer per output |
| Scene support | re-implements a subset, or relies on the Windows runtime | own `scene.pkg` / `scene.json` / `MDLV` / `TEX` parsers |
| Desktop support | usually wlroots/KDE only; GNOME needs a third-party extension | same layer-shell approach; full support on KDE/wlroots/COSMIC, hub UI only on GNOME |
| Reproducibility | eyeball it | a single-frame offline renderer (`we-scene-render`) that is deterministic by construction |

Concretely, what the engine implements today:

* **`scene.pkg` parsing** — PKGV container (with its 4-byte length prefix before the
  magic and entry offsets relative to the end of the header), TEX texture containers
  (TEXV/TEXI/TEXB, DXT/BC and raw formats, repeat-wrap flags), and the `scene.json`
  object graph (camera, general, image/particle/text/puppet objects, effects).
* **Pass pipeline with render targets** — the scene is compiled into a list of draw
  passes, each with a target (screen or an off-screen RT), a shader, uniforms, and a
  blend mode; RTs are reference-counted and aliased where lifetimes do not overlap.
* **Puppet / skeletal animation** — MDLV mesh parsing plus per-frame bone matrices
  (MDLSv2) so mesh layers deform instead of being drawn as flat quads.
* **Effect chains** — WE's effect list is composed into a chain of full-screen passes,
  including the fused cases that WE itself merges (same shader, different uniforms),
  with per-effect combos resolved from the scene's `combos` map.
* **Masks and linked layers** — mask geometry is baked into a mask buffer in frame
  space, and "linked layer" RTs are resolved with an explicit dependency graph so a
  layer can sample another layer's output.
* **Text objects** — author text is laid out using the scene's own layout box, rasterised
  with `ab_glyph`, and tinted the way the effect chain expects.
* **One source of truth for frame rate** — 15–60, default 25; only the control plane's
  `set fps` changes it (out-of-range values are clamped and the original request is
  reported), with no renderer rebuild. Per-wallpaper overrides live in
  `<wallpaper dir>/.wallpaper-hub.json` under `fps`; without that file the global default
  applies and nothing is ever written implicitly.

---

## Architecture

Three blocks, one control plane, one renderer:

```
                       ┌──────────────────────────────────────────────┐
                       │  UI  —  crates/wallpaper-hub (libcosmic)     │
                       │  browse / apply / properties / settings      │
                       └───────────────┬──────────────────────────────┘
                                       │  $XDG_RUNTIME_DIR/we-native.sock
                                       │  one JSON object per line, one reply per line
                       ┌───────────────▼──────────────────────────────┐
                       │  KERNEL  —  crates/we-native                 │
                       │  layer-shell surfaces per output             │
                       │  apply/pause/quit, props, fps, mouse, audio  │
                       │  watchdog + display/commit guards            │
                       └───────────────┬──────────────────────────────┘
                                       │  in-process calls (SceneRenderer)
                       ┌───────────────▼──────────────────────────────┐
                       │  RENDERER  —  crates/we-scene-render         │
                       │  scene.pkg → pass list → GL/EGL → dmabuf     │
                       │  puppet, effects, masks, linked layers, text │
                       └───────────────┬──────────────────────────────┘
                                       │
                       ┌───────────────▼──────────────────────────────┐
                       │  wl_surface (layer-shell background)         │
                       │  → compositor → display                      │
                       └──────────────────────────────────────────────┘
```

Data flow for one wallpaper:

```
UI: user clicks "apply"
  → {"cmd":"apply","kind":"scene","path":"<library dir>"}       (unix socket)
KERNEL: resolves the scene, drops any previous renderer state
  → we_scene::pkg::open()        PKGV → entries
  → we_scene::scene::parse()     scene.json → objects/effects
  → SceneRenderer::open(dir)     textures uploaded, passes compiled
  → per frame: uniform update → draw pass N → … → screen
  → status reply: {"ok":true,"kind":"scene","playing":true,"fps":60,…}
UI: polls status on a timer, pushes user property edits the same way
```

### Repository layout

| Path | What lives there |
|---|---|
| `crates/we-scene/` | Format parsing: PKGV container, TEX textures, `scene.json` model, tolerant JSON reader. No GL, no Wayland — unit-testable on its own. |
| `crates/we-scene-render/` | The renderer: pass compilation, GL context (`gl_ctx`), shader plumbing (`shader`, `fuse`), particles, puppet meshes (`mdl`), text (`text`), property scripts (`propscript`), audio spectrum, parallax, plus small diagnostic binaries and the offline single-frame CLI (`we-scene-render`). |
| `crates/we-native/` | The kernel: Wayland connection, one layer surface per output, control-plane socket, video decode host, audio sinks, sleep/occlusion logic, watchdog, display and commit guards, app-state restore. |
| `crates/wallpaper-hub/` | The COSMIC app: library scanning, workshop metadata browser, detail panel with user properties, settings, per-scene performance table. |
| `scripts/` | Standalone tools: `we-ctl` (control-plane client), `raw2png.py`, `png_crop.py`, `img_region_diff.py`, `sharpness.py`, `checker_png.py`, `row_displacement.py`, `scene_health.py`, sysroot helpers. |
| `packaging/` | systemd user units and `build-deb.sh` (the `.deb` builder). |
| `docs/` | `BUILDING.md` (how to build and run). `ARCHITECTURE.md` lives at the repo root. |

`ARCHITECTURE.md` goes into the renderer's pass model, the mask/RT graph, the control
protocol and the failure-handling guards in detail.

---

## Building

```sh
# each crate is standalone (own Cargo.lock): use --manifest-path from the repo root
cargo build --release --manifest-path crates/we-scene/Cargo.toml
cargo build --release --manifest-path crates/we-scene-render/Cargo.toml
cargo build --release --manifest-path crates/we-native/Cargo.toml

# the COSMIC app pulls libcosmic from git and needs the usual libcosmic dev deps
cargo build --release --manifest-path crates/wallpaper-hub/Cargo.toml
```

All four crates pass `cargo check --offline` with a warm dependency cache. Full
prerequisites, EGL/driver notes, the ffmpeg header requirement and the offline-build recipe
are in [`docs/BUILDING.md`](docs/BUILDING.md). Short version: a Rust toolchain, EGL + GLES 3
drivers, `libwayland`, and — for the UI — the libcosmic system dependencies.

Run it:

```sh
# the kernel's control socket lives in $XDG_RUNTIME_DIR
crates/we-native/target/release/we-native --serve "$XDG_RUNTIME_DIR/we-native.sock" &
scripts/we-ctl status
scripts/we-ctl apply-scene ~/Templates/<id>       # or just the id: plain <id> works too

# or use the GUI, which speaks the same socket
crates/wallpaper-hub/target/release/wallpaper-hub
```

## Install (Debian 13 / Ubuntu 24.04 / Debian forky/sid)

Download the package that matches your system from
[Releases](https://github.com/Sunrise-Valley/WallpaperEngines-linuxWayland/releases) —
the three packages are **not interchangeable**:

| System | Package | Dependencies |
|---|---|---|
| Debian 13 (trixie) | `wallpaper-hub_1.0.0_amd64_debian13.deb` | `libav*61` (ffmpeg 7.1), glibc ≥ 2.39 |
| Ubuntu 24.04 (noble) | `wallpaper-hub_1.0.0_amd64_ubuntu24.04.deb` | `libav*60` (ffmpeg 6.1), glibc ≥ 2.39 |
| Debian forky/sid (COSMIC test environment) | `wallpaper-hub_1.0.0_amd64_forky-cosmic.deb` | `libav*63` (ffmpeg 9), glibc ≥ 2.43 |

```sh
# example: Debian 13
sudo apt install ./wallpaper-hub_1.0.0_amd64_debian13.deb

# start it for the current user; the units are user units, no root involved
systemctl --user daemon-reload
systemctl --user enable --now wallpaper-hub.service
```

`apt install ./file.deb` (rather than `dpkg -i`) is deliberate: apt resolves the
`Depends` computed from the binaries with `dpkg-shlibdeps` and pulls Wayland, EGL, ffmpeg
and the rest in one step.

For other distributions (Arch, Fedora, openSUSE, …) or when changing the code, build from
source as described in [`docs/BUILDING.md`](docs/BUILDING.md), or run
`packaging/build-deb.sh` locally to get a package whose `Depends` matches your system
(the glibc baseline comes from the build host).

What lands where:

| Path | Contents |
|---|---|
| `/usr/bin/we-native` | the layer-shell kernel |
| `/usr/bin/wallpaper-hub` | the COSMIC front-end |
| `/usr/lib/systemd/user/wallpaper-native-kernel.service` | kernel unit (`--serve %t/we-native.sock`) |
| `/usr/lib/systemd/user/wallpaper-hub.service` | UI unit, pulls in the kernel unit |
| `/usr/share/applications/io.github.wallpaperhub.WallpaperHub.desktop` | launcher entry |
| `/usr/share/icons/hicolor/scalable/apps/io.github.wallpaperhub.WallpaperHub.svg` | icon |
| `/usr/share/doc/wallpaper-hub/` | `README.md` (Chinese), `README.en.md`, `ARCHITECTURE.md`, `CHANGELOG.md`, `copyright` |

The kernel unit is **not enabled at login by default**: `wallpaper-hub` checks the
socket and any running `we-native` process on launch (reusing an existing one instead of
starting a duplicate), and starts the unit only when neither exists. Exiting the UI
(tray → Quit, or SIGTERM) sends the control-plane `quit` and then stops the kernel
unit — Windows-style "closing the app closes the background renderer". To get the UI
automatically at login, enable the UI unit:
`systemctl --user enable --now wallpaper-hub.service` (it pulls in the kernel).
Do not enable the kernel unit alone: it would keep running without a UI, which defeats
this lifecycle.

Restart policy differs on purpose. `wallpaper-hub.service` is `Restart=on-failure` with
`SuccessExitStatus=0`, so **a clean exit (tray → Quit, or SIGTERM) is not respawned**;
only a crash (non-zero exit) is restarted. Note that **closing the window is not an exit**:
the X button really closes the main window (it leaves the taskbar), but the process stays
in the tray and the kernel keeps running; *Show window* rebuilds it (next section). `wallpaper-native-kernel.service` is also `Restart=on-failure`, but there a
non-zero exit is always real trouble — the renderer watchdog exits non-zero when it
wedges — so a crashed kernel is pulled back up.

## Window, tray and single instance

**Closing the window (X) really closes it; it does not quit the process.** The window
leaves the taskbar and no hidden/keep-alive window is left behind; the process, tray,
kernel and wallpaper keep running. The tray's *Show window* item (or launching the app
again) rebuilds it. There are only two ways to really quit:

* the tray menu's **Quit** item;
* `systemctl --user stop wallpaper-hub` (same as `kill -TERM <pid>`).

**Clicking the launcher/dock icon again brings the *existing* window back — it does not
start a second process.** Single-instance is a unix socket at
`$XDG_RUNTIME_DIR/wallpaper-hub-ui.sock` (fallback `~/.cache/wallpaper-hub/ui.sock`):

* a second instance that can `connect` sends one `show` line and **exits 0 immediately**
  without creating a window;
* the running instance answers by taking the same path as the tray's *Show window* item:
  if the window still exists it is restored and focused via
  `zcosmic_toplevel_manager_v1.activate`; if it was closed with X it is rebuilt;
* a stale socket left by a crash (connect refused) is unlinked and taken over, so startup
  never hangs on it.

So no matter how often you click the icon, `pgrep -x wallpaper-hub | wc -l` stays 1.

**Where is the tray icon?** Inside COSMIC's **"Notifications Tray"** applet on the right
side of the panel (a StatusNotifierItem; it usually sits with network/volume/battery and may
be collapsed into a popup you have to open first). Clicking the icon itself shows the main
window; its menu has *Show window* and *Quit*. If the panel has no such area, right-click
the panel → *Add applet* → *Notifications Tray*. The tray is not required: clicking the
launcher icon again also restores the window, and `systemctl --user stop wallpaper-hub`
quits.

Rebuild the package from source (no sudo, no `/tmp`, output in `dist/`). Use this for an
older `.deb` from a previous release, or on any distribution whose `libc6`/Wayland/ffmpeg
sonames differ from the build host's: the script recompiles both binaries and recomputes
`Depends` on the machine you run it on, so the result matches your system.

```sh
./packaging/build-deb.sh             # build both binaries, then dpkg-deb
./packaging/build-deb.sh --no-build  # reuse crates/*/target/release
```

Uninstall:

```sh
systemctl --user disable --now wallpaper-hub.service
sudo apt remove wallpaper-hub
```

## Desktop compatibility (v1.0)

The wallpaper is drawn on the background layer with `wlr-layer-shell`, so support depends
on whether the compositor implements that protocol:

| Desktop / compositor | Support | Notes |
| --- | --- | --- |
| KDE Plasma 6 / 5.27 (Wayland) | ✅ Full | Recommended non-COSMIC desktop; KWin supports layer-shell |
| Sway / Hyprland / Wayfire / Niri and other wlroots compositors | ✅ Full | |
| COSMIC | ✅ Full | Native target (tray, mini panel and window activation are most complete here) |
| GNOME (Mutter) | ⚠️ Hub UI only | GNOME does not implement `wlr-layer-shell`, so the animated wallpaper cannot be shown; the hub opens but cannot apply a wallpaper |
| X11 session | ❌ Unsupported | Wayland only |

- The tray is StatusNotifierItem: native on KDE; GNOME needs the AppIndicator extension.
- The mini properties panel and the tray "Show window" activation rely on layer-shell /
  COSMIC protocols, so they are limited on non-COSMIC desktops.
- Prebuilt packages are per distribution: Debian 13 (ffmpeg 7.1 / `libav*61`) and
  Ubuntu 24.04 (ffmpeg 6.1 / `libav*60`) require glibc ≥ 2.39; Debian forky/sid (COSMIC
  test environment) uses `libav*63` and requires glibc ≥ 2.43. Other distributions should
  build from source.

## Status and limitations

* **Tested on a limited sample of scenes.** The renderer has not been validated against
  the whole workshop, so we cannot guarantee that every wallpaper reproduces exactly.
  If a scene looks wrong, please open an issue with the workshop ID.
* **Rendering cost grows with the scene.** A full-screen scene with many effect passes is
  GPU-heavy; the adaptive frame-rate logic exists for that reason.
* **Wayland only**; KDE Plasma / wlroots / COSMIC are fully supported, GNOME gets the hub
  UI only, and X11 is not implemented (see
  [Desktop compatibility](#desktop-compatibility-v10)).
* **No Steam client dependency.** The UI scans local library directories
  (`~/Templates` by default) and, if it happens to exist, the Steam workshop content
  directory. Optional workshop downloads use the Steam client protocol with a Mobile App
  QR login (an account that owns WE), never the Steam client; a machine without Steam
  remains fully supported when you do not download. Downloads get structural validation
  (type, executables, scripts, symlinks); antivirus-engine integration is still planned.

## Environment variables

These are features, not debug leftovers — grouped by what they change.

**Performance / quality**

| Variable | Effect |
|---|---|
| `WE_FPS` / `WE_SCENE_FPS` | **ignored**: frame rate comes only from the control plane's `set` (15–60, default 25) |
| `WE_RENDER_SCALE` | `physical` (sharp) or `logical` (cheaper) render size |
| `WE_EFFECTS` | enable/disable the effect chain |
| `WE_SLEEP_MODE` | `never` / `fullscreen` / `maximized` sleep policy |
| `WE_SCENE_ZEROCOPY`, `WE_VIDEO_ZEROCOPY` | dmabuf zero-copy paths |
| `WE_PROFILE_PASSES`, `WE_PERF_SCISSOR`, `WE_PERF_RES_SCALE` | renderer profiling and bandwidth savers |
| `WE_SETPROP_FAST`, `WE_SETPROP_RECT` | partial refresh when only a property changed |

**Behaviour / integration**

| Variable | Effect |
|---|---|
| `WE_FFMPEG`, `WE_FFPROBE`, `WE_FFMPEG_LIB`, `WE_VAAPI_DEVICE` | where ffmpeg lives, which VAAPI node to use |
| `WE_AUDIO_SOURCE`, `WE_AUDIO_DEVICE`, `WE_AUDIO_SPECTRUM` | audio spectrum input |
| `WE_PROP_<NAME>=<value>` | pre-set a user property |
| `WE_POINTER`, `WE_POINTER_GLOBAL`, `WE_MOUSE_OVERRIDE_MS` | pointer input source |
| `WE_RESTORE_APP_STATE` | restore per-scene props/fps after a kernel restart |
| `WPHUB_LIBRARY_DIRS` | colon-separated local wallpaper roots (default `~/Templates`); overrides the config list and the state file |
| `WPHUB_NO_AUTO_APPLY` | do not re-apply the last wallpaper when the kernel is idle |
| `WE_WATCHDOG*`, `WE_FADE*` | stall watchdog and fade behaviour |

**Diagnostics (off by default, no cost on the hot path)** — `WE_MOUSE_DEBUG`,
`WE_LOOP_SLOW_MS`, `WE_WATCHDOG_DUMP`, `WE_COMMIT_DEADLINE_MS`, the `--debug-*` fault
injection flags in `docs/BUILDING.md`, and `WE_FUSE_DUMP_DIR` for the effect-chain
regression test. The kernel can be told to fake a stalled main loop or a dead compositor
so the recovery paths are testable without crashing a real session; those flags take
effect only when passed explicitly.

## Legal

* **This repository contains no Steam content and no wallpaper assets.** No `scene.pkg`,
  no `.tex`, no ripped shaders, no workshop files, no screenshots of other people's
  wallpapers.
* **You bring the wallpapers.** The engine plays scene directories that already exist on
  your disk and does not fetch wallpapers by default. The optional download is explicitly
  user-initiated and only fetches workshop content your Steam account is entitled to;
  this repository does not bundle or redistribute it. Which directories you use is up to
  you (see [Where wallpapers come from](#where-wallpapers-come-from)); Steam is one
  optional source among several, not a requirement.
* **No Wallpaper Engine code is used or included.** The format knowledge here was
  derived from the data files and from public reimplementation projects; no Valve or
  Wallpaper Engine binaries, shaders or source are redistributed. Wallpaper Engine is a
  trademark of its respective owner; this project is not affiliated with or endorsed by
  Valve or the Wallpaper Engine authors.
* The vendored `proto/control.proto` schema comes from the MIT-licensed `waywallen`
  project (see `crates/wallpaper-hub/proto/NOTICE`); it describes a data model only.
* Project code is MIT (see `LICENSE`). Dependencies keep their own licenses
  (`libcosmic` is MPL-2.0, `glow`/`khronos-egl`/`smithay-client-toolkit` are MIT/Apache-2.0).

## Contributing

Bug reports with the scene id and a description of what looks wrong are the most useful
thing you can send. Please read [`CONTRIBUTING.md`](CONTRIBUTING.md) before opening a
PR — in particular the rule about not attaching copyrighted wallpaper assets.

---

完整中文版：[**README.md（中文）**](README.md) · 本文件：`README.en.md`
