// SPDX-License-Identifier: GPL-3.0-only

use cosmic::cosmic_config::{self, CosmicConfigEntry, cosmic_config_derive::CosmicConfigEntry};
use std::collections::BTreeMap;

/// 画面色彩的**中性值**（= 不做任何处理，走原来那条 shader ⇒ 零开销）。
/// 空串 / 坏值 / 没有记录的壁纸一律按它算。
pub const COLOR_IDENTITY: &str = "1,1,1,0,0,1";

#[derive(Debug, Clone, CosmicConfigEntry, Eq, PartialEq)]
#[version = 1]
pub struct Config {
    demo: String,
    /// 性能档位：`powersave` / `balanced` / `quality`
    /// （空字符串 = 还没设过 ⇒ 按 `balanced` 处理；`custom` = 逐项被改过）
    pub perf_preset: String,
    /// 下面**三项**是"高级"里的逐项值；档位只是给它们一组预设
    /// （内核侧是纯机制、无状态 ⇒ 界面发什么它就执行什么）。
    ///
    /// 帧率**不在这三项档位里**：档位只管渲染尺寸/特效/睡眠。
    /// 帧率的模型是「逐壁纸文件 > 全局默认」，见下面的 [`Config::default_fps`]。
    /// 旧的全局 `fps` 键（`…/cosmic/…/v1/fps`）不再读写 —— 本轮用新键 `default_fps`，
    /// 免得老值悄悄复活成用户没选过的默认。
    pub render_scale: String,
    /// `all` / `none`
    pub effects: String,
    /// `never` / `fullscreen` / `maximized`
    pub sleep_mode: String,
    /// **全局默认帧率**（15–60，默认 25）。
    ///
    /// 这是"没有单独配置的壁纸"用的值。某条壁纸自己的 `.wallpaper-hub.json`
    /// 里有 `fps` 时**壁纸文件优先**；文件不存在时用这里，且**不会**自动写盘
    /// （只有用户在壁纸属性里亲手改过一次才会创建那个文件）。
    pub default_fps: u64,
    /// 后端选择：`true` = 自研内核（we-native），`false` = waywallen。
    ///
    /// 必须持久化：默认值 `false`（waywallen）意味着"每次开界面都回 waywallen"——
    /// 而 waywallen 的 daemon 重启后不会自动起来（瞬态服务）⇒ 用户会看到"未连接 + 列表空"，
    /// 哪怕自研内核好好地在跑。用户选过一次就该记住。
    pub backend_native: bool,
    /// 取景模式（scene 壁纸的画布比例 ≠ 屏幕比例时怎么放）：
    /// `cover`（默认，铺满裁边）/ `stretch`（拉伸）/ `center`（1:1 居中）/ `contain`（整张留黑）。
    /// 跟 fps/scale/effects/sleep 那四项**无关** —— 那四项是性能，这个是几何。
    pub fit_mode: String,
    /// 画面色彩调整：`"亮度,对比度,饱和度,色相,色温,伽马"`（六个浮点的字符串）。
    /// 单位值 `1,1,1,0,0,1`（= 不做任何处理，走原来那条 shader ⇒ 零开销）。
    ///
    /// ⚠ 2026-10-12 起它只是**旧的全局值**：真正生效的是 [`Config::color_by_id`]
    /// （按壁纸 id 分槽）。这里保留是为了**兼容与迁移** —— 分槽表里没有某条壁纸时，
    /// 用这个值当它的默认（老用户之前调过的全局色彩不会丢）。
    pub color: String,
    /// **按壁纸 id 分槽的画面色彩**：id → `"亮度,对比度,饱和度,色相,色温,伽马"`。
    ///
    /// 切到哪条壁纸就下发它自己那一份；切回来时恢复（用户要求「色彩调整不要全局生效，
    /// 而是针对那一个壁纸」）。某条没记录时退回 [`Config::color`]，再没有就是
    /// [`COLOR_IDENTITY`]。存的是**中性值**时不写进表（等于没有覆盖）。
    pub color_by_id: BTreeMap<String, String>,
    /// 详情面板是否显示作者嵌在工程文件里的**宣传图**（`general.properties[*].text` /
    /// `description` 里嵌的图片引用，见 `promo` 模块）。
    ///
    /// **默认 `true` = 显示**（用户 2026-10-12 拍板「放回来吧，别去除了。或者默认展示」）。
    /// 那批图是作者写死的外链（实测全是 `i.ibb.co`），显示意味着本程序主动对外发起请求，
    /// 所以**保留开关**：关掉后既不显示、也不发任何请求（缓存仍在
    /// `~/.cache/wallpaper-hub/promo/`，按 URL 哈希）。
    pub show_promo: bool,
    /// 连上内核时是否允许**自动推进「上次应用」**那条壁纸。
    ///
    /// ⚠ 它**永远不换掉内核正在播的那条** —— 内核是它那一层壁纸的权威（内核自己也做
    /// 启动恢复）。只有内核**空闲**（没内容 / 没在播）时才会把"上次应用"补上。
    /// 默认 `true` = "内核空闲时补一条（不乱换）"；要**彻底关掉**这种自动同步：
    /// `--no-auto-apply` / `WPHUB_NO_AUTO_APPLY=1`（只影响本次会话），
    /// 或把这一项写成 `false`（持久）。判据是纯函数 `app::decide_auto_apply`。
    pub auto_apply_last: bool,
    /// **本地壁纸库根目录**（一行一个路径；`~` 会展开）。空表 = 用默认值 `~/Templates`。
    /// 这些目录下每个子目录各算一条壁纸（`<root>/<id>/` 或 `<root>/<任意名>/`）。
    /// 有效的根目录还会**连同可选的 Steam 工坊目录**一起写进
    /// `~/.local/share/wallpaper-hub/library_dirs`，常驻内核读那一份 ⇒ 这里改完，
    /// 内核不用重启也能按 id 找到新位置。环境变量 `WPHUB_LIBRARY_DIRS` 会整体覆盖本项。
    pub library_dirs: Vec<String>,
    /// **工坊页筛选里"与默认值不同"的那些项**（一行一个 `组键:标签=1|0`，1 = 勾选；
    /// 例：`type:Application=1`、`tags:Anime=0`、`only:approved=1`）。空表 = WE 默认筛选。
    ///
    /// 为什么只写差异：默认值本身就有"默认不勾"的项（Application / Questionable /
    /// Mature / Unspecified）—— 全量存"勾选表"表达不了"把默认不勾的勾上"，全量存"未勾表"
    /// 又表达不了反向那一半；差异表两边都能表达，而且将来改默认值时老配置自然跟着走。
    /// 标签**只能**来自 [`crate::wp::workshop::GROUPS`]（Steam 标签原文）；
    /// 读的时候会丢掉不认识的组/标签（`workshop::Filter::from_lines`），
    /// 所以标签表以后增删都不会让这里变成"发了却永远筛不到东西"的脏数据。
    /// 用户要求"重启/切页后筛选状态保留" ⇒ 每次防抖放行时写回。
    pub workshop_filter_state: Vec<String>,
    /// 工坊页筛选的**折叠态**：`键 = 是否展开`（`panel` = 整个「筛选」区，其余是组键）。
    /// 写法与筛选值一致（`key=1|0` 一行一条），**只存与默认值不同的键** ⇒
    /// 用户亲手折过的重启后仍然折着，没动过的跟着默认（现在全是展开，见 `Group::expanded`）。
    pub workshop_fold: Vec<String>,
}

