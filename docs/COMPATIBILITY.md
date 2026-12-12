# Desktop compatibility

The wallpaper layer is a `zwlr_layer_shell_v1` (wlr-layer-shell) background surface,
one surface per output. Wayland itself is not enough: the compositor must implement
that optional protocol. GNOME's Mutter does not.

| Desktop / compositor | Wallpaper layer | Hub UI |
|---|---|---|
| KDE Plasma 6 / 5.27 (Wayland) | ✅ | ✅ |
| Sway / Hyprland / Wayfire / Niri and other wlroots compositors | ✅ | ✅ |
| COSMIC | ✅ | ✅ (native target) |
| GNOME (Mutter), including Ubuntu 24.04 / 26.04 | ❌ | ⚠️ limited |
| X11 | ❌ | ❌ |

## GNOME

GNOME draws its own background inside GNOME Shell; there is no protocol that lets a
normal client place a surface behind it. `wlr-layer-shell` is not implemented by Mutter,
so `we-native` cannot create the wallpaper layer.

- On GNOME, the hub can still be launched as an ordinary application, but it cannot show
  a wallpaper.
- Ubuntu 24.04 defaults to GNOME on Wayland. Ubuntu 26.04 is Wayland-only and no longer
  offers an “Ubuntu on Xorg” session, so switching to Xorg is not a workaround.
- XWayland does not help: an X11 application is still a normal Wayland window to Mutter,
  not a desktop background.
- A future GNOME integration would need a GNOME Shell extension plus a headless frame
  source; it is not part of 1.1.x.

Use KDE Plasma (for example Kubuntu) or a wlroots compositor if you need the wallpaper
layer. GNOME users can still use the hub for browsing/downloading, but should treat the
live wallpaper feature as unsupported.

## Ubuntu / Kubuntu

- **Ubuntu Desktop 24.04 (GNOME)**: hub UI only.
- **Ubuntu Desktop 26.04 (GNOME 50, Wayland-only)**: hub UI only.
- **Kubuntu 24.04 (Plasma 5.27 / Wayland)**: full support.
- **Kubuntu 26.04 (Plasma 6.6 / Wayland)**: expected full support; packages for 26.04
  must be built against that release's libraries (the 24.04 package is not
  interchangeable).

## Other limitations outside COSMIC

- The tray uses StatusNotifierItem. KDE supports it natively; GNOME needs the
  AppIndicator extension.
- Multi-output: one background layer is created per output, but scene and video
  rendering currently targets the first output only (image wallpapers are drawn on
  every output). Per-output wallpapers, per-output occlusion sleep and per-output
  pointer mapping are not implemented yet.
- The mini properties panel and “activate window” path are most complete on COSMIC.
- Multi-output, fractional scaling and hot-plug behaviour depend on the compositor.

See [Building](BUILDING.md) for development and [Packaging](PACKAGING.md) for the
available release targets.
