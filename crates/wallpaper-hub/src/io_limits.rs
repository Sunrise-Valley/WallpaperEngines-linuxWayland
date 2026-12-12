// SPDX-License-Identifier: MIT
//
//! 读取「工坊/本地壁纸目录」里的文件时的统一上限。
//!
//! 这些文件都来自不可信内容（工坊作者或损坏的下载），不能直接
//! `fs::read`/`read_to_string`：一个几十 GB 的 `project.json` 就能把界面 OOM。
//! 统一走这里，先看 metadata，再用 `take(max + 1)` 兜住“文件在检查后变大”。

use std::io::Read;
use std::path::Path;

/// `project.json`：真实文件只有几 KB 到几百 KB，4MB 已非常宽裕。
pub const PROJECT_JSON_MAX: u64 = 4 * 1024 * 1024;
/// Steam depot manifest（解压后）：正常条目几百 KB 到几 MB。
pub const MANIFEST_MAX: u64 = 64 * 1024 * 1024;
/// Steam refresh token 文件：正常 < 1KB。
pub const TOKEN_MAX: u64 = 1024 * 1024;
/// 本地宣传图 / 预览图：高分辨率 PNG 也远小于 32MB。
pub const PROMO_IMAGE_MAX: u64 = 32 * 1024 * 1024;
/// 卡片/详情页缩略图源文件。
pub const THUMB_FILE_MAX: u64 = 32 * 1024 * 1024;
/// 属性覆盖表 / 预设这类自己的配置文件。
pub const CONFIG_JSON_MAX: u64 = 8 * 1024 * 1024;

/// 读一个文件，最多 `max` 字节。
///
/// - 只接受普通文件（设备文件、FIFO、目录一律拒绝，避免 `/dev/zero` 读不完）；
/// - 用 `metadata`（跟随符号链接）保留本地库里符号链接文件的可用性；
/// - 读取时再 `take(max + 1)`，防止检查后文件被换大。
pub fn read_limited(path: &Path, max: u64) -> Option<Vec<u8>> {
    let md = std::fs::metadata(path).ok()?;
    if !md.is_file() || md.len() > max {
        return None;
    }
    let f = std::fs::File::open(path).ok()?;
    let mut buf = Vec::with_capacity(md.len() as usize);
    f.take(max.saturating_add(1)).read_to_end(&mut buf).ok()?;
    if buf.len() as u64 > max {
        return None;
    }
    Some(buf)
}

/// 同 [`read_limited`]，但要求 UTF-8。
pub fn read_string_limited(path: &Path, max: u64) -> Option<String> {
    String::from_utf8(read_limited(path, max)?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(tag: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!(
            "wphub-io-limit-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn reads_at_the_limit_but_not_over_it() {
        let d = tmpdir("plain");
        let p = d.join("x.bin");
        std::fs::write(&p, b"12345678").unwrap();
        assert_eq!(read_limited(&p, 8).as_deref(), Some(&b"12345678"[..]));
        assert!(read_limited(&p, 7).is_none());
        assert!(read_string_limited(&p, 8).is_some());
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn rejects_non_regular_files_and_directories() {
        let d = tmpdir("nonfile");
        assert!(read_limited(&d, 1024).is_none(), "目录必须拒绝");
        // 设备文件：读起来可能永远不返回，必须在 metadata 阶段拒绝。
        #[cfg(unix)]
        assert!(read_limited(std::path::Path::new("/dev/zero"), 1024).is_none());
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn rejects_invalid_utf8_for_string_reads() {
        let d = tmpdir("utf8");
        let p = d.join("x.txt");
        std::fs::write(&p, [0xff, 0xfe]).unwrap();
        assert!(read_string_limited(&p, 16).is_none());
        assert!(read_limited(&p, 16).is_some());
        std::fs::remove_dir_all(d).ok();
    }
}