/// 手写 `Default`（**不能**再 derive）：`show_promo` 的默认值要是 `true`
/// （宣传图默认展示），而 derive 出来的 bool 默认是 `false`。
/// `CosmicConfigEntry` 的 `get_entry` 内部就是 `Self::default()` 打底，
/// 所以磁盘上没有这个键时拿到的就是这里的值。
impl Default for Config {
    fn default() -> Self {
        Self {
            demo: String::new(),
            perf_preset: String::new(),
            render_scale: String::new(),
            effects: String::new(),
            sleep_mode: String::new(),
            default_fps: FPS_DEFAULT,
            backend_native: false,
            fit_mode: String::new(),
            color: String::new(),
            color_by_id: BTreeMap::new(),
            show_promo: true,
            // 默认"不乱换"：允许在内核**空闲**时补上"上次应用"，但绝不换掉内核正在播的那条。
            auto_apply_last: true,
            // 空表 = 默认根目录 `~/Templates`（见 `wp::library::default_roots`）。
            library_dirs: Vec::new(),
            // 工坊筛选默认不筛；「筛选」区与各组**默认全部展开**（旧版这里默认收起，
            // 一进工坊页只剩「仅显示」一行 —— 用户 2026-10-22 明确要求默认展开）。
            workshop_filter_state: Vec::new(),
            workshop_fold: Vec::new(),
        }
    }
}

