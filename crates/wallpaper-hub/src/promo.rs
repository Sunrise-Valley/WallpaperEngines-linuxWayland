// SPDX-License-Identifier: MIT
//
//! 作者嵌入的**宣传图**：从壁纸自己的工程文件里**遍历**找出来，不按壁纸名特判。
//!
//! ## 数据来源清单（实测，本机 17 条工坊内容）
//!
//! 1. **`project.json` → `general.properties[*].text` 里的 HTML / BBCode 图片** —— 真·宣传图。
//! 作者把 `<img src="…">` 写进属性的 `text`（WE 的属性面板把这段当富文本渲染，
//! 上次本程序用 `strip_markup` 把它整段删掉了 ⇒ 用户看不到）。
//! 实测：`2887537617`（麻匪 礼服斯卡蒂）**7 张**、`3704273480`（麻匪 夏日影）**7 张**，
//! 全是 `https://i.ibb.co/…` 外链。**用户反馈里那张图就是这个来源。**
//!
//! 2. **`project.json` → `description` 里的 `[img]URL[/img]`** —— 描述里的宣传图。
//! 实测：`3299815325`（Shinobu Kocho）1 张（kym-cdn 外链）。
//!
//! 3. **`project.json` → `preview` 字段** → 目录里的 `preview.jpg` / `preview.gif` —— 那是**封面**，
//! 17 条全都有；界面已经拿它当详情面板顶部的大图，**不算"宣传图"**，本模块不碰它。
//!
//! 4. **`scene.pkg` 里的 `"preview": "preview/project.json"`** —— 实测**不是**图片资源：
//! 它是 WE 场景预览相机的工程引用（`camerapreview` 那一组配置）；
//! `strings scene.pkg | grep preview/` 只匹配到这些 JSON 键值，pkg 的目录树里没有
//! `preview/` 图片（`2887537617` 解包出来也只有 effects / materials / models / particles /
//! scene.json / shaders）。⇒ **不作为宣传图来源**。
//! 结论：**宣传图 = 工程文件文本里嵌入的图片引用**。遍历 `general.properties`（**每条属性**都看）
//! + `description`，认三种写法：`<img src=…>` / `[img]…[/img]` / `[img=…]`。
//! 引用是本地相对路径就直接读盘；是 **https** 外链就把图下回来缓存到
//! `~/.cache/wallpaper-hub/promo/`（以 URL 的 FNV-1a 哈希命名）。
//! 外链只接受 https、拒绝本机/内网地址、不跟随跳转；每壁纸最多 24 张，
//! 磁盘缓存有总条目/总字节上限。
//!
//! ## 并发与超时
//!
//! 宣传图数量少（实测最多 7 张）、体积小（73 KB ~ 680 KB），所以**按顺序**下、每张一个
//! 全局超时，一张失败不影响其余。下载全在后台线程，UI 线程一字节都不碰。

use std::net::{IpAddr, Ipv4Addr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// 一张宣传图。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Promo {
    /// 原始引用（外链 URL，或相对壁纸目录的路径）
    pub src: String,
    /// 本地文件（能直接喂给 image 组件）
    pub local: Option<PathBuf>,
}

impl Promo {
    /// 是外链（需要下载）。
    pub fn is_remote(&self) -> bool {
        self.local.is_none()
    }
}

/// 单张图的大小上限（实测最大 680 KB，留 8 MB 余量足够）
const MAX_BYTES: u64 = 8 * 1024 * 1024;
/// 一张壁纸最多展示/下载多少张宣传图（真实最多 7 张；防止恶意工程塞几千条）。
const MAX_PROMO_ITEMS: usize = 24;
/// 单段文本里最多解析多少条引用（`extract` 还会再按 24 截断）。
const MAX_REFS_PER_TEXT: usize = 64;
/// 宣传图磁盘缓存上限（整个 promo 目录）。
const CACHE_MAX_FILES: usize = 256;
const CACHE_MAX_BYTES: u64 = 128 * 1024 * 1024;
/// 崩溃留下的 `.part` 文件超过这个时间就清掉。
const PART_STALE: Duration = Duration::from_secs(3600);
const UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36";

