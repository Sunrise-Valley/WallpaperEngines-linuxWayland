<p align="center">
  <img src="docs/assets/logo.svg" width="120" alt="Wallpaper Hub logo">
</p>

<h1 align="center">Wallpaper Hub</h1>

<p align="center"><a href="README.md">中文</a> | <strong>English</strong></p>

<p align="center">
  <a href="https://sunrise-valley.github.io/wallpaper-hub/"><img alt="Official website" src="https://img.shields.io/badge/website-wallpaper--hub-0f766e"></a>
  <a href="https://github.com/Sunrise-Valley/wallpaper-hub/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/Sunrise-Valley/wallpaper-hub/actions/workflows/ci.yml/badge.svg?branch=main"></a>
  <a href="https://github.com/Sunrise-Valley/wallpaper-hub/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/Sunrise-Valley/wallpaper-hub"></a>
  <img alt="License: MIT" src="https://img.shields.io/github/license/Sunrise-Valley/wallpaper-hub">
  <img alt="Platform: Linux / Wayland" src="https://img.shields.io/badge/platform-Linux%20%2F%20Wayland-informational">
</p>

**A native Linux engine for Wallpaper Engine *scene* wallpapers: renders `scene.pkg`
on a `wlr-layer-shell` background surface on Wayland — no Wine, no Electron, no
WebView.**

- Own Rust parser + GL/EGL renderer for scene, video and image wallpapers.
- libcosmic front-end: library browsing, workshop search/filters, property editing,
  per-wallpaper fps and volume.
- Downloads page: four concurrent jobs, per-job cancel, completed/failed/cancelled
  history.
- Optional workshop downloads: Steam Mobile App QR login, quarantine and structural
  validation before import.

<p align="center">
  <img src="docs/assets/hub-ui.png" width="1200" alt="Wallpaper Hub main window: installed wallpapers with details and properties">
</p>