/// 某条壁纸应该用的色彩串：分槽表里存过就用它；没存过退回**旧的全局** `color`
/// （迁移兼容 —— 老用户调过的全局色彩当成所有壁纸的默认）；全局也是空串才用中性值。
pub fn color_for_id<'a>(cfg: &'a Config, id: &str) -> &'a str {
    match cfg.color_by_id.get(id) {
        Some(s) if !s.is_empty() => s.as_str(),
        _ if !cfg.color.is_empty() => cfg.color.as_str(),
        _ => COLOR_IDENTITY,
    }
}

/// 没有具体壁纸时用的色彩（新增壁纸前的"全局"档，就是旧的 `color` 字段）。
pub fn color_default(cfg: &Config) -> &str {
    if cfg.color.is_empty() {
        COLOR_IDENTITY
    } else {
        cfg.color.as_str()
    }
}

/// 三档预设：低配调低、高配调高（用户选的形状）。**只管三项**（渲染尺寸/特效/睡眠）：
/// 帧率从 2026-10-14 起是**逐场景**的，不再由档位统一钉死
/// （旧档位把 fps 一起改 ⇒ 每次应用都覆盖掉场景自己的选择，那正是"跟手慢"的病根）。
pub const PRESET_POWERSAVE: (&str, &str, &str, &str) = ("powersave", "logical", "none", "maximized");
pub const PRESET_BALANCED: (&str, &str, &str, &str) = ("balanced", "physical", "all", "fullscreen");
pub const PRESET_QUALITY: (&str, &str, &str, &str) = ("quality", "physical", "all", "never");

/// 三档全表，顺序就是界面上的顺序。
pub const PRESETS: [(&str, &str, &str, &str); 3] = [PRESET_POWERSAVE, PRESET_BALANCED, PRESET_QUALITY];

/// 档位名 → 界面上的标签。`custom` 不是真档位：表示四项被改成了"不属于任何一档"的组合。
pub fn preset_label(name: &str) -> String {
    match name {
        "powersave" => "省电".to_string(),
        "balanced" => "平衡".to_string(),
        "quality" => "画质".to_string(),
        "custom" => "自定义".to_string(),
        other => other.to_string(),
    }
}

/// 按名字取一档（界面点哪一档就走它）。
pub fn preset_by_name(name: &str) -> Option<(&'static str, &'static str, &'static str, &'static str)> {
    PRESETS.iter().copied().find(|(n, ..)| *n == name)
}

/// 这三项正好是哪一档？都不等 ⇒ None（界面显示"自定义"）。
/// 用它反推档位名，而不是记"最后点了哪个按钮" —— 逐项改回一档的值时标签自动跟上。
/// **不含 fps**：帧率逐场景决定，与档位正交（见 [`fps_for_scene`]）。
pub fn preset_for(scale: &str, effects: &str, sleep: &str) -> Option<&'static str> {
    PRESETS
        .iter()
        .find(|(_, s, e, sl)| *s == scale && *e == effects && *sl == sleep)
        .map(|(name, ..)| *name)
}