// ── 抽取 ──────────────────────────────────────────────────────────────

/// 从一份 `project.json` 文本里抽出宣传图引用。
///
/// **遍历式**：`general.properties` 里**每一条**属性都看它的 `text`（不看属性名、不看类型），
/// 外加顶层 `description`。顺序 = 文件里的顺序。
pub fn extract(project_json: &str, dir: &Path) -> Vec<Promo> {
    let mut refs: Vec<String> = Vec::new();
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(project_json) {
        if let Some(d) = v.get("description").and_then(|d| d.as_str()) {
            refs.extend(img_refs(d));
        }
        if let Some(props) = v
            .get("general")
            .and_then(|g| g.get("properties"))
            .and_then(|p| p.as_object())
        {
            for p in props.values() {
                if let Some(t) = p.get("text").and_then(|t| t.as_str()) {
                    refs.extend(img_refs(t));
                }
            }
        }
    }

    let mut out: Vec<Promo> = Vec::new();
    for raw in refs {
        if out.len() >= MAX_PROMO_ITEMS {
            break;
        }
        let s = normalize_ref(&raw);
        if s.is_empty() {
            continue;
        }
        let remote = is_remote_ref(&s);
        let local = if remote {
            None
        } else {
            local_promo_path(dir, &s)
        };
        // 既不是外链、本地又找不到 ⇒ 丢掉（别给界面一个必然加载失败的引用）
        if !remote && local.is_none() {
            continue;
        }
        if !out.iter().any(|p| p.src == s) {
            out.push(Promo { src: s, local });
        }
    }
    // 作者可控的是"条数"；真实条目最多 7 张，24 条已经足够展示。
    out.truncate(MAX_PROMO_ITEMS);
    out
}

/// 本地宣传图：只接受壁纸目录内的相对路径，并 canonicalize 防止
/// `../` 或符号链接把读取引到目录外。找不到/越界都返回 `None`。
fn local_promo_path(dir: &Path, s: &str) -> Option<PathBuf> {
    let rel = Path::new(s);
    if rel.is_absolute() {
        return None;
    }
    let p = dir.join(rel);
    let dir = dir.canonicalize().ok()?;
    let p_canon = p.canonicalize().ok()?;
    p_canon.starts_with(&dir).then_some(p)
}

/// 引用串的清洗：去空白、去包裹引号、去 JSON 转义残留的反斜杠。
fn normalize_ref(raw: &str) -> String {
    raw.trim()
        .trim_matches('"')
        .trim_matches('\'')
        .trim_end_matches('\\')
        .trim()
        .to_string()
}

/// 是不是可下载的外链：**只认 https://**。
/// `http://` 会被当成普通本地引用（找不到就丢掉），协议相对的 `//host` 也同理；
/// 这样既不会明文拉图，也不会把 `//` 误当成本地路径去读。
pub fn is_remote_ref(s: &str) -> bool {
    s.trim().to_ascii_lowercase().starts_with("https://")
}

