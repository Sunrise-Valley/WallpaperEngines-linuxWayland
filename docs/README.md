# Documentation

Start with the root [README](../README.md) for install and day-to-day use.

| Document | What it covers |
|---|---|
| [Architecture](ARCHITECTURE.md) | Parser, renderer, kernel, control plane, data on disk |
| [Building](BUILDING.md) | Dependencies, building each crate, running the kernel/UI, tests |
| [Packaging](PACKAGING.md) | The three `.deb` targets, build/verify/release checklist |
| [Compatibility](COMPATIBILITY.md) | Supported desktops and compositors, GNOME/Ubuntu notes |
| [Security](SECURITY.md) | Threat model, input limits, how to report a vulnerability |
| [Third-party notices](../THIRD_PARTY_NOTICES.md) | Vendored code, Rust dependencies and artwork licenses |
| [Changelog](../CHANGELOG.md) | Release history |
| [Contributing](../CONTRIBUTING.md) | Ground rules, tests, code conventions |

The kernel, renderer and parser are separate crates under [`crates/`](../crates):

- `we-scene` — `scene.pkg` / `scene.json` / `.tex` parsing, no GL or Wayland.
- `we-scene-render` — GL/EGL renderer and the offline `we-scene-render` CLI.
- `we-native` — Wayland layer-shell kernel and control plane.
- `wallpaper-hub` — the libcosmic desktop front-end.
