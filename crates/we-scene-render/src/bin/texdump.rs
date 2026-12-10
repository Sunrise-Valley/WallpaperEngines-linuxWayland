// SPDX-License-Identifier: MIT
//
// 诊断小工具：把 scene.pkg 里的一张 `.tex` 解出来存成 PNG，用来肉眼验收解码器
// （DXT/LZ4/裸像素这些"能出图但颜色可能错"的路径，必须看图）。
//
// 用法：texdump <壁纸目录或 scene.pkg> <贴图名子串> <输出.png>

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 {
        eprintln!("用法：texdump <壁纸目录|scene.pkg> <贴图名子串> <输出.png>");
        return ExitCode::from(2);
    }
    // 直接给一个 `.tex` 文件（引擎资产，如 fog1.tex）⇒ 跳过 pkg，按单文件解。
    if args[1].ends_with(".tex") {
        let bytes = match std::fs::read(&args[1]) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("读不了 {}：{e}", args[1]);
                return ExitCode::FAILURE;
            }
        };
        println!("贴图 {}  {} 字节", args[1], bytes.len());
        return dump(&bytes, &args[3]);
    }
    let pkg_path = if args[1].ends_with(".pkg") {
        std::path::PathBuf::from(&args[1])
    } else {
        std::path::Path::new(&args[1]).join("scene.pkg")
    };
    let data = match std::fs::read(&pkg_path) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("读不了 {}：{e}", pkg_path.display());
            return ExitCode::FAILURE;
        }
    };
    let pkg = match we_scene::pkg::Pkg::parse(&data) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("pkg 解析失败：{e}");
            return ExitCode::FAILURE;
        }
    };

    // 名字里含子串的所有 .tex（`--all` 时不限 .tex）；默认只取第一个
    let mut hits: Vec<&we_scene::pkg::Entry> = pkg
        .entries
        .iter()
        .filter(|e| e.name.contains(&args[2]) && e.name.ends_with(".tex"))
        .collect();
    hits.sort_by_key(|e| e.name.clone());
    if hits.is_empty() {
        eprintln!("包里没有名字含 {:?} 的 .tex", args[2]);
        return ExitCode::FAILURE;
    }
    let e = hits[0];
    let bytes = pkg.slice(&data, e).unwrap();
    println!("贴图 {}  {} 字节", e.name, bytes.len());
    dump(bytes, &args[3])
}

/// 把一段 `.tex` 字节解成 PNG。
fn dump(bytes: &[u8], out: &str) -> ExitCode {
    match we_scene::tex::decode(bytes) {
        Ok(we_scene::tex::Decoded::Rgba(p)) => {
            println!("  裸像素 {}x{}", p.width, p.height);
            let img = image::RgbaImage::from_raw(p.width, p.height, p.rgba).unwrap();
            img.save(out).unwrap();
            println!("  已写出 {}", out);
        }
        Ok(we_scene::tex::Decoded::Container(kind, data)) => {
            println!("  容器 {:?} {} 字节", kind, data.len());
            let img = image::load_from_memory(&data).unwrap().to_rgba8();
            println!("  解出 {}x{}", img.width(), img.height());
            img.save(out).unwrap();
            println!("  已写出 {}", out);
        }
        Err(err) => {
            eprintln!("  解不开：{err}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}