/// 从一段文本里抽出所有图片引用（纯函数，好单测）。
///
/// 认三种写法：
///
/// * HTML：`<img src="…">` / `<img src='…'>`（属性顺序不限、大小写不限）
///
/// * BBCode：`[img]…[/img]`
///
/// * BBCode 带参：`[img=…]`
pub fn img_refs(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let lower = text.to_ascii_lowercase();

    // ── HTML `<img …>` ──
    let mut i = 0usize;
    while let Some(rel) = lower[i..].find("<img") {
        if out.len() >= MAX_REFS_PER_TEXT {
            break;
        }
        let start = i + rel;
        let end = lower[start..]
            .find('>')
            .map(|e| start + e)
            .unwrap_or(text.len());
        if let Some(v) = attr(&text[start..end], "src") {
            out.push(v);
        }
        i = end.saturating_add(1).max(start + 4);
        if i >= text.len() {
            break;
        }
    }

    // ── BBCode `[img]…[/img]` / `[img=…]` ──
    let mut j = 0usize;
    while let Some(rel) = lower[j..].find("[img") {
        if out.len() >= MAX_REFS_PER_TEXT {
            break;
        }
        let start = j + rel;
        let after = start + 4;
        if after >= text.len() {
            break;
        }
        if lower.as_bytes()[after] == b'=' {
            let close = lower[after..]
                .find(']')
                .map(|c| after + c)
                .unwrap_or(text.len());
            out.push(text[after + 1..close].to_string());
            j = close.saturating_add(1);
        } else if lower.as_bytes()[after] == b']' {
            let body = after + 1;
            let close = lower[body..]
                .find("[/img]")
                .map(|c| body + c)
                .unwrap_or(text.len());
            out.push(text[body..close].to_string());
            j = close.saturating_add(1);
        } else {
            // `[image]` 之类：跳过这个 `[img` 继续找
            j = after;
        }
        if j >= text.len() {
            break;
        }
    }

    out
}

/// 在一个 HTML 标签里取属性值（`name="v"` / `name='v'` / `name=v`，`=` 两边可有空格）。
fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let bytes = tag.as_bytes();
    let mut i = 0usize;
    while let Some(rel) = lower[i..].find(name) {
        let pos = i + rel;
        let after = pos + name.len();
        let boundary_before = pos == 0 || bytes[pos - 1].is_ascii_whitespace();
        let rest = match tag.get(after..) {
            Some(r) => r.trim_start(),
            None => return None,
        };
        if boundary_before {
            if let Some(v) = rest.strip_prefix('=') {
                let v = v.trim_start();
                let value = if let Some(s) = v.strip_prefix('"') {
                    s.split('"').next().unwrap_or("")
                } else if let Some(s) = v.strip_prefix('\'') {
                    s.split('\'').next().unwrap_or("")
                } else {
                    v.split(|c: char| c.is_whitespace() || c == '>' || c == '/')
                        .next()
                        .unwrap_or("")
                };
                return Some(value.to_string());
            }
        }
        i = after;
        if i >= tag.len() {
            break;
        }
    }
    None
}

// ── 外链下载 + 磁盘缓存 ────────────────────────────────────────────────

fn cache_dir() -> PathBuf {
    let base = match std::env::var("XDG_CACHE_HOME") {
        Ok(d) if !d.is_empty() => PathBuf::from(d),
        _ => PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into())).join(".cache"),
    };
    base.join("wallpaper-hub").join("promo")
}

/// URL → 缓存文件名（FNV-1a 64 位十六进制；纯函数，可单测）。
pub fn cache_file(url: &str) -> PathBuf {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in url.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    cache_dir().join(format!("{h:016x}"))
}

/// 缓存里有没有（有就直接用，不打网络）。
pub fn cached(url: &str) -> Option<Vec<u8>> {
    crate::io_limits::read_limited(&cache_file(url), MAX_BYTES).filter(|b| !b.is_empty())
}

/// 从 `https://` URL 里取主机名（去掉 userinfo、端口、IPv6 方括号）。
fn https_host(url: &str) -> Option<&str> {
    let scheme = url.get(..8)?;
    if !scheme.eq_ignore_ascii_case("https://") {
        return None;
    }
    let rest = &url[8..];
    let authority = rest.split(['/', '?', '#']).next()?;
    // userinfo 可以带 `@`，主机在最后一个 `@` 之后。
    let hostport = authority.rsplit('@').next()?;
    if hostport.is_empty() {
        return None;
    }
    if let Some(inner) = hostport.strip_prefix('[') {
        let end = inner.find(']')?;
        let tail = &inner[end + 1..];
        if !tail.is_empty() && !tail.starts_with(':') {
            return None;
        }
        Some(&inner[..end])
    } else {
        let host = hostport.split(':').next()?;
        (!host.is_empty()).then_some(host)
    }
}

