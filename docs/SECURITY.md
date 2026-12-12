# Security

## Supported versions

Security fixes land in the newest 1.1.x patch release. Older patch releases are not
maintained. The latest release is listed on the
[Releases](https://github.com/Sunrise-Valley/wallpaper-hub/releases) page.

## Reporting a vulnerability

Please use **GitHub Security Advisories**:
<https://github.com/Sunrise-Valley/wallpaper-hub/security/advisories/new>

Do not open a public issue containing exploit details, a malicious wallpaper, or
credentials. Include the affected version, the compositor/distribution, and a minimal
description of the impact; a private reproduction can be attached to the advisory.

There is no paid bug bounty.

## Threat model

Wallpaper content is untrusted:

- workshop items downloaded through Steam;
- directories in the local wallpaper library, including manually copied content;
- remote promo images referenced from a wallpaper's `project.json`;
- shader, JavaScript, texture, video and font data inside a scene package.

The downloader rejects `application` and `web` wallpapers, scripts, executables,
archives and symlinks. It downloads into a quarantine directory and runs structural
validation before importing into the wallpaper library. This is **not** an antivirus:
a scene/video/image that passes validation is still executed/parsed by the renderer.

## Defenses in 1.1.x

- Depot manifest paths and symlink entries are rejected before writing.
- `scene.pkg`, `project.json`, manifest, resource, font, promo and cache files have size
  limits; TEX decoding has per-image pixel/edge limits.
- Scene assets and shader `#include` names are resolved through a safe relative-path
  check; shader expansion has byte/include-count/depth budgets.
- Per-scene texture and RT budgets bound GPU memory; effect FBO scale is validated.
- Embedded JavaScript runs with loop, recursion, VM-stack and `ArrayBuffer` limits, and
  script/text source lengths are capped.
- Promo images require HTTPS, block loopback/private/link-local destinations, disable
  redirects, and have per-wallpaper count and cache-size limits.
- Download metadata calls have timeouts; free disk space is checked before download.
- The Steam refresh token is written atomically with mode `0600` and is never sent
  anywhere except Steam. Logout removes the local token.
- The kernel control plane is a local Unix socket under `XDG_RUNTIME_DIR`.

## Known residual risks

- Video decoding uses ffmpeg in the kernel process (through a small C shim). A decoder
  vulnerability in ffmpeg would affect the kernel process.
- Scene shaders and scene JavaScript are parsed inside the kernel. The limits above
  reduce resource-exhaustion risk but do not sandbox the GPU driver or the renderer.
- The downloader performs structural validation only; it does not scan for malware.
- GNOME is not supported for the wallpaper layer; see
  [Compatibility](COMPATIBILITY.md).
- A malicious local user who can write to your session can control the kernel socket;
  the same user can already read your session data.

If you find a bypass or a missing limit, please report it privately using the advisory
link above.