**Version:** 1.1.3 ·
[Website](https://sunrise-valley.github.io/wallpaper-hub/) ·
[Releases](https://github.com/Sunrise-Valley/wallpaper-hub/releases) ·
[CHANGELOG](CHANGELOG.md) ·
[Documentation](docs/README.md)

## Documentation

| Document | Contents |
|---|---|
| [Website](https://sunrise-valley.github.io/wallpaper-hub/) | Features, installers, compatibility and FAQ |
| [Architecture](docs/ARCHITECTURE.md) | Parser, renderer, kernel, control plane, data on disk |
| [Building](docs/BUILDING.md) | Dependencies, per-crate builds, running, tests |
| [Packaging](docs/PACKAGING.md) | Debian/Kubuntu/forky packages, verification, release checklist |
| [Compatibility](docs/COMPATIBILITY.md) | Desktop/compositor support, GNOME/Ubuntu notes |
| [Security](docs/SECURITY.md) | Threat model, input limits, vulnerability reporting |
| [Third-party notices](THIRD_PARTY_NOTICES.md) | Vendored code, dependency and artwork licenses |
| [Contributing](CONTRIBUTING.md) | Ground rules, tests, code conventions |

## Desktop compatibility

The wallpaper layer needs `zwlr_layer_shell_v1`. Wayland alone is not enough: the
compositor must implement that optional protocol.

| Desktop / compositor | Wallpaper layer | Hub UI |
|---|---|---|
| KDE Plasma 6 / 5.27 (Wayland) | ✅ | ✅ |
| Sway / Hyprland / Wayfire / Niri and other wlroots | ✅ | ✅ |
| COSMIC | ✅ | ✅ (native target) |
| GNOME (Mutter), including Ubuntu 24.04 / 26.04 | ❌ | ⚠️ UI only |
| X11 | ❌ | ❌ |

GNOME does not implement `wlr-layer-shell`; Ubuntu 26.04 is Wayland-only and no longer
offers an Xorg session to fall back to. Ubuntu users should use Kubuntu/Plasma. See
[Compatibility](docs/COMPATIBILITY.md).

## Install

Pick the package for your distribution (**not interchangeable**), from
[Releases](https://github.com/Sunrise-Valley/wallpaper-hub/releases):

| System | Package | Dependencies |
|---|---|---|
| Debian 13 | `wallpaper-hub_1.1.3_amd64_debian13.deb` | `libav*61` / glibc ≥ 2.39 |
| Kubuntu 24.04 | `wallpaper-hub_1.1.3_amd64_kubuntu24.04.deb` | `libav*60` / glibc ≥ 2.39 |
| Debian forky/sid (COSMIC test environment) | `wallpaper-hub_1.1.3_amd64_forky-cosmic.deb` | `libav*63` / glibc ≥ 2.43 |

```sh
sudo apt install ./wallpaper-hub_1.1.3_amd64_debian13.deb
systemctl --user daemon-reload
systemctl --user enable --now wallpaper-hub.service
```

For other distributions or local changes, see [Building](docs/BUILDING.md), or run
`packaging/build-deb.sh` on the target system.

## Quick start

- The library defaults to `~/Templates` (one wallpaper per subdirectory); override with
  `WPHUB_LIBRARY_DIRS` (colon-separated).
- UI pages: Wallpapers / Workshop / Downloads / Settings; workshop results can be
  downloaded directly into the library.
- CLI: `scripts/we-ctl apply-scene <id|path>`, `pause`, `status`.
- Closing the main window keeps the app in the tray; the kernel stops only on
  tray → Quit.
- Downloads accept scene / video / image only. `application` / `web`, scripts, archives,
  symlinks and executables are rejected before import.

## Features

- **Scene rendering**: `scene.pkg` (PKGV / TEX / scene.json), pass pipeline with render
  targets, puppet skinning, effect chains, masks/linked layers, text objects.
- **Interaction and properties**: pointer-driven effects/parallax/particles; author
  text/color/bool/combo/slider properties edited live; script properties run embedded
  JavaScript with resource limits.
- **Playback**: per-wallpaper fps (24–60), time scale (0.25–3.0), volume/mute; no black
  frame when switching wallpapers.
- **Video/image**: ffmpeg decoding with optional in-process VAAPI zero-copy; images keep
  their aspect ratio.
- **Audio response**: 16-band PipeWire/PulseAudio spectrum.
- **Occlusion sleep**: fullscreen windows/lock screen stop rendering and pause ffmpeg;
  CPU usage drops close to zero.
- **Downloads**: native Steam protocol with QR login, quarantine plus structural
  validation, four concurrent jobs with per-job cancel.
- **Offline rendering**: deterministic single-frame output for comparison and
  regression testing.

## Differences from common setups

| | Typical Linux WE player | Wallpaper Hub |
|---|---|---|
| Runtime | Wine + D3D translation, or Electron/CEF | Native Rust, EGL/GLES, no embedded browser |
| Surface | Normal window / X11 root | One `zwlr_layer_shell_v1` background layer per output |
| Formats | Subset reimplementation or proprietary runtime | Own PKGV/TEX/scene.json/MDLV parsers |
| Verification | Visual inspection | Deterministic offline frames |

## Known limitations

- The test corpus is limited; not every workshop wallpaper is reproduced exactly. Report
  issues with the workshop id.
- Wayland only; GNOME can only use the hub UI, X11 is unsupported.
- Multi-monitor: image wallpapers are drawn on every output; scene/video currently
  render on the first output only. Multi-output sync, per-output wallpapers and
  per-output occlusion sleep are not implemented yet.
- Some scenes reference built-in shaders/models. None are bundled and no installation
  directory is read automatically; set `WE_ASSETS_DIR` to a directory you are allowed
  to use if needed.
- `effects/shimmer` is still skipped (implicit vec4/vec3 truncation in its shader).
- Downloads perform structural validation only, not antivirus scanning; see
  [Security](docs/SECURITY.md) for the threat model.

## Legal

This repository contains no Steam/WE assets, shaders or code; Wallpaper Engine is a
trademark of its owner and this project is not affiliated with Valve or Wallpaper
Engine. Wallpapers are supplied by you; use only content you have the right to use.
Format knowledge comes from public data files and independent verification.

Optional workshop downloads use your own Steam account and are subject to Valve's
Steam Subscriber Agreement and Wallpaper Engine's terms. The project does not change
subscriptions or account state, and does not bypass Steam authentication or DRM.

See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for third-party components and
licenses.

## Contributing

Include the workshop id / scene log in issues. See [CONTRIBUTING.md](CONTRIBUTING.md)
and [Building](docs/BUILDING.md) for tests and conventions.