/// 逐项开关的"下一个值"（循环）。放在这里是为了能单测：
/// 界面按钮只调它，不再自己算一遍 —— 算错了会被测试挡住。
pub fn next_scale(value: &str) -> &'static str {
    if value == "logical" { "physical" } else { "logical" }
}

pub fn next_effects(value: &str) -> &'static str {
    if value == "none" { "all" } else { "none" }
}

pub fn next_sleep(value: &str) -> &'static str {
    match value {
        "never" => "fullscreen",
        "fullscreen" => "maximized",
        _ => "never",
    }
}

/// 把配置折算成"实际要下发给内核"的**三项**（渲染尺寸/特效/睡眠；空值 ⇒ 平衡档的默认）。
///
/// ⚠ **帧率不在这里** —— 它按壁纸单独解析（壁纸文件 → 全局默认）。返回类型就是
/// 这条约束的编译期保证：这里根本没法返回一个 fps。
pub fn effective(cfg: &Config) -> (String, String, String) {
    let d = PRESET_BALANCED;
    let scale = if cfg.render_scale.is_empty() { d.1.to_string() } else { cfg.render_scale.clone() };
    let effects = if cfg.effects.is_empty() { d.2.to_string() } else { cfg.effects.clone() };
    let sleep = if cfg.sleep_mode.is_empty() { d.3.to_string() } else { cfg.sleep_mode.clone() };
    (scale, effects, sleep)
}

/// 帧率范围：**15–60**，默认 **25**。
///
/// 为什么是这三个数（用户 2026-12-04 拍板）：桌面壁纸 25fps 足够顺滑且省电；
/// 15 是"还能看出是动画"的下限；60 是合成器 vsync 的硬顶，再高没有意义。
/// 内核与控制面都按这一组常量夹取 —— 任何越界值都会被**夹紧并写日志**，绝不静默吞掉。
pub const FPS_MIN: u64 = 15;
pub const FPS_MAX: u64 = 60;
pub const FPS_DEFAULT: u64 = 25;

/// 把任意输入夹到 15..=60（唯一的夹取函数：界面、配置、下发、内核各层都用它）。
pub fn clamp_fps(fps: u64) -> u64 {
    fps.clamp(FPS_MIN, FPS_MAX)
}

/// 帧率步进（界面 ± 按钮用 5；滑杆自身步进 1）。
pub fn step_fps(fps: u64, step: i64) -> u64 {
    let v = if step >= 0 {
        fps.saturating_add(step as u64)
    } else {
        fps.saturating_sub(step.unsigned_abs())
    };
    clamp_fps(v)
}

/// 一条壁纸的帧率是**谁定的**（日志/界面必须如实写"来源"）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FpsSource {
    /// 壁纸目录里的 `.wallpaper-hub.json` 有 `fps`
    WallpaperFile,
    /// 壁纸没有自己的配置 ⇒ 用设置页的全局默认
    GlobalDefault,
}

impl FpsSource {
    pub fn label(self) -> &'static str {
        match self {
            FpsSource::WallpaperFile => "壁纸配置",
            FpsSource::GlobalDefault => "全局默认",
        }
    }
}

/// 界面/日志那句话：说清这个数来自壁纸自己的文件，还是设置页的全局默认。
pub fn fps_label(fps: u64, src: FpsSource) -> String {
    match src {
        FpsSource::WallpaperFile => format!("{fps} fps（本壁纸单独设置）"),
        FpsSource::GlobalDefault => format!("{fps} fps（跟随全局默认）"),
    }
}

