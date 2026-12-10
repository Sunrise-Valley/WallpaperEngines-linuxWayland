// SPDX-License-Identifier: GPL-3.0-only
//!
//! **逐壁纸配置**：每个壁纸目录里一个统一文件 `.wallpaper-hub.json`。
//!
//! 设计约束（用户 2026-12-04 拍板）：
//! * 文件名**所有壁纸一致**，就这一个；内容至少 `{ "version": 1, "fps": 25 }`。
//! * 优先级：**壁纸文件 > 设置页的全局默认**；文件不存在 ⇒ 用全局默认。
//! * **读的时候绝不写盘**：只有用户在这条壁纸的属性里亲手改过帧率，才会创建它。
//! * **不改动场景原有文件**：这里只碰 `.wallpaper-hub.json`（以及写它时的同目录临时文件）。
//! * 写出原子化：同目录 `.<name>.tmp.<pid>.<nanos>` → `rename`，**不用 /tmp**。
//! * 保留文件里其它键（以后加音量/速度时不会把旧键冲掉）。

use crate::config::{self, FpsSource};
use std::io::Write;
use std::path::{Path, PathBuf};

/// 统一文件名（所有壁纸目录都用这一个）。
pub const FILE_NAME: &str = ".wallpaper-hub.json";
/// 当前格式版本。
pub const VERSION: u64 = 1;

pub fn path(dir: &Path) -> PathBuf {
    dir.join(FILE_NAME)
}

/// 读文件里的 `fps`（不存在/坏文件 ⇒ `None`；越界 ⇒ 夹紧并打一行日志）。
pub fn read_fps(dir: &Path) -> Option<u64> {
    let p = path(dir);
    let text = match std::fs::read_to_string(&p) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            eprintln!("[壁纸配置] 读不了 {}（{e}）⇒ 用全局默认", p.display());
            return None;
        }
    };
    let obj: serde_json::Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("[壁纸配置] {} 不是合法 JSON（{e}）⇒ 用全局默认", p.display());
            return None;
        }
    };
    let raw = match obj.get("fps").and_then(|v| v.as_u64()) {
        Some(v) => v,
        None => return None,
    };
    let v = config::clamp_fps(raw);
    if v != raw {
        eprintln!(
            "[壁纸配置] {} 里的 fps={raw} 越界，夹到 {v}（范围 {}..{}）",
            p.display(),
            config::FPS_MIN,
            config::FPS_MAX
        );
    }
    Some(v)
}

/// 这条壁纸实际该用的帧率：壁纸文件优先，否则全局默认。
pub fn resolve(dir: Option<&Path>, global: u64) -> (u64, FpsSource) {
    if let Some(dir) = dir
        && let Some(fps) = read_fps(dir)
    {
        return (fps, FpsSource::WallpaperFile);
    }
    (config::clamp_fps(global), FpsSource::GlobalDefault)
}

/// 读现有对象；文件不存在 ⇒ 空对象；存在但不是 JSON 对象 ⇒ 报错（**不覆盖用户文件**）。
fn read_object(dir: &Path) -> Result<serde_json::Map<String, serde_json::Value>, String> {
    let p = path(dir);
    let text = match std::fs::read_to_string(&p) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Default::default()),
        Err(e) => return Err(format!("读不了 {}：{e}", p.display())),
    };
    if text.trim().is_empty() {
        return Ok(Default::default());
    }
    match serde_json::from_str::<serde_json::Value>(&text) {
        Ok(serde_json::Value::Object(m)) => Ok(m),
        Ok(_) => Err(format!("{} 不是 JSON 对象，拒绝覆盖", p.display())),
        Err(e) => Err(format!("{} 不是合法 JSON（{e}），拒绝覆盖", p.display())),
    }
}

/// 原子写：同目录临时文件 → fsync → rename。失败会清掉临时文件。
fn write_object(dir: &Path, obj: &serde_json::Map<String, serde_json::Value>) -> Result<(), String> {
    let target = path(dir);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = dir.join(format!(".{FILE_NAME}.tmp.{}.{nanos}", std::process::id()));
    let body = serde_json::to_string_pretty(obj).map_err(|e| format!("序列化失败：{e}"))?;
    let mut f = std::fs::File::create(&tmp).map_err(|e| format!("建不了 {}：{e}", tmp.display()))?;
    let res = (|| -> std::io::Result<()> {
        f.write_all(body.as_bytes())?;
        f.write_all(b"\n")?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, &target)
    })();
    if let Err(e) = res {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("写不了 {}：{e}", target.display()));
    }
    Ok(())
}