/// 明显属于本机/内网的域名后缀。
fn host_is_forbidden(host: &str) -> bool {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    h.is_empty()
        || h == "localhost"
        || h.ends_with(".localhost")
        || h.ends_with(".local")
        || h.ends_with(".internal")
        || h.ends_with(".lan")
        || h.ends_with(".home.arpa")
}

/// 公网 IPv4 判定：排除私网、回环、链路本地、CGNAT、保留/基准/文档段。
fn ipv4_is_public(v4: Ipv4Addr) -> bool {
    let o = v4.octets();
    !(v4.is_private()
        || v4.is_loopback()
        || v4.is_link_local()
        || v4.is_broadcast()
        || v4.is_documentation()
        || v4.is_unspecified()
        || v4.is_multicast()
        || o[0] == 0
        || (o[0] == 100 && (o[1] & 0xc0) == 64) // 100.64.0.0/10 CGNAT
        || (o[0] == 192 && o[1] == 0 && o[2] == 0) // 192.0.0.0/24
        || (o[0] == 192 && o[1] == 88 && o[2] == 99) // 192.88.99.0/24
        || (o[0] == 198 && (o[1] & 0xfe) == 18) // 198.18.0.0/15
        || o[0] >= 240) // 240.0.0.0/4（含 255.255.255.255）
}

/// 公网 IP 判定（IPv4 映射/6to4 也检查内嵌的 IPv4）。
fn ip_is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => ipv4_is_public(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return ipv4_is_public(v4);
            }
            let seg = v6.segments();
            if seg[0] == 0x2002 {
                let v4 = Ipv4Addr::new(
                    (seg[1] >> 8) as u8,
                    seg[1] as u8,
                    (seg[2] >> 8) as u8,
                    seg[2] as u8,
                );
                if !ipv4_is_public(v4) {
                    return false;
                }
            }
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || seg[..6].iter().all(|&s| s == 0) // ::/96（含已废弃的 IPv4-compatible）
                || (seg[0] & 0xfe00) == 0xfc00 // fc00::/7
                || (seg[0] & 0xffc0) == 0xfe80 // fe80::/10
                || (seg[0] == 0x2001 && seg[1] == 0x0db8)) // 2001:db8::/32
        }
    }
}

/// URL 的语法层检查：只允许 https，拒绝本机域名和私网 IP 字面量。
/// 返回主机名（供后续 DNS 检查）。
fn host_syntax_allowed(url: &str) -> Option<&str> {
    // 原始反斜杠/空白/控制字符在不同 URL 解析器里语义可能不同，直接拒绝。
    if url
        .bytes()
        .any(|b| b == b'\\' || b == b' ' || b.is_ascii_control())
    {
        return None;
    }
    let host = https_host(url)?.trim_end_matches('.');
    if host_is_forbidden(host) {
        return None;
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        if !ip_is_public(ip) {
            return None;
        }
    }
    Some(host)
}

/// 解析域名，要求**所有**地址都是公网；解析失败也拒绝。
/// 注意：这不能完全防 DNS rebinding（ureq 会再解析一次），但能挡住
/// 直接写内网 IP、`localhost`、以及解析到内网的域名。
fn host_resolves_public(host: &str) -> bool {
    let Ok(addrs) = (host, 443u16).to_socket_addrs() else {
        return false;
    };
    let mut any = false;
    for a in addrs {
        any = true;
        if !ip_is_public(a.ip()) {
            return false;
        }
    }
    any
}