// ── 创意工坊「发现页」的加载性能参数 ────────────────────────────────────────
//
// 这些不是"用户偏好"，是**机制**参数：发现页唯一的耗时来源是 Steam 的公开接口和它的图片 CDN，
// 所以数值由实测决定（实测记录见 `wp/workshop.rs` 的模块注释）。集中放这里是为了：
// 一处可见、可单测、改一个数就能试。
//
// 实测（2026-10-12，本机家宽，30 条/页）：搜索页 1.75s、30 条详情一次请求 1.9s、
// 缩略图单张串行 1~4s（CDN 建连占大头，波动很大）⇒ 24 张串行 = 26~95s，这就是"首次加载要等一两分钟"的来源。

/// 缩略图并发下载数。实测 24 张：并发 12 → **2.65s**，并发 8 → 5.28s，并发 16 → 7.29s（CDN 侧开始限速）。
/// 上限也是资源上限：每个下载最多占 1 个 socket（≈1 个 fd）+ 一张图的内存（实测 0.6 MB/张）。
pub const WS_THUMB_CONCURRENCY: usize = 12;
/// 详情接口每次请求带多少个 id（Steam 单请求最多 100；30 个 id 一次请求 1.9s）。
pub const WS_DETAILS_BATCH: usize = 30;
/// 详情请求的并发批数（30 条/页通常只有 1 批；60 个 id 的页 = 2 批并行）。
pub const WS_DETAILS_CONCURRENCY: usize = 3;
/// 单页最多抓几个 id（搜索页 HTML 里的顺序，去重后截断）。
pub const WS_MAX_IDS: usize = 60;
/// 建连（含 TLS 握手）超时。
pub const WS_CONNECT_TIMEOUT_MS: u64 = 4_000;
/// 等响应头超时。
pub const WS_HEADER_TIMEOUT_MS: u64 = 6_000;
/// 读响应体超时。
pub const WS_BODY_TIMEOUT_MS: u64 = 8_000;
/// 单次请求的总超时（兜底，防止任何一条卡住整批）。
pub const WS_GLOBAL_TIMEOUT_MS: u64 = 12_000;
/// 每条请求失败后最多重试几次（1 = 最多两次尝试）；4xx 不重试。
pub const WS_MAX_RETRIES: usize = 1;
/// 重试前的退避。
pub const WS_RETRY_BACKOFF_MS: u64 = 400;
/// 三个阶段各自的 wall-clock 预算：超预算后**不再重试**（只把失败跳过并记数），
/// 保证"最坏情况"也有上界，而不是被 30 条各自的超时串起来。
pub const WS_BROWSE_BUDGET_MS: u64 = 15_000;
pub const WS_DETAILS_BUDGET_MS: u64 = 25_000;
pub const WS_THUMBS_BUDGET_MS: u64 = 30_000;
/// 缩略图缓存有效期：preview_url 里带内容哈希 ⇒ 内容不会变，放长（30 天）。
pub const WS_THUMB_TTL_SECS: u64 = 30 * 24 * 3600;
/// 详情缓存有效期：标题/订阅数/描述会变，一天一刷。
pub const WS_DETAILS_TTL_SECS: u64 = 24 * 3600;
/// 搜索页缓存有效期：5 分钟内的重复进入（切页/重开）直接复用，不再打 Steam。
pub const WS_BROWSE_TTL_SECS: u64 = 300;
/// 缓存容量上限（超出按 mtime 删最旧）：约 800 张缩略图（实测 0.6 MB/张 ⇒ 约 480 MB 上限由字节数兜住）。
pub const WS_CACHE_MAX_ENTRIES: usize = 800;
/// 缓存目录总字节上限：超了先删最旧的图。
pub const WS_CACHE_MAX_BYTES: u64 = 256 * 1024 * 1024;
/// 单张缩略图最大字节（异常/被投毒的响应不许吃内存）。
pub const WS_THUMB_MAX_BYTES: u64 = 8 * 1024 * 1024;
/// 筛选变化的防抖窗口（毫秒）：用户连点 / 连续勾选时**只发最后一次**。
///
/// 300ms 是用户明确要求的；比逐次点击即打网络强得多（一次 browse 1.75s，5 次点击
/// 就是 9s + 5 倍 Steam 压力），又不至于让人等半天才看到结果。
pub const WS_FILTER_DEBOUNCE_MS: u64 = 300;