/// 用户为这条壁纸设一个帧率 ⇒ **此刻才创建/更新** `.wallpaper-hub.json`。
/// 返回真正写进去的值（已夹紧）。
pub fn set_fps(dir: &Path, fps: u64) -> Result<u64, String> {
    let v = config::clamp_fps(fps);
    let mut obj = read_object(dir)?;
    obj.insert("version".into(), serde_json::json!(VERSION));
    obj.insert("fps".into(), serde_json::json!(v));
    write_object(dir, &obj)?;
    Ok(v)
}

/// 「恢复默认」：删掉 `fps` 键；若文件只剩 `version`（或空了）就连文件一起删掉。
/// 返回是否真的动过文件（日志用）。
pub fn clear_fps(dir: &Path) -> Result<bool, String> {
    let p = path(dir);
    let mut obj = read_object(dir)?;
    if obj.remove("fps").is_none() {
        return Ok(false);
    }
    let only_version = obj.is_empty() || (obj.len() == 1 && obj.contains_key("version"));
    if only_version {
        std::fs::remove_file(&p).map_err(|e| format!("删不了 {}：{e}", p.display()))?;
    } else {
        write_object(dir, &obj)?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(tag: &str) -> PathBuf {
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-tmp")
            .join(format!("prefs-{tag}-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&base).unwrap();
        base
    }

    #[test]
    fn missing_file_means_global_and_is_not_created() {
        let d = tmpdir("missing");
        assert_eq!(resolve(Some(&d), 25), (25, FpsSource::GlobalDefault));
        assert!(!path(&d).exists(), "只读不写：文件不存在时绝不创建");
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn file_wins_over_global() {
        let d = tmpdir("wins");
        assert_eq!(set_fps(&d, 30).unwrap(), 30);
        assert_eq!(resolve(Some(&d), 25), (30, FpsSource::WallpaperFile));
        assert_eq!(resolve(None, 25), (25, FpsSource::GlobalDefault));
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path(&d)).unwrap()).unwrap();
        assert_eq!(v["version"], 1);
        assert_eq!(v["fps"], 30);
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn values_are_clamped_and_bad_file_is_never_overwritten() {
        let d = tmpdir("clamp");
        assert_eq!(set_fps(&d, 1).unwrap(), 24);
        assert_eq!(set_fps(&d, 999).unwrap(), 60);
        std::fs::write(path(&d), "not json").unwrap();
        assert!(set_fps(&d, 25).is_err(), "坏文件拒绝覆盖（不能吞掉用户内容）");
        assert_eq!(std::fs::read_to_string(path(&d)).unwrap(), "not json");
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn reset_removes_key_then_file_and_keeps_other_keys() {
        let d = tmpdir("reset");
        std::fs::write(path(&d), r#"{"version":1,"fps":30,"volume":42}"#).unwrap();
        assert!(clear_fps(&d).unwrap());
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path(&d)).unwrap()).unwrap();
        assert!(v.get("fps").is_none(), "fps 键被删掉 ⇒ 回到全局默认");
        assert_eq!(v["volume"], 42, "其它键必须保留");
        assert_eq!(resolve(Some(&d), 25), (25, FpsSource::GlobalDefault));
        // 只有 fps 的文件 ⇒ 恢复默认会连文件一起删掉
        std::fs::write(path(&d), r#"{"version":1,"fps":30}"#).unwrap();
        assert!(clear_fps(&d).unwrap());
        assert!(!path(&d).exists());
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn set_fps_does_not_touch_scene_files() {
        let d = tmpdir("mtime");
        let scene = d.join("scene.pkg");
        std::fs::write(&scene, b"scene-bytes").unwrap();
        let before = std::fs::metadata(&scene).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(10));
        set_fps(&d, 40).unwrap();
        let after = std::fs::metadata(&scene).unwrap().modified().unwrap();
        assert_eq!(before, after, "场景原有文件的 mtime 不许变");
        assert_eq!(std::fs::read(&scene).unwrap(), b"scene-bytes");
        std::fs::remove_dir_all(d).ok();
    }
}
