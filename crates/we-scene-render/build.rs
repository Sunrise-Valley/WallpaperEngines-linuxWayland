// SPDX-License-Identifier: MIT
//! 编译 `c/av_decode.c`（视频 0 拷贝用的进程内 VAAPI 解码）并链接 libav*。
//! 为什么解码这半边放在 C：`AVCodecContext` / `AVHWFramesContext` 的字段布局随 ffmpeg
//! 版本变，手抄成 Rust FFI 既长又没法校验。放 C 里由**真头文件**保证正确，Rust 侧只看到
//! 一个 5 函数的稳定 ABI（`c/av_decode.h`）。
//! 头文件是无 root 提的 dev 包（`apt-get download` + `dpkg -x`，做法写在
//! 说明 的常用命令里）。路径可用 `FFMPEG_DEV_ROOT` 覆盖。

use std::path::{Path, PathBuf};
use std::process::Command;

/// 读 `#define NAME <n>`（ffmpeg 的 `version_major.h` / `version.h` 两种布局都认）。
fn av_major(inc: &Path, lib: &str, macro_name: &str) -> Option<u32> {
    for file in ["version_major.h", "version.h"] {
        let Ok(s) = std::fs::read_to_string(inc.join(lib).join(file)) else {
            continue;
        };
        for line in s.lines() {
            let Some(rest) = line.trim().strip_prefix("#define") else {
                continue;
            };
            let mut it = rest.split_whitespace();
            if it.next() == Some(macro_name) {
                if let Some(v) = it.next().and_then(|v| v.parse::<u32>().ok()) {
                    return Some(v);
                }
            }
        }
    }
    None
}

fn env_u32(name: &str) -> Option<u32> {
    std::env::var(name).ok().and_then(|v| v.trim().parse().ok())
}

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let dev = std::env::var("FFMPEG_DEV_ROOT").unwrap_or_else(|_| {
        format!(
            "{}/.local/opt/ffmpeg-dev",
            std::env::var("HOME").unwrap_or_else(|_| ".".into())
        )
    });
    let inc = PathBuf::from(&dev).join("usr/include/x86_64-linux-gnu");

    let src = manifest.join("c/av_decode.c");
    let hdr = manifest.join("c/av_decode.h");
    println!("cargo:rerun-if-changed={}", src.display());
    println!("cargo:rerun-if-changed={}", hdr.display());
    println!("cargo:rerun-if-env-changed=FFMPEG_DEV_ROOT");
    println!("cargo:rerun-if-env-changed=WE_AVCODEC_MAJOR");
    println!("cargo:rerun-if-env-changed=WE_AVFORMAT_MAJOR");
    println!("cargo:rerun-if-env-changed=WE_AVUTIL_MAJOR");

    if !inc.join("libavcodec/avcodec.h").exists() {
        panic!(
            "找不到 libav 头文件：{}\n\
             无 root 取法（见 docs/BUILDING.md）：\n\
               apt-get download libavcodec-dev libavformat-dev libavutil-dev libdrm-dev\n\
               mkdir -p ~/.local/opt/ffmpeg-dev && for f in *.deb; do dpkg -x \"$f\" ~/.local/opt/ffmpeg-dev/; done\n\
             或者设 FFMPEG_DEV_ROOT 指向已有的 prefix。",
            inc.display()
        );
    }

    let obj = out.join("av_decode.o");
    let lib = out.join("libav_decode.a");
    let st = Command::new("gcc")
        .args(["-O2", "-fPIC", "-Wall", "-Wno-unused-parameter", "-I"])
        .arg(&inc)
        .arg("-c")
        .arg(&src)
        .arg("-o")
        .arg(&obj)
        .status()
        .expect("调不起 gcc");
    assert!(st.success(), "编译 c/av_decode.c 失败");
    let st = Command::new("ar")
        .arg("rcs")
        .arg(&lib)
        .arg(&obj)
        .status()
        .expect("调不起 ar");
    assert!(st.success(), "打包 libav_decode.a 失败");

    // soname 的 major 从**当前系统的 ffmpeg 头文件**里读，而不是写死。
    // ffmpeg 6/7/9 分别是 libavcodec.so.60/61/63、libavformat.so.60/61/63、
    // libavutil.so.58/59/61 —— 写死任何一个版本都只能在一台机器上链接。
    // 头文件里读不到时可用 `WE_AVCODEC_MAJOR` / `WE_AVFORMAT_MAJOR` /
    // `WE_AVUTIL_MAJOR` 显式覆盖（少见布局/交叉编译）。
    let codec = env_u32("WE_AVCODEC_MAJOR")
        .or_else(|| av_major(&inc, "libavcodec", "LIBAVCODEC_VERSION_MAJOR"))
        .unwrap_or_else(|| {
            panic!(
                "读不到 LIBAVCODEC_VERSION_MAJOR（{}）；可设 WE_AVCODEC_MAJOR=61",
                inc.join("libavcodec").display()
            )
        });
    let format = env_u32("WE_AVFORMAT_MAJOR")
        .or_else(|| av_major(&inc, "libavformat", "LIBAVFORMAT_VERSION_MAJOR"))
        .unwrap_or_else(|| {
            panic!(
                "读不到 LIBAVFORMAT_VERSION_MAJOR（{}）；可设 WE_AVFORMAT_MAJOR=61",
                inc.join("libavformat").display()
            )
        });
    let util = env_u32("WE_AVUTIL_MAJOR")
        .or_else(|| av_major(&inc, "libavutil", "LIBAVUTIL_VERSION_MAJOR"))
        .unwrap_or_else(|| {
            panic!(
                "读不到 LIBAVUTIL_VERSION_MAJOR（{}）；可设 WE_AVUTIL_MAJOR=59",
                inc.join("libavutil").display()
            )
        });

    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=av_decode");
    // 系统里通常只有 `libavcodec.so.61` 这种 soname、没有链接器要的 `.so`
    // （除非装了 -dev 包）⇒ 用 verbatim 直连版本化文件名。若用户把运行时库
    // 解包在 FFMPEG_DEV_ROOT 里，也把那个 lib 目录加进搜索路径。
    let libdir = PathBuf::from(&dev).join("usr/lib/x86_64-linux-gnu");
    if libdir.join(format!("libavcodec.so.{codec}")).exists() {
        println!("cargo:rustc-link-search=native={}", libdir.display());
    }
    println!("cargo:rustc-link-lib=dylib:+verbatim=libavformat.so.{format}");
    println!("cargo:rustc-link-lib=dylib:+verbatim=libavcodec.so.{codec}");
    println!("cargo:rustc-link-lib=dylib:+verbatim=libavutil.so.{util}");
}
