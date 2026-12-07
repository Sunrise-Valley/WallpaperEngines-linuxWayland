//! 诊断：从 `scene.pkg` 里按名字取任意条目（材质/模型/特效 json、shader 源码）。
//!
//! 用法：`pkgcat <壁纸目录> <名字子串> [输出文件]`
//! 不给输出文件时只打印条目名/大小；给了就写出第一个匹配条目。

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let (Some(dir), Some(pat)) = (args.get(1), args.get(2)) else {
        eprintln!("用法：pkgcat <壁纸目录> <名字子串> [输出文件]");
        return ExitCode::from(2);
    };
    let dir = PathBuf::from(dir);
    let proj = match we_scene::Project::read_dir(&dir) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("读 project.json 失败：{e}");
            return ExitCode::FAILURE;
        }
    };
    let pkg_bytes = match std::fs::read(proj.scene_pkg()) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("读 scene.pkg 失败：{e}");
            return ExitCode::FAILURE;
        }
    };
    let pkg = match we_scene::pkg::Pkg::parse(&pkg_bytes) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("解析 scene.pkg 失败：{e}");
            return ExitCode::FAILURE;
        }
    };
    let mut hits: Vec<&we_scene::pkg::Entry> = pkg
        .entries
        .iter()
        .filter(|e| e.name.contains(pat.as_str()))
        .collect();
    hits.sort_by_key(|e| e.name.clone());
    if hits.is_empty() {
        eprintln!("没有名字含 {pat:?} 的条目");
        return ExitCode::FAILURE;
    }
    match args.get(3) {
        None => {
            for e in &hits {
                println!("{}  {} 字节", e.name, e.size);
            }
            ExitCode::SUCCESS
        }
        Some(out) => {
            let e = hits[0];
            match pkg.slice(&pkg_bytes, e) {
                Some(data) => match std::fs::write(out, data) {
                    Ok(()) => {
                        println!("已写出 {}（{} 字节）→ {out}", e.name, data.len());
                        ExitCode::SUCCESS
                    }
                    Err(err) => {
                        eprintln!("写 {out} 失败：{err}");
                        ExitCode::FAILURE
                    }
                },
                None => {
                    eprintln!("取条目 {} 失败", e.name);
                    ExitCode::FAILURE
                }
            }
        }
    }
}