#[cfg(test)]
mod tests {
    use super::*;

    /// 这些数直接决定"发现页第一次进来要等多久"，改错了要么打爆 Steam CDN、要么还是慢。
    #[test]
    fn workshop_limits_stay_in_sane_ranges() {
        assert!(
            (2..=24).contains(&WS_THUMB_CONCURRENCY),
            "并发要够快（>1）又不能把公共 CDN 和本机 fd 打爆：{}",
            WS_THUMB_CONCURRENCY
        );
        assert!(WS_DETAILS_BATCH > 0 && WS_DETAILS_BATCH <= 100, "Steam 单请求 id 上限 100");
        assert!((1..=WS_DETAILS_CONCURRENCY * WS_DETAILS_BATCH).contains(&WS_MAX_IDS));
        // 三级超时必须都设了，而且 global 不小于任何一个单项
        let global = WS_GLOBAL_TIMEOUT_MS;
        assert!(WS_CONNECT_TIMEOUT_MS > 0 && WS_HEADER_TIMEOUT_MS > 0 && WS_BODY_TIMEOUT_MS > 0);
        assert!(
            global >= WS_CONNECT_TIMEOUT_MS && global >= WS_HEADER_TIMEOUT_MS && global >= WS_BODY_TIMEOUT_MS,
            "总超时是兜底，不能比单项小"
        );
        // 缓存过期：图（不变）> 详情（偶尔变）> 搜索页（随时变）
        assert!(WS_THUMB_TTL_SECS > WS_DETAILS_TTL_SECS);
        assert!(WS_DETAILS_TTL_SECS > WS_BROWSE_TTL_SECS);
        assert!(WS_BROWSE_TTL_SECS > 0, "至少得有过期时间，不能永不过期");
        assert!(WS_MAX_RETRIES >= 1, "要求至少能重试一次");
        assert!(WS_THUMB_MAX_BYTES > 0 && WS_CACHE_MAX_BYTES > WS_THUMB_MAX_BYTES);
        // 筛选：一页只发**一条**请求（`excludedtags[]` 一次就能表达组内 OR / 组间 AND，
        // 见 `wp::workshop::Filter::query`），所以只剩防抖窗口这一个可调项。
        // 300ms 是用户明确要的（太小 = 连点仍会各打一次网络）。
        assert_eq!(WS_FILTER_DEBOUNCE_MS, 300, "防抖窗口是用户拍板的 300ms");
    }

    #[test]
    fn empty_config_means_balanced() {
        // 全新安装：什么都没设过 ⇒ 平衡档的**三项**（物理尺寸 / 全部特效 / 全屏睡眠）。
        // ⚠ 帧率不在这里：它逐场景算、默认 60（见下面 scene_fps 的用例）——
        //    返回类型只有三项，这一点是编译期保证的。
        let (scale, effects, sleep) = effective(&Config::default());
        assert_eq!((scale.as_str(), effects.as_str(), sleep.as_str()), ("physical", "all", "fullscreen"));
    }

    #[test]
    fn each_preset_round_trips_by_name() {
        for (name, scale, effects, sleep) in PRESETS {
            let (n, s, e, sl) = preset_by_name(name).expect("表里应有这一档");
            assert_eq!((n, s, e, sl), (name, scale, effects, sleep));
            // 三项正好等于该档时，反推出的档位名就是它
            assert_eq!(preset_for(scale, effects, sleep), Some(name));
        }
    }

