<p align="center">
  <img src="docs/assets/logo.svg" width="120" alt="Wallpaper Hub logo">
</p>

# Wallpaper Hub

[中文](README.md) | **English**

**A native Linux engine for Wallpaper Engine *scene* wallpapers: renders `scene.pkg` on a
`wlr-layer-shell` background surface on Wayland — no Wine, no Electron, no WebView.**

- Own Rust parser + GL/EGL renderer for scene, video and image wallpapers.
- libcosmic front-end: library browsing, workshop search/filters, property editing,
  per-wallpaper fps and volume.
- Optional workshop downloads: Steam Mobile App QR login, quarantine plus structural
  validation before import.

**Version:** 1.0.3 · [CHANGELOG](CHANGELOG.md) ·
[Releases](https://github.com/Sunrise-Valley/WallpaperEngines-linuxWayland/releases) ·
[Architecture](ARCHITECTURE.md) · [Building](docs/BUILDING.md)

## Desktop compatibility

| Desktop / compositor | Support |
|---|---|
| KDE Plasma 6 / 5.27 (Wayland) | ✅ Full |
| Sway / Hyprland / Wayfire / Niri and other wlroots | ✅ Full |
| COSMIC | ✅ Full (native target) |
| GNOME (Mutter) | ⚠️ Hub UI only; cannot show the wallpaper |
| X11 | ❌ Unsupported |

The wallpaper layer needs `wlr-layer-shell`, which GNOME does not implement. The tray is a
StatusNotifierItem (native on KDE; GNOME needs the AppIndicator extension); the mini
properties panel and window activation are limited outside COSMIC.

## Install

Pick the package for your distribution (**not interchangeable**), from
[Releases](https://github.com/Sunrise-Valley/WallpaperEngines-linuxWayland/releases):

| System | Package | Dependencies |
|---|---|---|
| Debian 13 | `wallpaper-hub_1.0.3_amd64_debian13.deb` | `libav*61` / glibc ≥ 2.39 |
| Kubuntu 24.04 | `wallpaper-hub_1.0.3_amd64_kubuntu24.04.deb` | `libav*60` / glibc ≥ 2.39 |
| Debian forky/sid (COSMIC test environment) | `wallpaper-hub_1.0.3_amd64_forky-cosmic.deb` | `libav*63` / glibc ≥ 2.43 |

```sh
sudo apt install ./wallpaper-hub_1.0.3_amd64_debian13.deb
systemctl --user daemon-reload
systemctl --user enable --now wallpaper-hub.service
```

Other distributions, or when changing the code: build from
[docs/BUILDING.md](docs/BUILDING.md), or run `packaging/build-deb.sh` locally to get a
package whose dependencies match your system.

## Quick start

- Library roots default to `~/Templates` (each subdirectory is one wallpaper); override
  with `WPHUB_LIBRARY_DIRS` (colon-separated).
- From a terminal: `scripts/we-ctl apply-scene <id|path>`.
- Closing the main window keeps the app in the tray; tray *Quit* stops the kernel.
- Workshop download: detail panel → *Download to library* → scan with the Steam Mobile App;
  only scene / video / image are accepted.

## Features

- **Scene rendering** — `scene.pkg` (PKGV / TEX / scene.json), a render-target pass
  pipeline, puppet skeletal animation, effect chains, masks and linked layers, text
  objects.
- **Interaction and properties** — mouse-driven effects, parallax and particles; author
  properties (text/color/bool/combo/slider) edit live, script properties run embedded
  JavaScript.
- **Playback** — per-wallpaper fps (15–60), time scale (0.25–3.0), volume/mute; switching
  wallpapers does not black out.
- **Video and images** — ffmpeg decoding with an optional in-process VAAPI zero-copy path;
  images keep their aspect ratio.
- **Audio-reactive scenes** — 16-band spectrum from PipeWire/PulseAudio.
- **Occlusion sleep** — stop rendering and pause ffmpeg while covered or locked; CPU drops
  to roughly zero.
- **Offline renderer** — `we-scene-render` produces a single deterministic frame for
  comparison and regression tests.

## Why it is different

| | Typical Linux WE players | Wallpaper Hub |
|---|---|---|
| Runtime | Wine + D3D translation, or Electron/CEF | native Rust, EGL/GLES, no bundled browser |
| Surface | a normal window / X11 root | `zwlr_layer_shell_v1` background layer per output |
| Format | a subset, or the Windows runtime | own PKGV/TEX/scene.json/MDLV parsers |
| Verification | eyeball it | deterministic offline single-frame rendering |

## Build from source

```sh
cargo build --release --manifest-path crates/we-native/Cargo.toml
cargo build --release --manifest-path crates/wallpaper-hub/Cargo.toml
```

Dependencies, offline builds, ffmpeg headers and packaging are documented in
[docs/BUILDING.md](docs/BUILDING.md); renderer internals are in
[ARCHITECTURE.md](ARCHITECTURE.md).

## Known limitations

- Tested on a limited sample; not every workshop wallpaper reproduces exactly. Open an
  issue with the workshop ID if a scene looks wrong.
- Wayland only; GNOME gets the hub UI only, X11 is unsupported.
- `effects/shimmer` is still skipped (vec4/vec3 implicit truncation in the shader).
- Downloads get structural validation only; there is no antivirus engine yet.

## Legal

This repository contains no Steam/WE assets, shaders or code. Wallpaper Engine is a
trademark of its owner; you bring your own wallpapers. Format knowledge comes from the
data files and public reimplementations.

## Contributing

Issues should include the workshop ID and scene logs; see
[docs/BUILDING.md](docs/BUILDING.md) for build and test instructions.