/// 完整外链策略：https + 非本机/内网 + 解析结果全为公网。
/// 生产路径在 `fetch_remote` 里拆成两步（缓存命中不做 DNS）；本函数供测试/诊断用。
#[cfg(test)]
fn remote_url_allowed(url: &str) -> bool {
    let Some(host) = host_syntax_allowed(url) else {
        return false;
    };
    host_resolves_public(host)
}

/// 清理宣传图磁盘缓存：先删陈旧的 `.part`，再按 mtime 从旧到新删到
/// 条目/字节上限以内。
fn housekeeping_at(dir: &Path, max_files: usize, max_bytes: u64) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let now = SystemTime::now();
    let mut files: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    let mut total = 0u64;
    for e in rd.flatten() {
        let Ok(md) = e.metadata() else { continue };
        if !md.is_file() {
            continue;
        }
        let path = e.path();
        let modified = md.modified().unwrap_or(UNIX_EPOCH);
        let is_part = path.extension().and_then(|x| x.to_str()) == Some("part");
        if is_part {
            if now.duration_since(modified).unwrap_or_default() > PART_STALE {
                let _ = std::fs::remove_file(&path);
            }
            continue;
        }
        total = total.saturating_add(md.len());
        files.push((modified, md.len(), path));
    }
    if files.len() <= max_files && total <= max_bytes {
        return;
    }
    files.sort_by_key(|(modified, _, _)| *modified);
    let mut count = files.len();
    for (_, size, path) in files {
        if count <= max_files && total <= max_bytes {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            count -= 1;
            total = total.saturating_sub(size);
        }
    }
}

fn housekeeping() {
    housekeeping_at(&cache_dir(), CACHE_MAX_FILES, CACHE_MAX_BYTES);
}

fn agent() -> &'static ureq::Agent {
    static A: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    A.get_or_init(|| {
        ureq::Agent::new_with_config(
            ureq::Agent::config_builder()
                .user_agent(UA)
                // 外链只允许 https；不允许跳转（否则 https 的公开图可以 302 到
                // http://127.0.0.1 反而绕过下面的私网检查）。
                .https_only(true)
                .max_redirects(0)
                .timeout_connect(Some(Duration::from_secs(8)))
                .timeout_recv_response(Some(Duration::from_secs(10)))
                .timeout_recv_body(Some(Duration::from_secs(20)))
                .timeout_global(Some(Duration::from_secs(30)))
                .max_idle_connections(2)
                .max_idle_connections_per_host(2)
                .build(),
        )
    })
}

