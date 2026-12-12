# Packaging

The project ships one Debian package per target ABI. They are **not interchangeable**:
the kernel links against the target distribution's ffmpeg sonames and glibc.

| Target | Release asset name | Dependencies |
|---|---|---|
| Debian 13 (trixie) | `wallpaper-hub_<version>_amd64_debian13.deb` | `libav*61`, glibc ≥ 2.39 |
| Kubuntu 24.04 | `wallpaper-hub_<version>_amd64_kubuntu24.04.deb` | `libav*60`, glibc ≥ 2.39 |
| Debian forky/sid (COSMIC test environment) | `wallpaper-hub_<version>_amd64_forky-cosmic.deb` | `libav*63`, glibc ≥ 2.43 |

`build-deb.sh` always writes `dist/wallpaper-hub_<version>_amd64.deb`; the target suffix
is added when the three files are collected for a release.

## Package contents

- `/usr/bin/wallpaper-hub` — libcosmic front-end.
- `/usr/bin/we-native` — layer-shell kernel.
- `/usr/lib/systemd/user/wallpaper-hub.service` and
  `wallpaper-native-kernel.service`.
- desktop entry, hicolor icon, README/CHANGELOG/ARCHITECTURE/COMPATIBILITY/SECURITY
  and `THIRD_PARTY_NOTICES.md` under `/usr/share/doc/wallpaper-hub/`.
- `Depends` is computed by `dpkg-shlibdeps`; `libegl1` and `libvulkan1` are added
  explicitly because they are loaded with `dlopen`.

## Native build

Run the build on a machine whose libraries match the target:

```sh
./packaging/build-deb.sh
```

The script:

1. builds `we-native` and `wallpaper-hub` in release mode;
2. stages the binaries, units, desktop file and docs;
3. computes `Depends` with `dpkg-shlibdeps`;
4. writes `dist/wallpaper-hub_<version>_amd64.deb`.

`dist/` is git-ignored. The default version comes from
`crates/wallpaper-hub/Cargo.toml`; `VERSION=` overrides it for local test builds.

## Cross-distribution builds

A package built on forky is not installable on Debian 13 or Kubuntu 24.04. For each
target, build inside a rootfs/chroot/container/VM of that release (a `bwrap` sandbox
works) with the matching `libav*-dev` headers. Keep the build artifacts out of the
source tree, for example by setting `CARGO_TARGET_DIR` to a directory inside the
sandbox.

The renderer's `build.rs` reads the major versions from the ffmpeg headers, so the
same source tree links correctly against `libav*60`, `61` or `63` when the headers
match.

## Release checklist

1. Bump the version in `crates/wallpaper-hub/Cargo.toml` and
   `crates/we-native/Cargo.toml`; update the two lockfiles and README package names.
2. Move the `[Unreleased]` notes in `CHANGELOG.md` to the new version.
3. Run the tests in each crate (`cargo test --locked`; the Steam live tests are
   ignored by default).
4. Build all three packages on their matching targets.
5. Verify each package (replace `<version>` with the version you built):
   ```sh
   dpkg-deb -f <deb> Package Version Architecture Depends
   dpkg-deb -x <deb> /tmp/pkg && strings /tmp/pkg/usr/bin/wallpaper-hub | grep -F '<version>'
   ```
6. Record the SHA-256 of each `.deb`.
7. Commit, create an annotated tag, push `main` and the tag.
8. Create a GitHub Release and attach the three `.deb` files. Do not commit `dist/`.

## Reproducibility

`packaging/build-deb.sh` pins archive timestamps to the last commit date
(`SOURCE_DATE_EPOCH`), strips the binaries, and stages a fixed file list. Two builds
from the same source and target should be byte-identical; different targets are
expected to differ.

See [Compatibility](COMPATIBILITY.md) for which desktops each package can run on.