    #[test]
    fn presets_are_distinct_and_ordered_low_to_high() {
        // 三档必须互不相同（不然"切档"没意义），且省电档是最省的那组、画质档是最费的那组。
        // **帧率不参与档位**（2026-10-14 起逐场景）：档位只剩这三项。
        let names: Vec<&str> = PRESETS.iter().map(|p| p.0).collect();
        assert_eq!(names, vec!["powersave", "balanced", "quality"]);
        assert_eq!((PRESET_POWERSAVE.1, PRESET_POWERSAVE.2, PRESET_POWERSAVE.3), ("logical", "none", "maximized"));
        assert_eq!((PRESET_QUALITY.1, PRESET_QUALITY.2, PRESET_QUALITY.3), ("physical", "all", "never"));
        assert_ne!(PRESET_POWERSAVE.1, PRESET_BALANCED.1, "省电与平衡要能区分开");
        assert_eq!(preset_by_name("nope"), None);
    }

    #[test]
    fn mixed_values_are_not_any_preset() {
        // 平衡档但把尺寸改成逻辑 ⇒ 不再等于任何一档 ⇒ 界面显示"自定义"
        assert_eq!(preset_for("logical", "all", "fullscreen"), None);
        // 省电档但把睡眠改成"从不" ⇒ 也不再等于任何一档
        assert_eq!(preset_for("logical", "none", "never"), None);
    }

    #[test]
    fn effective_prefers_stored_fields_over_defaults() {
        let cfg = Config {
            render_scale: "logical".into(),
            effects: "none".into(),
            sleep_mode: "maximized".into(),
            ..Config::default()
        };
        let (scale, effects, sleep) = effective(&cfg);
        assert_eq!((scale.as_str(), effects.as_str(), sleep.as_str()), ("logical", "none", "maximized"));
        // 逐项改出来的组合也能被认出来（那就是省电档）
        assert_eq!(preset_for(&scale, &effects, &sleep), Some("powersave"));
    }

    #[test]
    fn labels_cover_all_names() {
        assert_eq!(preset_label("powersave"), "省电");
        assert_eq!(preset_label("balanced"), "平衡");
        assert_eq!(preset_label("quality"), "画质");
        assert_eq!(preset_label("custom"), "自定义");
        assert_eq!(preset_label(""), "");
    }

    #[test]
    fn per_item_toggles_cycle_through_valid_values() {
        // 渲染尺寸 / 特效链：两态来回
        assert_eq!(next_scale("physical"), "logical");
        assert_eq!(next_scale("logical"), "physical");
        assert_eq!(next_effects("all"), "none");
        assert_eq!(next_effects("none"), "all");
        // 睡眠策略：三态循环，一圈回到起点
        assert_eq!(next_sleep("never"), "fullscreen");
        assert_eq!(next_sleep("fullscreen"), "maximized");
        assert_eq!(next_sleep("maximized"), "never");
        // 空值（全新配置）按平衡档的默认值算，不能卡在空串上
        assert_eq!(next_scale(""), "logical");
        assert_eq!(next_effects(""), "none");
        assert_eq!(next_sleep(""), "never");
    }

    #[test]
    fn toggled_values_are_ones_the_kernel_accepts() {
        // 内核只认这几个字符串（见 003 的 Set 分支）—— 循环出来的值必须都在里面
        let allowed_scale = ["physical", "logical"];
        let allowed_effects = ["all", "none"];
        let allowed_sleep = ["never", "fullscreen", "maximized"];
        for start in ["", "physical", "logical"] {
            assert!(allowed_scale.contains(&next_scale(start)), "{}", next_scale(start));
        }
        for start in ["", "all", "none"] {
            assert!(allowed_effects.contains(&next_effects(start)), "{}", next_effects(start));
        }
        for start in ["", "never", "fullscreen", "maximized"] {
            assert!(allowed_sleep.contains(&next_sleep(start)), "{}", next_sleep(start));
        }
    }