/// 拿一张外链图：**先看缓存**，没有才下；下到就写缓存（临时文件 + rename，中途被杀不会留半截）。
/// 失败返回 `None`，调用方跳过这一张即可。
///
/// 安全边界：
/// - 只接受 `https://`，且主机不能是本机/内网/解析到内网；
/// - ureq 配置了 `https_only` 且不跟随跳转，避免 302 到私网；
/// - 每张最多 8MB / 30 秒；缓存有总条目/总字节上限。
pub fn fetch_remote(url: &str) -> Option<Vec<u8>> {
    // 进程内第一次拉图时顺手清一次旧缓存（后台线程，不阻塞 UI）。
    static HK: Once = Once::new();
    HK.call_once(housekeeping);

    let Some(host) = host_syntax_allowed(url) else {
        eprintln!("[promo] 拒绝不安全的外链 {url}");
        return None;
    };
    if let Some(b) = cached(url) {
        return Some(b);
    }
    // 只有真的要联网时才做 DNS 检查（缓存命中不需要再解析）。
    if !host_resolves_public(host) {
        eprintln!("[promo] 拒绝解析到非公网地址的外链 {url}");
        return None;
    }
    let bytes = match agent().get(url).call() {
        Ok(mut resp) => match resp.body_mut().with_config().limit(MAX_BYTES).read_to_vec() {
            Ok(b) if !b.is_empty() => b,
            Ok(_) => return None,
            Err(e) => {
                eprintln!("[promo] 读响应体失败 {url}: {e}");
                return None;
            }
        },
        Err(e) => {
            eprintln!("[promo] 下载失败 {url}: {e}");
            return None;
        }
    };
    let path = cache_file(url);
    if let Some(dir) = path.parent()
        && std::fs::create_dir_all(dir).is_ok()
    {
        let tmp = path.with_extension("part");
        if std::fs::write(&tmp, &bytes).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
            housekeeping();
        }
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 麻匪 礼服斯卡蒂（2887537617）真实 project.json 的片段。
    const MAFEI: &str = r#"{
        "title": "麻匪 礼服斯卡蒂",
        "type": "scene",
        "preview": "preview.gif",
        "description": "动态壁纸制作\n哔哩哔哩：Hope麻匪",
        "general": { "properties": {
            "gexing": { "index": 6, "text": "<br/><br><a href=''><img src=\"https://i.ibb.co/nNdQ1qyJ/image.gif\" width=\"100%\"></a><br><br><br>", "type": "text", "value": false },
            "logo": { "index": 2, "text": "<center> <a href='https://space.bilibili.com/111174060/'>  <img src=\"https://i.ibb.co/6hsBG5h/image.gif\" width=\"100%\" /> </a> </center>", "type": "text" },
            "newproperty": { "index": 7, "text": "右腿丝袜", "type": "bool", "value": false },
            "speed": { "index": 9, "text": "速度", "type": "slider", "value": 1 }
        } }
    }"#;

    #[test]
    fn finds_img_tags_and_bbcode() {
        assert_eq!(
            img_refs("<img src=\"https://a/b.png\" width=\"100%\">"),
            vec!["https://a/b.png".to_string()]
        );
        assert_eq!(
            img_refs("<img width='4' SRC='https://a/c.gif' />"),
            vec!["https://a/c.gif".to_string()]
        );
        assert_eq!(
            img_refs("看这个 [img]https://a/d.png[/img] 还有 [img=https://a/e.png]"),
            vec!["https://a/d.png".to_string(), "https://a/e.png".to_string()]
        );
    }

    #[test]
    fn img_refs_survives_junk_and_empty() {
        assert!(img_refs("").is_empty());
        assert!(img_refs("没有任何图片").is_empty());
        assert!(img_refs("[image]not-a-tag[/image]").is_empty());
        assert!(img_refs("<img class=\"x\">").is_empty(), "没有 src 就不算");
    }

    /// 真实条目：7 张里有 2 张在这段片段里，且**不按名字特判** —— 换个属性名一样能抓到。
    #[test]
    fn extracts_remote_promo_from_real_mafei_project() {
        let dir = Path::new("/nonexistent");
        let got = extract(MAFEI, dir);
        assert_eq!(got.len(), 2, "{got:?}");
        assert_eq!(got[0].src, "https://i.ibb.co/nNdQ1qyJ/image.gif");
        assert_eq!(got[1].src, "https://i.ibb.co/6hsBG5h/image.gif");
        assert!(got.iter().all(|p| p.is_remote()));
        // 「preview」字段是封面，不该混进来
        assert!(!got.iter().any(|p| p.src.contains("preview.gif")));
    }

    /// 本地相对路径直接落到盘上；找不到的引用丢掉。
    #[test]
    fn resolves_local_refs_against_the_wallpaper_dir() {
        let dir = std::env::temp_dir().join(format!("wh-promo-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("banner.png"), b"\x89PNG").unwrap();
        let json = r#"{"general":{"properties":{
            "a":{"type":"text","text":"<img src=\"banner.png\">"},
            "b":{"type":"text","text":"<img src=\"missing.png\">"}
        }}}"#;
        let got = extract(json, &dir);
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(got[0].local.as_deref(), Some(dir.join("banner.png").as_path()));
        assert!(!got[0].is_remote());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 同一张图在多个属性里出现 ⇒ 只留一份（顺序按首次出现）。
    #[test]
    fn dedupes_repeated_refs() {
        let json = r#"{"general":{"properties":{
            "a":{"type":"text","text":"<img src=\"https://x/1.png\">"},
            "b":{"type":"text","text":"[img]https://x/1.png[/img]"},
            "c":{"type":"text","text":"<img src=\"https://x/2.png\">"}
        }}}"#;
        let got = extract(json, Path::new("/nonexistent"));
        assert_eq!(
            got.iter().map(|p| p.src.as_str()).collect::<Vec<_>>(),
            vec!["https://x/1.png", "https://x/2.png"]
        );
    }

    /// 描述里的宣传图也算（实测 3299815325 就是这种）。
    #[test]
    fn picks_up_description_images() {
        let json = r#"{"description":"[img] https://i.kym-cdn.com/photos/images/x.gif [/img] 标题", "general":{"properties":{}}}"#;
        let got = extract(json, Path::new("/nonexistent"));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].src, "https://i.kym-cdn.com/photos/images/x.gif");
    }

    #[test]
    fn cache_file_is_stable_and_url_specific() {
        let a = cache_file("https://i.ibb.co/6hsBG5h/image.gif");
        let b = cache_file("https://i.ibb.co/6hsBG5h/image.gif");
        let c = cache_file("https://i.ibb.co/nNdQ1qyJ/image.gif");
        assert_eq!(a, b, "同一个 URL 永远同一个缓存文件");
        assert_ne!(a, c, "不同 URL 不能撞同一个缓存文件");
        assert_eq!(a.file_name().unwrap().to_string_lossy().len(), 16, "哈希部分 16 位十六进制");
    }

    #[test]
    fn recognizes_remote_forms() {
        assert!(is_remote_ref("https://a/b.png"));
        assert!(is_remote_ref("HTTPS://A/B.PNG"));
        assert!(!is_remote_ref("HTTP://A/B.PNG"), "明文 http 不再算外链");
        assert!(!is_remote_ref("//cdn.example/x.gif"), "协议相对地址不再算外链");
        assert!(!is_remote_ref("http://a/b.png"));
        assert!(!is_remote_ref("preview/banner.png"));
        assert!(!is_remote_ref("/home/user/x.jpg"));
    }

    /// 外链策略：https + 非本机/内网 + 解析结果全为公网。
    #[test]
    fn remote_urls_are_https_only_and_not_private() {
        assert!(remote_url_allowed("https://8.8.8.8/x.png"));
        assert!(!remote_url_allowed("http://8.8.8.8/x.png"));
        assert!(!remote_url_allowed("//8.8.8.8/x.png"));
        for bad in [
            "https://127.0.0.1/x",
            "https://127.0.0.1:8080/x",
            "https://[::1]/x",
            "https://10.0.0.5/x",
            "https://172.16.0.1/x",
            "https://192.168.1.1/x",
            "https://169.254.169.254/latest/meta-data",
            "https://100.64.0.1/x",
            "https://192.0.0.1/x",
            "https://198.18.0.1/x",
            "https://240.0.0.1/x",
            "https://localhost/x",
            "https://foo.local/x",
            "https://evil.com@127.0.0.1/x",
            "https://[::ffff:127.0.0.1]/x",
            "https://[2002:7f00:1::]/x",
            // 解析器差异：反斜杠一律拒绝
            "https://public.example\\@127.0.0.1/x",
            "https://127.0.0.1\\@public.example/x",
        ] {
            assert!(!remote_url_allowed(bad), "必须拒绝：{bad}");
        }
    }

    /// 作者可控的是条数：超过上限只保留前 N 条。
    #[test]
    fn extract_caps_promo_count() {
        let mut text = String::new();
        for i in 0..30 {
            text.push_str(&format!("<img src=\"https://x/{i}.png\">"));
        }
        let json = serde_json::json!({
            "general": {"properties": {"a": {"type": "text", "text": text}}}
        })
        .to_string();
        let got = extract(&json, Path::new("/nonexistent"));
        assert_eq!(got.len(), MAX_PROMO_ITEMS);
        assert_eq!(got[0].src, "https://x/0.png");
    }

    /// 本地宣传图不能借 `../` 或绝对路径读到壁纸目录外。
    #[test]
    fn local_promo_paths_stay_inside_the_wallpaper_dir() {
        let base = std::env::temp_dir().join(format!(
            "wh-promo-scope-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let item = base.join("item");
        std::fs::create_dir_all(item.join("sub")).unwrap();
        std::fs::write(item.join("banner.png"), b"\x89PNG").unwrap();
        std::fs::write(base.join("outside.png"), b"\x89PNG").unwrap();
        let json = r#"{"general":{"properties":{"a":{"type":"text","text":"<img src=\"banner.png\"><img src=\"../outside.png\"><img src=\"/etc/passwd\"><img src=\"sub/../banner.png\">"}}}}"#;
        let got = extract(json, &item);
        assert_eq!(got.len(), 2, "{got:?}");
        let want = item.join("banner.png").canonicalize().unwrap();
        for p in &got {
            let got_path = p.local.as_ref().expect("都应该是本地图");
            assert_eq!(got_path.canonicalize().unwrap(), want);
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    /// 缓存 housekeeping：先删陈旧 `.part`，再按 mtime 删到条目/字节上限以内。
    #[test]
    fn promo_cache_housekeeping_prunes_oldest_and_stale_parts() {
        let dir = std::env::temp_dir().join(format!(
            "wh-promo-cache-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mk = |name: &str, bytes: &[u8], secs: u64| {
            let p = dir.join(name);
            std::fs::write(&p, bytes).unwrap();
            std::fs::File::options()
                .write(true)
                .open(&p)
                .unwrap()
                .set_modified(UNIX_EPOCH + Duration::from_secs(secs))
                .unwrap();
            p
        };
        let a = mk("a", &[0u8; 10], 100);
        let b = mk("b", &[0u8; 10], 200);
        let c = mk("c", &[0u8; 10], 300);
        housekeeping_at(&dir, 2, 1000);
        assert!(!a.exists(), "最旧的 a 应被删");
        assert!(b.exists() && c.exists());

        // 陈旧的 .part 要清，新的保留（即使总条目没超限）。
        let stale = mk("old.part", b"x", 100);
        let fresh = mk(
            "new.part",
            b"x",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs(),
        );
        housekeeping_at(&dir, 256, 1024 * 1024);
        assert!(!stale.exists(), "超过 1 小时的 .part 应被清");
        assert!(fresh.exists(), "刚写的 .part 不能清");

        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod real_data_tests {
    use super::*;

    /// 拿本机真实工坊内容跑一遍（**没装那条就跳过**）：确认「麻匪 礼服斯卡蒂」的
    /// 宣传图能被抽出来、且都是外链。
    #[test]
    fn real_workshop_project_yields_remote_promo_when_present() {
        // 本地库根目录里按 id 找（默认 `~/Templates`）
        let dir = crate::wp::library::resolve_id("2887537617").unwrap_or_default();
        let Ok(js) = std::fs::read_to_string(dir.join("project.json")) else {
            eprintln!("跳过：本机没有 2887537617 的 project.json");
            return;
        };
        let got = extract(&js, &dir);
        assert!(!got.is_empty(), "真实条目里应该能抽到宣传图");
        assert!(
            got.iter().all(|p| p.is_remote()),
            "这条的宣传图都是外链：{got:?}"
        );
        // 同一张图在多个属性里出现 ⇒ 只留一份（这条实测 7 处引用、去重后 6 张）
        let mut srcs: Vec<&str> = got.iter().map(|p| p.src.as_str()).collect();
        let n = srcs.len();
        srcs.sort_unstable();
        srcs.dedup();
        assert_eq!(srcs.len(), n, "不该有重复引用");
    }
}