    #[test]
    fn fps_step_moves_by_five_and_clamps() {
        assert_eq!(step_fps(25, 5), 30);
        assert_eq!(step_fps(25, -5), 20);
        // 边界：不能滑出 15~60（内核侧同一组常量再夹一次）
        assert_eq!(step_fps(15, -5), FPS_MIN);
        assert_eq!(step_fps(60, 5), FPS_MAX);
        assert_eq!(FPS_DEFAULT, 25, "用户拍板的默认值");
        assert_eq!((FPS_MIN, FPS_MAX), (15, 60), "用户拍板的范围");
    }

    /// 2026-10-12 两条用户拍板的行为，用断言钉住：
    /// ① 宣传图**默认展示**（`show_promo = true`，但仍可关）；
    /// ② 画面色彩**按壁纸 id 分槽**：只有记过的那条受影响，别的条目不受牵连；
    ///    旧的全局 `color` 字段当"没记录时的默认值"，老用户的设置不会丢。
    #[test]
    fn promo_defaults_on_and_color_is_per_wallpaper() {
        let d = Config::default();
        assert!(d.show_promo, "宣传图默认展示（改回默认开）");
        assert!(d.color_by_id.is_empty(), "分槽表默认是空的");
        assert_eq!(color_for_id(&d, "2887537617"), COLOR_IDENTITY, "没记录 ⇒ 中性");

        // 只给 A 记一套偏色：B 必须是中性的（这就是"不要全局生效"的判据）
        let mut cfg = Config::default();
        cfg.color_by_id.insert("A".into(), "1.2,1.3,1,0,0,1".into());
        assert_eq!(color_for_id(&cfg, "A"), "1.2,1.3,1,0,0,1");
        assert_eq!(color_for_id(&cfg, "B"), COLOR_IDENTITY, "别的壁纸不受影响");

        // 兼容：磁盘上旧的全局 color 读得到 ⇒ 当"没记录的那条"的默认值
        cfg.color = "0.8,0.9,1,0,0,1".into();
        assert_eq!(color_for_id(&cfg, "B"), "0.8,0.9,1,0,0,1", "旧的全局值当默认");
        assert_eq!(color_for_id(&cfg, "A"), "1.2,1.3,1,0,0,1", "分槽优先于全局");
        assert_eq!(color_default(&cfg), "0.8,0.9,1,0,0,1");

        // 空串不算一条记录（等于没记）
        cfg.color_by_id.insert("C".into(), String::new());
        assert_eq!(color_for_id(&cfg, "C"), "0.8,0.9,1,0,0,1");
    }

    // ── 帧率模型（2026-12-04）：单一真源、15–60、默认 25 ────────────────

    #[test]
    fn default_fps_is_25_and_range_is_15_to_60() {
        let d = Config::default();
        assert_eq!(d.default_fps, 25, "全新配置的全局默认必须是 25");
        assert_eq!(clamp_fps(1), 15);
        assert_eq!(clamp_fps(15), 15);
        assert_eq!(clamp_fps(25), 25);
        assert_eq!(clamp_fps(60), 60);
        assert_eq!(clamp_fps(999), 60);
    }

    #[test]
    fn fps_source_labels_are_distinct() {
        assert_eq!(FpsSource::WallpaperFile.label(), "壁纸配置");
        assert_eq!(FpsSource::GlobalDefault.label(), "全局默认");
        assert!(fps_label(30, FpsSource::WallpaperFile).contains("本壁纸"));
        assert!(fps_label(25, FpsSource::GlobalDefault).contains("全局默认"));
    }

    #[test]
    fn empty_config_keeps_balanced_three_and_default_fps() {
        // 档位只管三项；fps 是单独的全局默认，不参与档位反推。
        let cfg = Config::default();
        let (scale, effects, sleep) = effective(&cfg);
        assert_eq!((scale.as_str(), effects.as_str(), sleep.as_str()), ("physical", "all", "fullscreen"));
        assert_eq!(cfg.default_fps, FPS_DEFAULT);
        assert_eq!(preset_for(&scale, &effects, &sleep), Some("balanced"));
    }

}
