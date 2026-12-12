// SPDX-License-Identifier: MIT
//! WE 的粒子系统（格式源自 Source 引擎那套：`emitter` / `initializer` / `operator` / `renderer`）。
//! 覆盖的语义（全部**数据驱动**：只认字段名与 WE 的公式，不认场景/对象名）：
//!
//! * emitter：`sphererandom`（方向锥 + 距离区间 + rate）
//!
//! * initializer：`lifetimerandom` / `sizerandom` / `colorrandom` / `alpharandom` / `velocityrandom` /
//! `turbulentvelocityrandom` / `rotationrandom` / `angularvelocityrandom`
//!
//! * operator：`movement`（gravity + drag）/ `alphafade` / **`alphachange`** / `sizechange` / `colorchange` /
//! `oscillateposition` / `oscillatealpha` / `turbulence`（Perlin curl noise）/ `angularmovement` /
//! **`oscillatesize`** / **`vortex`（含 `vortex_v2`）** / **`controlpointattract`** /
//! **`boids`** / **`collisionquad`**
//!
//! * initializer（本次新增）：**`mapsequencearoundcontrolpoint`**
//!
//! * 预设级 `controlpoint` 数组（8 个槽位）—— `vortex` / `controlpointattract` /
//! `mapsequencearoundcontrolpoint` 都按槽号取控制点位置（`origin + offset`）。
//!
//! * **音频响应**：emitter 的 `audioprocessing*`（早期实现的发射率倍率）、`turbulence` 的
//! `audioprocessing*`（速度）、`turbulentvelocityrandom` 的 `audioprocessing*`（初速）、
//! `vortex` 的 `audioprocessingmode`（无音频 ⇒ 整条算子跳过）。频谱是 **16 段**
//! （WE 的 `audio_average` 就是 `array<float,16>`），`audiofrequencystart/end` 是**段下标**
//! 详见 [`crate::audio`]。**没有频谱时全部恒等**（本机默认：不开音频功能 ⇒ 全 0 ⇒
//! 17 条场景逐字节不变）。
//! 开关：`WE_PARTICLE_LEGACY=1` 关掉**两轮**的全部新语义；
//! `WE_PARTICLE_OPS_OFF=1` 只关掉**本次**这批（`oscillatesize`/`vortex`/`controlpointattract`/
//! `boids`/`collisionquad`/`mapsequencearoundcontrolpoint`/音频响应），保留上次已确认的。
//! 两者都未设 = 全开（默认）。
//!
//! * renderer：`sprite` / `spritetrail`（= WE 的 `TRAILRENDERER` 组合开关 + `g_RenderVar0`；
//! quad 沿速度方向拉长、宽度方向取屏幕平面内的垂线）
//!
//! * 场景级 `instanceoverride`：alpha / rate / count / lifetime / size / speed / colorn
//! **每个字段都可能是 `{"user":"<属性>","value":…}` 绑定对象**（WE 就是这么存的）
//!
//! * 精灵表：`animationmode`（`randomframe` ⇒ 每颗粒子**固定**在一帧；其余 ⇒ 按寿命推进）与
//! `sequencemultiplier`（推进倍率）；帧号由 WE 官方顶点 shader 用
//! `g_RenderVar1` + `a_TexCoordVec4C1.w` 选（见 `gl_ctx::GlBatch`）
//!
//! * 预设级 `starttime`：首帧前**预模拟**（`prewarm`）
//! 坐标系：**场景坐标**（4000x2736 那块屏），粒子按屏幕朝向的 billboard 画。

use serde::Deserialize;

/// 宽容的数字反序列化：WE 的粒子数据里**同一个字段**可能是
/// 数字 `3` / `null` / 数字字符串 `"3"` / 向量字符串 `"1024 512 0"`。
/// 以前这些字段直接声明成 `f32` ⇒ `invalid type: null, expected f32` ⇒ **整条预设解析失败**，
/// 后果是 Ice Princess 的 28 个粒子对象里 24 个被静默丢掉 —— 用户看到的"win 版那层白雾"
/// （`Fog 1`，6 个实例）就是这么没的。向量字符串取**绝对值最大的分量**（保守：
/// 宁可保留横向铺开，也别把 boxrandom 的 spread 缩成 0）。
pub fn de_f32_lenient<'de, D>(d: D) -> Result<f32, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v = serde_json::Value::deserialize(d)?;
    Ok(opt_number(&v).unwrap_or(0.0))
}

/// `Option<f32>` 的宽容反序列化：数字 / null / 数字串 / 向量串（取首个分量）/**绑定对象**。
pub fn de_f32_opt_lenient<'de, D>(d: D) -> Result<Option<f32>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v = serde_json::Value::deserialize(d)?;
    Ok(opt_number(&v))
}

/// A/B 开关：`WE_PARTICLE_LEGACY=1` 把**本次新实现**的粒子语义整套关掉，
/// 重现改动前的行为（用于量化"影响面"—— 没有 VCS/旧二进制时这是唯一能拿到
/// 同二进制 before/after 的办法）。关掉的东西：
/// · `instanceoverride` 的宽松解析（改前：字段是绑定对象 ⇒ 整条覆盖丢光）
/// · `animationmode:"randomframe"` 的"钉帧"与 `sequencemultiplier`
/// · `rotationrandom` / `angularvelocityrandom` / `angularmovement`
/// · `turbulence` / `oscillatealpha`
/// · `spritetrail` 的 `TRAILRENDERER` 组合开关（见 lib.rs 的同一开关）
/// 默认（未设）= 新语义。
fn legacy() -> bool {
    std::env::var("WE_PARTICLE_LEGACY").ok().as_deref() == Some("1")
}

/// 重力是否与其它力一样在**局部空间**积分（`WE_PARTICLE_GRAVITY_LOCAL`，默认 **1**）。
///
/// WE 的粒子模拟跑在对象局部空间、渲染时整台粒子过 `T·R·S` ⇒ 重力加速度也是局部量，
/// 世界位移要乘 `|scale|`（与初速/湍流/阻力同一套）。上一轮把重力当"场景空间加速度"
/// 在 `step()` 里做了差补（`=0` 那一档），实测把 Doge 叶子的 `gravity x=40` 削成
/// 40/3.585 ⇒ 整层先向左下、很久才被甩回来（用户看到的 −100°）。默认 1 = 不做差补。
fn gravity_local() -> bool {
    std::env::var("WE_PARTICLE_GRAVITY_LOCAL").ok().as_deref() != Some("0")
}

/// `alphafade` 缺失字段的缺省是否用参照实现的 **0.5（归一化寿命位置）**
/// （`WE_PARTICLE_ALPHA_DEFAULTS`，默认 1）。`=0` 回到旧口径（缺失 ⇒ 0）。
/// 注意语义随 [`ParticleSystem::build`] 的 `WE_PARTICLE_ALPHA_NORM` 一起变：
/// 归一化口径下 `fadeouttime=0` 是"从出生就开始淡出"，旧口径下 0 是"该端不淡"。
fn alpha_default_on() -> bool {
    std::env::var("WE_PARTICLE_ALPHA_DEFAULTS").ok().as_deref() != Some("0")
}

/// `starttime` 口径（`WE_PARTICLE_STARTTIME`）：默认 **prewarm**（WE 语义：首帧前
/// 预模拟，早期实现 `Warmup` + wallpaper-scene-renderer `PreSimulate`）；`=delay` 回到
/// 旧口径（到 starttime 秒才开始发射，A/B 用）。
fn starttime_prewarm() -> bool {
    std::env::var("WE_PARTICLE_STARTTIME").ok().as_deref() != Some("delay")
}

/// 粒子**方向向量**所在的空间口径（`WE_PARTICLE_DIR_SPACE`）。
///
/// WE 的粒子预设里，`emitter.directions` / `velocityrandom` / `turbulentvelocityrandom`
/// 的 `forward`·`right` 都是**对象局部空间**的向量；粒子对象自己还有 `angles`
/// （父链上也可能有）和 `scale` 的符号。Windows 的粒子轨迹确实随对象 `angles` 旋转：
///
/// * `SteamLogoShattered` 的 `Torch`（angles.z=-0.63643）火焰/火星在官方引擎参考渲染中向**右上**
///   铺开；本地空间的 TVR forward=(0,1,0) 只会给出正上方，套 Rz(-0.636) 后正好
///   约 36° 右上，与参考渲染相符。
/// * 同场景的 `Ash`（angles.z=2.42768）`movement.gravity=(0,-10,0)`：本地是正下方；
///   Rz(2.42768) 后变成右上，同样与参考渲染的灰尘扇区一致。
///
/// 所以默认 **world**：局部方向/重力在局部空间模拟，出顶点前整台粒子绕 `origin`
/// 过 `R(angles)·diag(sign(scale))`（linux-WE `CParticle::updateMatrices` 把粒子网格
/// 挂在 `T·R(-angles.z, angles.y, -angles.x)·S` 的模型矩阵下）。
/// `local` 保留做 A/B（上一轮基于误读参考帧得出的默认）。
///
/// * `world`（默认）：局部方向 × `R(angles)·diag(sign(sx),sign(sy),1)`；
///   重力仍按局部空间积分（乘 `|scale|`，见 `WE_PARTICLE_GRAVITY_LOCAL`）。
/// * `local`：局部方向直接当场景方向用（不过 R），A/B 用。
/// * `legacy`：完全旧行为（不过 R、重力乘 `|scale|`）。
#[derive(Clone, Copy, PartialEq, Eq)]
enum DirSpace {
    World,
    Local,
    Legacy,
}

fn dir_space() -> DirSpace {
    match std::env::var("WE_PARTICLE_DIR_SPACE").ok().as_deref() {
        Some("local") => DirSpace::Local,
        Some("legacy") => DirSpace::Legacy,
        _ => DirSpace::World,
    }
}

/// `turbulentvelocityrandom` 的 `scale` 锥角口径（`WE_PARTICLE_TVR_CONE`）。
///
/// 两种口径：
/// * **pi（默认）**：linux-WE `CParticle.cpp:873-886` —— 偏差超过 `(scale/2)·π` 才
///   钳回，scale 0.2 ⇒ ±18°；
/// * `linear`（A/B）：把偏差线性压到 `±scale/2 rad`，scale 0.2 ⇒ ±5.7°。
///
/// 默认选 pi 的实测依据：Ice 吊灯 `Torch`（id=433，scale.x 1.86、无 override）的火焰
/// 横向宽度在官方引擎参考渲染中 ≈320 场景单位；线性口径只有 ≈225，pi 口径 ≈312。
fn tvr_cone_pi() -> bool {
    std::env::var("WE_PARTICLE_TVR_CONE").ok().as_deref() != Some("linear")
}

/// 精灵表帧号推进口径（`WE_PARTICLE_FRAME_MODE`）。
///
/// * `legacy`（**默认 = Windows 官方口径**）：`frac(age/life × sequencemultiplier)`。
///   官方顶点着色器把 `a_TexCoordVec4C1.w` 当 `in_ParticleLifeTime` 用
///   （`genericparticle.vert`：`ComputeSpriteFrame(frac(in_ParticleLifeTime), ...)`），
///   这个输入就是粒子归一化寿命；`sequencemultiplier` 是它的倍率
///   （默认 1.0）。
///   64 帧雾/火/烟的纹理在粒子自己的 3–5 s 寿命里播一遍；配合
///   `SPRITESHEETBLEND` 相邻帧插值，每帧只前进 0.4–0.7 个精灵帧（30 fps），
///   时间上最平滑（2026-12-09 实测逐帧差 0.43 且稳定）。
/// * `loop`（A/B 用，**不是官方口径**）：`frac(age × sequencemultiplier / duration)` ——
///   忽略粒子寿命，按 `.tex-json` 的序列时长（fog1 1 s）循环。低帧率下每帧前进
///   ≥1 个精灵帧，会跳帧、外观“翻炒”（实测逐帧差 0.77 且尖峰 1.78）。
///   这是以前为了绕过精灵表卡顿加的自定义循环，不是 Windows 的行为。
#[derive(Clone, Copy, PartialEq, Eq)]
enum FrameMode {
    Loop,
    Legacy,
}

fn frame_mode() -> FrameMode {
    match std::env::var("WE_PARTICLE_FRAME_MODE").ok().as_deref() {
        Some("loop") => FrameMode::Loop,
        _ => FrameMode::Legacy,
    }
}

/// 精灵表帧号的**播放倍率**（`WE_PARTICLE_FRAME_SPEED`，默认 **`0.5`**）。
///
/// 只对 `FrameMode::Loop` 生效：一圈的实际时长 = `duration / speed`。
/// `.tex-json` 的 `duration` 是**作者标定的整张序列时长**：`fog1` 的
/// `duration = 1 s`、64 帧 ⇒ `1.0` 是素材原始速度（1 s 一圈、64 帧/秒）；
/// 默认 `0.5` = **2 s 一圈、32 帧/秒**（60 fps 下每帧前进 0.53 帧 ⇒
/// 同一个精灵帧连续出现约 2 次；每 1/16 s 前进 2 帧）。
///
/// 这是用户拍板的**折中档**：`1.0` 是素材原速，`0.25` 是 4 s 一圈的慢放
/// （会摊成 16 帧/秒的有级进动、同一帧重复 3–4 次）。两档仍可切；
/// `=0` 退回 legacy（`age/life`，整张序列拉长到粒子寿命只播一遍）。
fn frame_speed() -> f32 {
    std::env::var("WE_PARTICLE_FRAME_SPEED")
        .ok()
        .and_then(|s| s.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite() && *v >= 0.0)
        .unwrap_or(0.5)
}

/// **粒子颜色口径**开关（`WE_PARTICLE_MATERIAL_COLOR`，三态）。
///
/// 粒子出生色 = **`colorrandom`**（逐粒子随机色，缺省白）× 继承链 tint（若上层显式写了）；
/// 场景 `instanceoverride.color/colorn` 若存在则**替换**该结果（不是乘子），
/// 且默认在 `colorchange` 之后**最终生效**（见 [`color_override_final`]）。
///
/// * 未设 / `legacy`（**默认**）—— 继承链 tint：
///   ① 场景粒子对象的 `color`/`tint`（已含 `newproperty` 等用户属性覆盖）
///   ② 粒子 preset 的 `color`/`tint`
///   ③ 材质 `passes[].color`/`tint`/`constantshadervalues.g_Color*`
///   取**第一个写了**的层作为**乘性 tint**；三层都没写 ⇒ 不乘，保留 `colorrandom`。
///   依据：早期实现 `ColorRandomProgram::Initialize` 与 linux-WE
///   `createColorRandomInitializer` 都把 `colorrandom` 直接写进粒子颜色
///   （后者再乘 `colorn`）；genericparticle 的片元里只有 `v_Color`（= 每粒子色），
///   没有任何材质色 uniform ⇒ 丢掉 `colorrandom` 会把 Gaze 的橙/暖色粒子变纯白。
/// * `0` —— 旧口径：只用 `colorrandom`（不叠继承链 tint），`colorn`/`colorchange` 照常。
/// * `1` —— 严格材质色（只取材质层、不叠 `colorchange`）；A/B 用。
fn color_mode() -> ColorMode {
    match std::env::var("WE_PARTICLE_MATERIAL_COLOR").ok().as_deref() {
        Some("0") => ColorMode::Legacy,
        Some("1") => ColorMode::StrictMaterial,
        _ => ColorMode::Chain,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ColorMode {
    /// 改前：colorrandom + colorchange
    Legacy,
    /// 默认：逐级继承链（object → preset → material → white），colorchange 照叠
    Chain,
    /// 错误口径（A/B）：只取材质色 + 不叠 colorchange
    StrictMaterial,
}

/// `instanceoverride.color/colorn` 是否在**所有逐帧算子之后**最后生效。
///
/// 默认 **是**：Windows 的 `SteamLogoShattered` 中央 `Torch` 写了
/// `colorchange 1 0.749 0 → 1 0 0`，对象又覆盖了 `colorn 0.753` 灰；
/// 参考渲染中火焰是白的，说明覆盖色必须盖掉 `colorchange`，而不是被它染红。
/// `WE_PARTICLE_COLOR_OVERRIDE_FINAL=0` 回到旧的“出生时应用、colorchange 照叠”档做 A/B。
fn color_override_final() -> bool {
    std::env::var("WE_PARTICLE_COLOR_OVERRIDE_FINAL").ok().as_deref() != Some("0")
}

/// 隔离诊断：`WE_PARTICLE_NO_<FIELD>_OVERRIDE=1` 忽略对象 `instanceoverride` 的
/// ALPHA/RATE/SIZE/SPEED 倍率，用来判断某个倍率是不是让某一层跑偏。
/// 默认不设 ⇒ 原样应用；这些开关只用于 A/B，不改变默认路径。
fn override_ignored(field: &str) -> bool {
    std::env::var(format!("WE_PARTICLE_NO_{field}_OVERRIDE"))
        .ok()
        .as_deref()
        == Some("1")
}

/// **本次（第二轮）新算子的独立开关**：`WE_PARTICLE_OPS_OFF=1` 只关掉**本次**加的语义
/// （`oscillatesize` / `vortex` / `controlpointattract` / `boids` / `collisionquad` /
/// `mapsequencearoundcontrolpoint` / 音频响应），**保留上次**已确认的那批
/// （`spritetrail`/`turbulence`/`oscillatealpha`/`angularmovement`/`sequencemultiplier`/…）。
/// 为什么需要它：`WE_PARTICLE_LEGACY=1` 会把**两轮**的东西一起关掉，拿它当"本次改前"的
/// 对照会把上次的差异混进来（实测 `2481886649` 的 `Ember` 就这么被 `turbulence` 带偏：
/// 那 69.8 单位/秒的速度是上次的湍流，不是本次任何算子）。默认**关**（= 本次新语义生效）。
fn ops_off() -> bool {
    std::env::var("WE_PARTICLE_OPS_OFF").ok().as_deref() == Some("1")
}

/// 本次新语义是否生效（= 两个开关都没拨）。
fn new_ops_on() -> bool {
    !legacy() && !ops_off()
}

// ══════════════════════════════════════════════════════════════════════════════
// 本次（遗留三件）新开关与缺省值
// ══════════════════════════════════════════════════════════════════════════════

/// **发射器缺省值**开关。`WE_EMITTER_DEFAULTS=0` 回旧行为（缺省 `rate`=0 ⇒ 不发射、
/// 缺省 `distancemax`=(0,0,0) ⇒ 盒退化成点）。默认**开**。
/// 拆开也可：`WE_EMITTER_RATE_DEFAULT=0` / `WE_EMITTER_DISTMAX_DEFAULT=0` 单独回退。
fn emitter_defaults_on() -> bool {
    std::env::var("WE_EMITTER_DEFAULTS").ok().as_deref() != Some("0")
}
fn emitter_rate_default_on() -> bool {
    emitter_defaults_on() && std::env::var("WE_EMITTER_RATE_DEFAULT").ok().as_deref() != Some("0")
}
fn emitter_distmax_default_on() -> bool {
    emitter_defaults_on() && std::env::var("WE_EMITTER_DISTMAX_DEFAULT").ok().as_deref() != Some("0")
}

/// WE 发射器缺省 `rate`（粒子/秒）。**两参照分歧**：
/// · linux-wallpaperengine `ObjectParser.cpp:601`：`it.optional("rate", 10.0f)` ⇒ **10**
/// · 早期实现：`float rate { 5.0f }` ⇒ 5
/// 取 **10**：linux-WE 是本项目的裁判，且任务给的 WE 值也是 10。
/// 旧实现缺省 0 ⇒ 该字段缺省的发射器（本机 `1195626192` 的 `Ember small`、
/// 官方 `ember_small.json` / `dust_motes_0.json`）**一颗都不发射**。
const EMITTER_RATE_DEFAULT: f32 = 10.0;
/// WE 发射器缺省 `distancemax`（每轴）。**两参照分歧只在 z**：
/// · 早期实现：`{256, 256, 256}`
/// · linux-wallpaperengine `ObjectParser.cpp:598`：`(256, 256, 0)`
/// 取 **三轴 256**（早期实现 + WE 编辑器里 Distance max 是个单值 ⇒ 三轴同值）；z 的分歧被
/// 缺省 `directions (1,1,0)` 的 z 掩膜吃掉（boxrandom 的盒是逐轴 `× directions`）。
/// 旧实现缺省 0 ⇒ 该字段缺省的盒退化成**一个点**（本机 `1931934283` 的
/// `new particle system*`、`2997301801` 的 `reactive Stars`）。
const EMITTER_DISTANCEMAX_DEFAULT: [f32; 3] = [256.0, 256.0, 256.0];

/// 对象级控制点覆盖的总开关。`WE_CP_OVERRIDE=0` 回旧行为（忽略 `instanceoverride.controlpointN`）。
/// 默认**开**：`instanceoverride.controlpointN` 是 WE 编辑器能拖的对象级控制点坐标，
/// 语义见 `ParticleSystem::new` 里那段（早期实现）。
fn cp_override_on() -> bool {
    std::env::var("WE_CP_OVERRIDE").ok().as_deref() != Some("0")
}

/// `instanceoverride.count` 是否同时缩放发射率（默认 **是**：WE 的
/// "count" 是粒子数量倍率；早期实现 `LoadEmitter` 的 `newEm.rate *= modifiers.Count()`、
/// WSR `newEm.rate *= count` 两条独立参照一致）。`WE_PARTICLE_COUNT_RATE=0`
/// 回到"只缩放 maxcount"的旧行为（A/B）。
fn count_rate_on() -> bool {
    std::env::var("WE_PARTICLE_COUNT_RATE").ok().as_deref() != Some("0")
}

/// `serde` 缺省函数：`emitter.rate` 键缺失时用的值（见 [`EMITTER_RATE_DEFAULT`]）。
fn default_emitter_rate() -> f32 {
    default_emitter_rate_with(emitter_rate_default_on())
}
/// 纯函数版（好写单测、不依赖进程环境）：`on` = 是否启用 WE 缺省。
fn default_emitter_rate_with(on: bool) -> f32 {
    if on {
        EMITTER_RATE_DEFAULT
    } else {
        0.0
    }
}

/// 取发射器 `distancemax`（vec3，逐轴）。键缺失 / `null` ⇒ WE 缺省
/// [`EMITTER_DISTANCEMAX_DEFAULT`]）；显式 `0` / `"1024 512 0"` 原样返回。
fn emitter_distancemax(em: &Emitter) -> [f32; 3] {
    emitter_distancemax_with(em, emitter_distmax_default_on())
}
/// 纯函数版（好写单测、不依赖进程环境）。
fn emitter_distancemax_with(em: &Emitter, on: bool) -> [f32; 3] {
    if em.distancemax.is_null() && on {
        EMITTER_DISTANCEMAX_DEFAULT
    } else {
        vec3_of(&em.distancemax, [0.0, 0.0, 0.0])
    }
}

/// 算子 blend-in/out 总开关。`WE_OP_BLEND=0` 回旧行为（忽略这四个字段）。默认**开**
/// （缺省权重恒 1 ⇒ 对没写这些字段的场景逐字节不变）。
fn op_blend_on() -> bool {
    std::env::var("WE_OP_BLEND").ok().as_deref() != Some("0")
}

/// 本次：算子的 **blend-in / blend-out** 窗口。
/// 语义（WE 官方文档 `docs.wallpaperengine.io/en/scene/particles/component/operator.html`
/// 的 'Operator Blending' 一节，原文照抄要点）：
/// 「Many operators have a section regarding operator blending. This optional functionality
/// allows you to start and stop the specific operator during specific points in a single
/// particle's lifetime. All values are provided in a range of 0.00 to 1.00 where 0.00
/// represents the spawn time of particle while 1.00 represents the last frame of a particle.」
/// 四个键 = `blendinstart`（开始淡入）/ `blendinend`（淡入结束、此后满强度）/
/// `blendoutstart`（开始淡出）/ `blendoutend`（完全停止）。早期实现的编辑器文案与之对应：
/// `docs/ui_en-us.json:1613-1617` = 'Blend-in end' / 'Blend-in start' / 'Blend-out end' /
/// 'Blend-out start'。
/// ⚠ **两份参照实现都没有实现它**：早期实现与 linux-wallpaperengine 的源码里搜 `blendin`
/// 只命中材质的 `blending`、着色器常量与 UI 文案，没有任何算子级实现
/// （本机有 `blendinstart` 的官方预设 = `assets/presets/lightning/*` 的 `turbulence`/
/// `oscillateposition`/`remapvalue`、`assets/presets/fireworks/*` 的 `oscillatealpha`、
/// `assets/scenes/particleelementpreviews/capvelocity/*` 的 `capvelocity`）。
/// ⇒ 语义只来自 WE 官方文档 + 官方预设写法。
/// 权重 = `ramp_in(t) × ramp_out(t)`；两端退化（`s == e`）时按"在 s 处瞬间开/关"处理。
/// 缺省 ⇒ `blendinstart = blendinend = 0`、`blendoutstart = blendoutend = 1`
/// ⇒ 权重恒 1（= 旧行为，`w >= 1.0` 时**原值直通**，保证 IEEE 逐位一致）。
#[derive(Debug, Clone, Copy)]
struct Blend {
    bin_s: f32,
    bin_e: f32,
    bout_s: f32,
    bout_e: f32,
}

impl Blend {
    /// 算子声明了任一 blend 字段才返回 `Some`（否则 `None` ⇒ 完全不碰）。
    fn from_op(op: &Operator) -> Option<Blend> {
        if !op_blend_on()
            || (op.blendinstart.is_none()
                && op.blendinend.is_none()
                && op.blendoutstart.is_none()
                && op.blendoutend.is_none())
        {
            return None;
        }
        Some(Blend {
            bin_s: op.blendinstart.unwrap_or(0.0),
            bin_e: op.blendinend.unwrap_or(0.0),
            bout_s: op.blendoutstart.unwrap_or(1.0),
            bout_e: op.blendoutend.unwrap_or(1.0),
        })
    }
    /// `t01` = 寿命比例（`age / life`）。返回 0..1 的作用权重。
    #[inline]
    fn weight(&self, t01: f32) -> f32 {
        ramp_in(t01, self.bin_s, self.bin_e) * ramp_out(t01, self.bout_s, self.bout_e)
    }
}

/// 淡入斜坡：`t <= s` ⇒ 0；`t >= e` ⇒ 1；中间线性。`s == e` ⇒ `t < s` 时 0、`t >= s` 时 1。
#[inline]
fn ramp_in(t: f32, s: f32, e: f32) -> f32 {
    if e > s {
        ((t - s) / (e - s)).clamp(0.0, 1.0)
    } else if t >= s {
        1.0
    } else {
        0.0
    }
}
/// 淡出斜坡：`t <= s` ⇒ 1；`t >= e` ⇒ 0；中间线性。`s == e` ⇒ `t < e` 时 1、`t >= e` 时 0。
#[inline]
fn ramp_out(t: f32, s: f32, e: f32) -> f32 {
    if e > s {
        (1.0 - (t - s) / (e - s)).clamp(0.0, 1.0)
    } else if t >= e {
        0.0
    } else {
        1.0
    }
}
/// 把一个"以 `1.0` 为恒等"的乘子按权重 `w` 从恒等插值：`w >= 1` 原值直通（IEEE 逐位一致）。
#[inline]
fn blend_mul(w: f32, x: f32) -> f32 {
    if w >= 1.0 {
        x
    } else if w <= 0.0 {
        1.0
    } else {
        1.0 + (x - 1.0) * w
    }
}
/// 把一个"以 `0.0` 为恒等"的量（力/位移/速度增量）按权重 `w` 缩放。
#[inline]
fn blend_add(w: f32, x: f32) -> f32 {
    if w >= 1.0 {
        x
    } else {
        x * w
    }
}

/// 改前那套**严格** `instanceoverride` 解析的复刻（只给 `WE_PARTICLE_LEGACY=1` 用）：
/// 当时字段都是 `Option<f32>` / `Option<String>`，任一字段的类型不是（数字 / 字符串）
/// 典型就是 `{"user":"_6","value":0.95}` 这种绑定对象 —— serde 直接报错 ⇒ 调用方
/// `.ok.unwrap_or_default` ⇒ **整条 override 丢光**。这就是 `2080534540` 的雨
/// 尺寸/速度/密度全部跑到作者意图之外的真正原因。
pub fn parse_override_strict(v: Option<&serde_json::Value>) -> InstanceOverride {
    let Some(obj) = v.and_then(|x| x.as_object()) else {
        return InstanceOverride::default();
    };
    for k in ["alpha", "rate", "count", "lifetime", "size", "speed"] {
        if let Some(x) = obj.get(k) {
            if !x.is_null() && !x.is_number() {
                return InstanceOverride::default();
            }
        }
    }
    if let Some(x) = obj.get("colorn") {
        if !x.is_null() && !x.is_string() {
            return InstanceOverride::default();
        }
    }
    let num = |k: &str| obj.get(k).and_then(|x| x.as_f64()).map(|f| f as f32);
    InstanceOverride {
        alpha: num("alpha"),
        rate: num("rate"),
        count: num("count"),
        lifetime: num("lifetime"),
        size: num("size"),
        speed: num("speed"),
        colorn: obj.get("colorn").and_then(|x| x.as_str()).map(String::from),
        // 旧（改前）路径不认对象级控制点覆盖 ⇒ 保持 None（逐字节对齐旧二进制）。
        ..Default::default()
    }
}

/// 从任何 WE 形态里取一个标量：数字 / 数字串 / 向量串（取首个分量）/ `{"user":…,"value":…}` 绑定对象。
/// **绑定对象这一条是关键**：WE 的 `instanceoverride.count` 之类常写成
/// `{"user":"_6","value":0.95}`，只认数字会让**整个** `instanceoverride` 反序列化失败
/// （serde 对"字段存在但类型不对"是硬错）⇒ 场景作者给的 size/speed/rate/lifetime 全部失效。
fn opt_number(v: &serde_json::Value) -> Option<f32> {
    match v {
        serde_json::Value::Number(n) => n.as_f64().map(|f| f as f32),
        serde_json::Value::String(s) => s
            .split_whitespace()
            .next()
            .and_then(|t| t.parse::<f32>().ok()),
        serde_json::Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        serde_json::Value::Array(a) => a.first().and_then(opt_number),
        serde_json::Value::Object(m) => m.get("value").and_then(opt_number),
        _ => None,
    }
}

/// `Option<String>` 的宽容反序列化：字符串 / `{"user":…,"value":"1 0 0"}` / `[r,g,b]` 数组。
pub fn de_string_opt_lenient<'de, D>(d: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v = serde_json::Value::deserialize(d)?;
    Ok(match &v {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Object(m) => m.get("value").and_then(|x| match x {
            serde_json::Value::String(s) => Some(s.clone()),
            serde_json::Value::Array(a) => Some(
                a.iter()
                    .filter_map(|n| n.as_f64())
                    .map(|f| f.to_string())
                    .collect::<Vec<_>>()
                    .join(" "),
            ),
            serde_json::Value::Number(n) => Some(n.to_string()),
            _ => None,
        }),
        serde_json::Value::Array(a) => Some(
            a.iter()
                .filter_map(|n| n.as_f64())
                .map(|f| f.to_string())
                .collect::<Vec<_>>()
                .join(" "),
        ),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    })
}

/// **宽容的 vec3** 反序列化（`Option`）：`"x y z"` 串 / `[x,y,z]` 数组 / 单数字（三轴同值）/
/// `{"value":…}` 对象；`null` / 缺失 / 其它 → `None`。
/// 用途：`instanceoverride.controlpointN`（对象级控制点坐标，WE 写 `"196.797 176.936 0.000"`）。
pub fn de_vec3_opt_lenient<'de, D>(d: D) -> Result<Option<[f32; 3]>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v = serde_json::Value::deserialize(d)?;
    let inner = match &v {
        serde_json::Value::Object(m) => m.get("value").unwrap_or(&serde_json::Value::Null),
        other => other,
    };
    Ok(match inner {
        serde_json::Value::Number(n) => {
            let x = n.as_f64().unwrap_or(0.0) as f32;
            Some([x, x, x])
        }
        serde_json::Value::String(s) => {
            let p: Vec<f32> = s.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            match p.len() {
                0 => None,
                1 => Some([p[0], p[0], p[0]]),
                _ => Some([p[0], p[1], p[2]]),
            }
        }
        serde_json::Value::Array(a) => {
            let p: Vec<f32> = a.iter().filter_map(|x| x.as_f64().map(|f| f as f32)).collect();
            match p.len() {
                0 => None,
                1 => Some([p[0], p[0], p[0]]),
                _ => Some([p[0], p[1], p[2]]),
            }
        }
        _ => None,
    })
}

/// **宽容的字符串**反序列化（非 `Option`）：字符串原样；数字 → 十进制串；数组 → 空格连接；
/// 对象取 `value`；`null`/其它 → 空串。
/// ⚠ 这条是**必需**的：WE 的字段类型很松，同名键在不同预设里可能是**数字**也可能是字符串。
/// 实测反例：`initializer[].offset` 在 `particles/presets/ember_small.json` 里是 **`-0.5`（浮点）**，
/// 把它声明成 `String` ⇒ serde 硬错 ⇒ **整份预设解析失败** ⇒ 那一族的粒子对象全部静默消失
/// （实测 17 条里 12 条的 `Ember small` 不见了）。宽容解析让"类型不对"退化成"取默认"，
/// 而不是丢掉整个对象家族（与 `de_f32_lenient` 同一套哲学）。
pub fn de_string_lenient<'de, D>(d: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v = serde_json::Value::deserialize(d)?;
    Ok(string_of(&v))
}

fn string_of(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::Bool(b) => {
            if *b {
                "1".to_string()
            } else {
                "0".to_string()
            }
        }
        serde_json::Value::Array(a) => a
            .iter()
            .map(string_of)
            .collect::<Vec<_>>()
            .join(" "),
        serde_json::Value::Object(m) => m.get("value").map(string_of).unwrap_or_default(),
        _ => String::new(),
    }
}

/// 预设级 `controlpoint` 数组：数组 → 逐项解析（单项失败就跳过该项，不丢整份预设）；
/// `null` / 其它类型 → 空数组。
pub fn de_cp_list<'de, D>(d: D) -> Result<Vec<ControlPoint>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v = serde_json::Value::deserialize(d)?;
    Ok(match v {
        serde_json::Value::Array(a) => a
            .iter()
            .filter_map(|x| serde_json::from_value::<ControlPoint>(x.clone()).ok())
            .collect(),
        _ => Vec::new(),
    })
}

/// `children` 的宽容解析：`null` / 缺失 / 类型不对 ⇒ 空表（见 `ParticlePreset::children`）。
pub fn de_children_lenient<'de, D>(d: D) -> Result<Vec<ParticleChild>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v = serde_json::Value::deserialize(d)?;
    Ok(match v {
        serde_json::Value::Array(a) => a
            .iter()
            .filter_map(|x| serde_json::from_value::<ParticleChild>(x.clone()).ok())
            .collect(),
        _ => Vec::new(),
    })
}

/// 从 `serde_json::Value` 里取一个标量（数字 / "0.5" / "0.5 0.5" 取首项）。
fn num_of(v: &serde_json::Value, d: f32) -> f32 {
    match v {
        serde_json::Value::Number(n) => n.as_f64().map(|f| f as f32).unwrap_or(d),
        serde_json::Value::String(s) => s
            .split_whitespace()
            .next()
            .and_then(|t| t.parse::<f32>().ok())
            .unwrap_or(d),
        serde_json::Value::Array(a) => a
            .first()
            .and_then(|x| x.as_f64())
            .map(|f| f as f32)
            .unwrap_or(d),
        _ => d,
    }
}

/// 从 `serde_json::Value` 里取 vec3（数字 → 三轴同值；"1 0.74 0" → 逐轴；数组同理）。
fn vec3_of(v: &serde_json::Value, d: [f32; 3]) -> [f32; 3] {
    match v {
        serde_json::Value::Number(n) => {
            let x = n.as_f64().unwrap_or(0.0) as f32;
            [x, x, x]
        }
        serde_json::Value::String(s) => {
            let t: Vec<f32> = s
                .split_whitespace()
                .filter_map(|x| x.parse::<f32>().ok())
                .collect();
            match t.len() {
                0 => d,
                1 => [t[0], t[0], t[0]],
                _ => [t[0], t[1], t[2]],
            }
        }
        serde_json::Value::Array(a) => {
            let t: Vec<f32> = a
                .iter()
                .filter_map(|x| x.as_f64().map(|f| f as f32))
                .collect();
            match t.len() {
                0 => d,
                1 => [t[0], t[0], t[0]],
                _ => [t[0], t[1], t[2]],
            }
        }
        _ => d,
    }
}

// ⚠ Rust 不允许宏展开成结构体字段（`macros cannot expand to struct fields`）⇒ 只能逐个写属性。

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct Emitter {
    pub name: String,
    pub origin: String,
    pub directions: String,
    /// 发射器级**距离区间**。⚠ WE 里这是 **vec3**（本机实测 `"512 256 0"` / `"128 64 0"`），
    /// 不是标量：`boxrandom` 的盒子是**逐轴**的（早期实现：
    /// `position[c] = lerp(rand(-1,1), min[c], max[c]) × directions[c]`；linux-WE
    /// `CParticle.cpp:470-484` 同型）。旧代码声明成 `f32` + `de_f32_lenient`（取第 0 个分量）
    /// ⇒ 逐轴信息丢光、只剩一个标量距离；`Value` 存原样，取标量走 `num_of`（= 旧值，逐位同）。
    /// 本次：**键缺失 ⇒ WE 缺省 256×3**（旧实现缺省 0 ⇒ 盒退化成点），见 [`emitter_distancemax`]。
    #[serde(default)]
    pub distancemin: serde_json::Value,
    #[serde(default)]
    pub distancemax: serde_json::Value,
    /// 发射器级**初速**（`velocity = normalize(局部偏移) × random(speedmin, speedmax)`，
    /// 早期实现、linux-WE `CParticle.cpp:632-640` 两份参照都这么做）。
    /// 旧代码**根本没有这两个字段** ⇒ 只有发射器给速的预设（官方 `spritetrail` 预览场景
    /// `speedmin 400 / speedmax 500`，`magic_vortex_*` 的 `128`）粒子一动不动。
    /// `WE_PARTICLE_EMITTER_SPEED=0` 回旧行为。
    #[serde(default, deserialize_with = "de_f32_lenient")]
    pub speedmin: f32,
    #[serde(default, deserialize_with = "de_f32_lenient")]
    pub speedmax: f32,
    #[serde(default = "default_emitter_rate", deserialize_with = "de_f32_lenient")]
    pub rate: f32,
    /// `maxtoemitperperiod`（每周期最多发射数）。发射调度目前不按周期量化，
    /// 但 早期实现把它的**第一个非零值**当作 `mapsequencebetweencontrolpoints` 的
    /// **隐式 count**（，
    /// `MapSequenceBetweenControlPoints::ReadFromJson` 的 `implicit_count`）。
    /// 官方 `lightning/previewthunderbolt` 就靠这一条：32 颗粒子一条闪电。
    #[serde(default, deserialize_with = "de_f32_lenient")]
    pub maxtoemitperperiod: f32,
    /// `instantaneous`：**一次性突发**的粒子数（事件子层的 eventspawn/eventdeath
    /// 和 inherit 预览都用它：`instantaneous: 5` + `rate: 0` ⇒ 每个事件喷 5 颗）。
    #[serde(default, deserialize_with = "de_f32_lenient")]
    pub instantaneous: f32,
    /// `layerimage` 的采样点随机偏移区间（WE 缺省 `"0 0 0"`；
    /// 某些模式缺省 `-5 5`）。单位与场景坐标一致。
    #[serde(default, deserialize_with = "de_string_lenient")]
    pub offsetmin: String,
    #[serde(default, deserialize_with = "de_string_lenient")]
    pub offsetmax: String,
    /// 发射器 `flags` 位域。`layerimage` 的 WE 缺省 **0x10000**，
    /// 对应编辑器里的 "Copy layer color"：粒子出生色取
    /// 图片层在出生点的像素颜色。用 `Option` 区分"没写"（⇒ 0x10000）与显式 0。
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub flags: Option<f32>,
    pub sign: String,
    /// 音频响应（早期实现 `ParticleAudioResponse`， + 用在
    /// `ParticleEmitter.cpp:181/240`）：`audioprocessingmode != 0` ⇒ 开；发射率 ×
    /// `max(1 + level^exponent × amount, 0)`，`level` = 频段均值按 `audiobounds` 归一化后夹到 0..1。
    /// **没有音频频谱时该函数提前返回 1.0（恒等）** ⇒ 本机（CLI 与内核都没喂频谱）默认一个像素都不改；
    /// `WE_PARTICLE_AUDIO=<0..1>` 是给它喂一个常数频谱的探针（默认 0 = 无音频）。
    #[serde(default, deserialize_with = "de_f32_lenient")]
    pub audioprocessingmode: f32,
    #[serde(default, deserialize_with = "de_f32_lenient")]
    pub audioamount: f32,
    #[serde(default, deserialize_with = "de_f32_lenient")]
    pub audioexponent: f32,
    #[serde(default, deserialize_with = "de_string_lenient")]
    pub audiobounds: String,
    #[serde(default, deserialize_with = "de_string_lenient")]
    pub audiofrequency: String,
}

/// 预设/对象级的**控制点**（`controlpoint` 数组）。WE 的控制点有 8 个槽位，`id` 是槽号；
/// `offset` 是**相对粒子对象原点**的局部偏移（linux-WE `CParticle.cpp:147-163`：非
/// `linkMouse`/非 `worldSpace` 时 `position = cp.offset`；场景坐标 = 对象原点 + 该偏移）。
/// 本渲染器不做骨骼/鼠标绑定（`flags` 位 1/2 解析但不用），因为本机 17 条里
/// 用到控制点的都是 offset 全 0 的静态点。
#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct ControlPoint {
    #[serde(default, deserialize_with = "de_f32_lenient")]
    pub id: f32,
    /// ⚠ 本机实测这个键出现 **`null`** ⇒ 必须宽容解析（`null` → 空串 = 偏移 0）。
    #[serde(default, deserialize_with = "de_string_lenient")]
    pub offset: String,
    #[serde(default, deserialize_with = "de_f32_lenient")]
    pub flags: f32,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct Init {
    pub name: String,
    pub min: serde_json::Value,
    pub max: serde_json::Value,
    /// `turbulentvelocityrandom` 的速度区间 / `mapsequencearoundcontrolpoint` 的**向量**速度区间。
    /// ⚠ 存成 `Value` 而不是 `f32`：后者的 `speedmin`/`speedmax` 是 **vec3**（`"0 10 0"`），
    /// 用标量反序列化会把向量串截成第一个分量（0）⇒ 速度全丢。标量取值走 `num_of(..)`，
    /// 与旧的 `de_f32_lenient`（取首个分量）逐位同值 ⇒ 对已有场景无行为变化。
    pub speedmin: serde_json::Value,
    pub speedmax: serde_json::Value,
    #[serde(default, deserialize_with = "de_f32_lenient")]
    pub scale: f32,
    /// `rotationrandom` / `angularvelocityrandom` / `velocityrandom` 用：
    /// `random = rand^exponent` 再 lerp(min,max)（早期实现 `GenRandom`，）。
    #[serde(default, deserialize_with = "de_f32_lenient")]
    pub exponent: f32,
    // ── `mapsequencearoundcontrolpoint`（WE 编辑器文案：'Place each particle around a certain
    // control point in sequence.'；字段名/默认值见 早期实现  +
    // linux-WE `ObjectParser.cpp:668-672`）──
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub controlpoint: Option<f32>,
    /// 环上均匀分布的槽位数（WE 里可以是小数，如 3.02 / 2.2；早期实现用 `count` 当除数）。
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub count: Option<f32>,
    // ── `mapsequencebetweencontrolpoints`（把粒子按序号摆在 CP0→CP1 之间）──
    /// 位域：bit1（值 2）在实测数据里等价于镜像往返。
    #[serde(default, deserialize_with = "de_f32_lenient")]
    pub flags: f32,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub controlpointstart: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub controlpointend: Option<f32>,
    #[serde(default, deserialize_with = "de_string_lenient")]
    pub limitbehavior: String,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub arcamount: Option<f32>,
    #[serde(default, deserialize_with = "de_string_lenient")]
    pub arcdirection: String,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub sizereductionamount: Option<f32>,
    /// 环绕角度的区间（比例，默认 `0 1` ⇒ 一整圈）。
    #[serde(default, deserialize_with = "de_string_lenient")]
    pub bounds: String,
    /// 环绕轴（默认 `0 0 1`）。
    #[serde(default, deserialize_with = "de_string_lenient")]
    pub axis: String,
    // ── 音频响应（与 emitter 同名字段；本机用在 `turbulentvelocityrandom` 上）──
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub audioprocessingmode: Option<f32>,
    #[serde(default, deserialize_with = "de_string_lenient")]
    pub audioprocessingbounds: String,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub audioprocessingexponent: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub audioprocessingfrequencystart: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub audioprocessingfrequencyend: Option<f32>,
    /// `turbulentvelocityrandom` 的 `offset`（噪声场相位偏移，早期实现 `TurbulentRandom.offset`
    /// 默认 0）。⚠ 本机实测这个键是**浮点**（`ember_small.json` 的 `-0.5`、
    /// `leaves5.json` 的 `3`）⇒ 必须宽容解析成数字，声明成字符串会让整份预设解析失败。
    #[serde(default, deserialize_with = "de_f32_lenient")]
    pub offset: f32,
    /// `positionoffsetrandom` 的最大抖动距离（缺省 0 ⇒ 不抖动）。
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub distance: Option<f32>,
    // ── `hsvcolorrandom`（色相是**归一化 0..1**，不是角度：WE 的缺省
    // huemin=0 / huemax=1 / huesteps=6 / satmin=0.5 /
    // satmax=1 / valmin=0.5 / valmax=1）──
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub huemin: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub huemax: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub huesteps: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub saturationmin: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub saturationmax: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub valuemin: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub valuemax: Option<f32>,
    /// `colorlist` 的调色板：字符串 `"r g b"` 或三元数组（0..1 或 0..255）。
    #[serde(default)]
    pub colors: serde_json::Value,
    // ── `remapinitialvalue` / `remapvalue` 共用字段（WE 的 remap 词汇）──
    #[serde(default, deserialize_with = "de_string_opt_lenient")]
    pub input: Option<String>,
    #[serde(default, deserialize_with = "de_string_opt_lenient")]
    pub output: Option<String>,
    #[serde(default, deserialize_with = "de_string_opt_lenient")]
    pub operation: Option<String>,
    #[serde(default)]
    pub inputrangemin: Option<f32>,
    #[serde(default)]
    pub inputrangemax: Option<f32>,
    #[serde(default)]
    pub outputrangemin: serde_json::Value,
    #[serde(default)]
    pub outputrangemax: serde_json::Value,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub inputcontrolpoint0: Option<f32>,
    // ── `turbulentvelocityrandom` 的其余字段（此前**整组都没有** ⇒ 初速恒 0）
    // `turbulentvelocityrandom` 那一臂的长注释）──
    /// 方向基：`forward` = "噪声锥"的中心方向，默认 **`0 1 0`（向上）**
    /// （早期实现 `TurbulentRandom.forward {0,1,0}`；linux-WE `ObjectParser.cpp:664` 同）。
    #[serde(default, deserialize_with = "de_string_lenient")]
    pub forward: String,
    /// 旋转轴。WE 的键名**两个**：`right`（早期实现 `ReadFromJson` 把它写进 `normal`；
    /// linux-WE 用 `it.user("right", …)`）与 `normal`（早期实现也认）。默认 **`0 0 1`**。
    #[serde(default, deserialize_with = "de_string_lenient")]
    pub right: String,
    #[serde(default, deserialize_with = "de_string_lenient")]
    pub normal: String,
    /// 噪声场的推进速度（早期实现默认 1）：每 spawn 把采样点沿方向推 `0.005 × timescale`。
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub timescale: Option<f32>,
    /// 每 spawn 抽的相位区间（早期实现默认 `0 .. 0.1`）。
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub phasemin: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub phasemax: Option<f32>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct Operator {
    pub name: String,
    // ── `remapvalue` 的字段（WE 2.8.42 的缺省：operation "multiply" /
    // input "lifetimefraction" / output "size" /
    // inputcomponent+outputcomponent "all" / transformfunction "none" /
    // transforminputscale 2.0 / transformoctaves 3 / 两个 range 0..1 /
    // 控制点 0/1；另补 `flags=1`）──
    #[serde(default, deserialize_with = "de_string_opt_lenient")]
    pub input: Option<String>,
    #[serde(default, deserialize_with = "de_string_opt_lenient")]
    pub output: Option<String>,
    #[serde(default, deserialize_with = "de_string_opt_lenient")]
    pub operation: Option<String>,
    #[serde(default, deserialize_with = "de_string_opt_lenient")]
    pub inputcomponent: Option<String>,
    #[serde(default, deserialize_with = "de_string_opt_lenient")]
    pub outputcomponent: Option<String>,
    #[serde(default, deserialize_with = "de_string_opt_lenient")]
    pub transformfunction: Option<String>,
    /// 区间是 **vec3**（数值 = 三个分量同值；字符串/数组按分量解析）。
    #[serde(default)]
    pub inputrangemin: serde_json::Value,
    #[serde(default)]
    pub inputrangemax: serde_json::Value,
    #[serde(default)]
    pub outputrangemin: serde_json::Value,
    #[serde(default)]
    pub outputrangemax: serde_json::Value,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub inputcontrolpoint0: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub inputcontrolpoint1: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub outputcontrolpoint0: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub outputcontrolpoint1: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub transforminputscale: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub transformoctaves: Option<f32>,
    pub gravity: String,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub drag: Option<f32>,
    /// `angularmovement` 的角加速度（"x y z"，WE 默认 0）。
    pub force: String,
    /// `alphafade` 的两个**归一化寿命位置**阈值（0..1，不是秒）：`fadeintime` =
    /// 淡入结束处、`fadeouttime` = 淡出开始处。三份参照的缺省都是 0.5（早期实现
    /// 、linux-WE `ObjectParser.cpp:691`、
    /// wallpaper-scene-renderer「alphafade」一节）。用 `Option` 才能区分"键缺失"
    /// 与"写了 0"：缺席 ⇒ 0.5；显式 `fadeintime:0` = 不淡入；显式
    /// `fadeouttime:0` = 从出生就开始淡出；`fadeouttime:1` = 不淡出。
    /// `WE_PARTICLE_ALPHA_DEFAULTS=0` 回到旧口径（缺失 ⇒ 0）。
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub fadeintime: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub fadeouttime: Option<f32>,
    // ⚠ 这一组字段被 `oscillateposition` / `oscillatealpha` 共用（WE 的 JSON 键名一样），
    // 但两个算子的**默认值不同**（WE 的 `oscillateposition.frequencymax=5`、
    // `oscillatealpha.frequencymax=10`）⇒ 这里存 `Option`，由各算子自己决定兜底
    // （`null`/缺省 与 显式的 0 在 WE 里语义不同，不能一律当 0）。
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub frequencymin: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub frequencymax: Option<f32>,
    pub mask: String,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub scalemin: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub scalemax: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub phasemin: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub phasemax: Option<f32>,
    /// `turbulence` 的噪声尺度（早期实现默认 0.01）。
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub scale: Option<f32>,
    /// `turbulence` 的噪声场变化速度（早期实现默认 20）。
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub timescale: Option<f32>,
    /// `turbulence` 的湍流速度区间（早期实现默认 500/1000）。
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub speedmin: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub speedmax: Option<f32>,
    /// `capvelocity` 的速度上限（wallpaper-scene-renderer 缺省 100）。
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub maxspeed: Option<f32>,
    /// `reducemovementnearcontrolpoint` 的减速强度（内/外半径处；WE 字段名）。
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub reductioninner: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub reductionouter: Option<f32>,
    // ── `colorchange` / `sizechange` 用（WE 里同一字段既可能是数字也可能是 "r g b" 串 / 数字串）──
    #[serde(default)]
    pub startvalue: Option<serde_json::Value>,
    #[serde(default)]
    pub endvalue: Option<serde_json::Value>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub starttime: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub endtime: Option<f32>,
    // ══ 本次新增：`controlpointattract` / `vortex` / `boids` / `collisionquad` /
    // `oscillatesize`（后者的字段与 `oscillatealpha` 完全同名，已在上面）══════════
    /// 这些算子共用的控制点选择器（`controlpoint`，缺省 0）。
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub controlpoint: Option<f32>,
    /// `flags` 位域，逐算子含义不同（见各实现注释）。**注意 `boids`/`vortex` 都用它**。
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub flags: Option<f32>,
    /// `controlpointattract` 的作用半径（WE 默认 512，linux-WE 默认 1000）。
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub threshold: Option<f32>,
    /// `maintaindistancetocontrolpoint` 要保持的距离（缺省 100）。
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub distance: Option<f32>,
    /// `maintaindistancetocontrolpoint` 的弹簧强度；0 ⇒ 硬贴到球面上。
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub variablestrength: Option<f32>,
    /// `controlpointattract` 的偏移（相对控制点中心，默认 (0,0,0)）。
    #[serde(default, deserialize_with = "de_string_lenient")]
    pub origin: String,
    /// `vortex` 的旋转轴（默认 (0,0,1)）。
    #[serde(default, deserialize_with = "de_string_lenient")]
    pub axis: String,
    /// `vortex` 的偏移（相对控制点中心）。⚠ 与 `emitter.origin` 不是一回事。
    #[serde(default, deserialize_with = "de_string_lenient")]
    pub offset: String,
    /// `vortex` 的速度环带（`distanceinner`/`distanceouter` 之间线性插值 `speedinner→speedouter`）。
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub distanceinner: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub distanceouter: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub speedinner: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub speedouter: Option<f32>,
    /// `vortex` 的环带模式（`flags & 4`）参数。
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub ringradius: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub ringwidth: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub ringpulldistance: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub ringpullforce: Option<f32>,
    /// `vortex` 的向心力（`flags & 2` = maintain distance）。
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub centerforce: Option<f32>,
    // ── `boids`（WE 编辑器文案：'Groups close particles and matches their velocity while still
    // keeping a minimum distance between particles.'）──
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub alignmentfactor: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub cohesionfactor: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub separationfactor: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub neighborthreshold: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub separationthreshold: Option<f32>,
    // ── `collisionquad`（WE 编辑器文案 'Collision rectangle'：'Collides particles against a
    // rectangle of limited size and only from one side.'）──
    /// 矩形尺寸 `"w h"`（场景单位）。
    #[serde(default, deserialize_with = "de_string_lenient")]
    pub size: String,
    /// `"slide"` / `"bounce"` / `"stop"` / `"kill"`（WE 编辑器的 Collision behavior）。
    #[serde(default, deserialize_with = "de_string_opt_lenient")]
    pub collisionbehavior: Option<String>,
    /// `collisionsphere` 的碰撞半径（缺省 100）。
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub radius: Option<f32>,
    /// `collisionplane` 的平面方程 `a b c d`（缺省 `0 1 0 0`）。
    #[serde(default, deserialize_with = "de_string_lenient")]
    pub plane: String,
    /// 碰撞反弹系数（plane/sphere 的 bounce；缺省 1.0）。
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub bouncefactor: Option<f32>,
    /// `collisionbox` / `collisionbounds` 的半尺寸（缺省 `1024 1024 256`）。
    #[serde(default, deserialize_with = "de_string_lenient")]
    pub halfsize: String,
    /// `collisionbox` / `collisionbounds` 的反弹恢复系数（缺省 1.0）。
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub restitution: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub stoprotationoncollision: Option<f32>,
    // ── 音频响应（`turbulence` / `vortex` 的 `audioprocessing*`；linux-WE
    // `ObjectParser.cpp:713-730` 逐个给出默认值）──
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub audioprocessingmode: Option<f32>,
    #[serde(default, deserialize_with = "de_string_lenient")]
    pub audioprocessingbounds: String,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub audioprocessingexponent: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub audioprocessingfrequencystart: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub audioprocessingfrequencyend: Option<f32>,
    /// `controlpointattract` 的 `blendinstart`（本机 0 处出现；语义见 [`Blend`]）。
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub blendinstart: Option<f32>,
    /// 本次补齐：算子 blend-in/out 的**另外三个**字段（WE 编辑器 Blend-in end /
    /// Blend-out start / Blend-out end，见 [`Blend`]）。以前只解析了 `blendinstart`。
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub blendinend: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub blendoutstart: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub blendoutend: Option<f32>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct Renderer {
    pub name: String,
    #[serde(default, deserialize_with = "de_f32_lenient")]
    pub length: f32,
    #[serde(default, deserialize_with = "de_f32_lenient")]
    pub maxlength: f32,
    /// `spritetrail` 的拖尾最短长度（WE/linux-WE 默认 0）。
    #[serde(default, deserialize_with = "de_f32_lenient")]
    pub minlength: f32,
    /// `rope` 的细分段数（只有 `rope` 读它；早期实现
    /// 缺省 **3**、`ropetrail` 强制 **1**）。保留 `Option` 是为了区分"没写"
    /// 与"显式写 0"（官方 lightning 预设就显式写 0 = 不细分）。
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub subdivision: Option<f32>,
    /// `ropetrail` 的拖尾采样点数（早期实现缺省 **4**，
    /// 钳到 1..=256 —— 与 WE 的 `AssetLibrary` 同界）。
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub segments: Option<f32>,
    /// `rope` 的 UV 平滑开关（WE 数据里有，但官方 `genericropeparticle` 的两种
    /// 展开路径都没读它；保留原值不做任何事）。
    #[serde(default)]
    pub uvsmoothing: bool,
}

/// WE 的两种绳索渲染器（`renderer[0].name`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RopeKind {
    /// `rope`：把**同一条序列**里的存活粒子按出生序连成一条带子（闪电/电弧）。
    Rope,
    /// `ropetrail`：每颗粒子按自己的**位置历史**拉出一条带子（水流/拖尾）。
    RopeTrail,
}

/// `renderer[0]` 归一化后的绳索参数。
#[derive(Debug, Clone, Copy)]
pub struct RopeCfg {
    pub kind: RopeKind,
    /// `rope` 的分组大小 = `mapsequencebetweencontrolpoints.count`
    /// （早期实现 `ParticleSpawnInstruction::SequenceCount`，`ParticleRawGenerator.cpp:377`：
    /// `group = spawn_sequence / count`）。`None` = 全部存活粒子一组。
    pub sequence_count: Option<u32>,
    /// `ropetrail` 的拖尾时长（秒，缺省 0.05）。
    pub length: f32,
    /// `ropetrail` 的采样点数（= 历史容量，缺省 4，1..=256）。
    pub segments: u32,
    /// 采样间隔 = `length / segments`（秒）。
    pub interval: f32,
    /// `rope` 的细分段数（几何 shader 路径用；本实现按 CPU 展开，不读）。
    pub subdivision: i32,
}

/// 事件子层的三种触发方式（`children[].type`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    /// `eventspawn`：父粒子出生时创建子发射器实例（用完即独立）。
    Spawn,
    /// `eventfollow`：实例跟随父粒子，持续按子预设的 rate 发射。
    Follow,
    /// `eventdeath`：父粒子死亡时在死亡位置创建实例。
    Death,
}

/// 一个父粒子的**事件快照**（`inheritinitialvaluefromevent` / `inheritvaluefromevent`
/// 读取的字段；早期实现 `ParticleInstance` 的 GetEventParentParticle 对应物）。
/// `alpha` 是本层 alpha 的近似（真实 alpha 由 alphafade 等渲染期算子决定）。
#[derive(Debug, Clone, Copy)]
pub struct EventSnap {
    pub id: u64,
    pub pos: [f32; 3],
    pub vel: [f32; 3],
    pub color: [f32; 3],
    pub size: f32,
    pub alpha: f32,
    pub rot: [f32; 3],
    pub light: [f32; 3],
    pub ang_vel: [f32; 3],
}

/// `inheritinitialvaluefromevent` / `inheritvaluefromevent` 的编译结果。
#[derive(Debug, Clone, Copy)]
struct InheritCfg {
    /// 0 set、1 multiply、2 add（WE 的输出糖表：set*/multiply*/add*）。
    op: u8,
    /// 0 color、1 color+opacity、2 opacity、3 velocity、4 size、5 rotation、
    /// 6 angularvelocity。
    target: u8,
    blend: Option<Blend>,
}

impl InheritCfg {
    /// WE 的输出糖表（14 项）。
    fn from_input(input: &str) -> Option<(u8, u8)> {
        Some(match input.trim().to_ascii_lowercase().as_str() {
            "setcolor" => (0, 0),
            "multiplycolor" => (1, 0),
            "setopacity" => (0, 2),
            "multiplyopacity" => (1, 2),
            "setcoloropacity" => (0, 1),
            "multiplycoloropacity" => (1, 1),
            "setvelocity" => (0, 3),
            "addvelocity" => (2, 3),
            "setsize" => (0, 4),
            "multiplysize" => (1, 4),
            "setrotation" => (0, 5),
            "addrotation" => (2, 5),
            "setangularvelocity" => (0, 6),
            "addangularvelocity" => (2, 6),
            _ => return None,
        })
    }
}

/// 预设的 `children[]` 条目（WE 的**子粒子系统**）。
///
/// `type` 缺省 = `static`：在**父对象原点**建一个子实例、按子预设自己的 `rate` 持续发射
/// （早期实现的 `type{"static"}` +
/// 的 STATIC 分支只建 1 个实例）。`eventspawn` / `eventfollow` / `eventdeath`（每颗父粒子
/// 生成一个子实例并跟随/死亡释放）**尚未实现** —— 见 `lib.rs` 里建子层处的注释。
#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct ParticleChild {
    #[serde(default, deserialize_with = "de_f32_lenient")]
    pub id: f32,
    pub name: String,
    /// `"static"` / `"eventspawn"` / `"eventfollow"` / `"eventdeath"`（空 = static）。
    #[serde(default, deserialize_with = "de_string_lenient")]
    pub r#type: String,
    #[serde(default, deserialize_with = "de_f32_lenient")]
    pub maxcount: f32,
}

impl ParticleChild {
    /// 本实现只支持 `static`（缺省也算 static）；`event*` 型返回 false。
    pub fn is_static(&self) -> bool {
        matches!(self.r#type.as_str(), "" | "static")
    }

    /// `eventspawn` / `eventfollow` / `eventdeath`（其它值 = `None`）。
    pub fn event_kind(&self) -> Option<EventKind> {
        match self.r#type.as_str() {
            "eventspawn" => Some(EventKind::Spawn),
            "eventfollow" => Some(EventKind::Follow),
            "eventdeath" => Some(EventKind::Death),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct ParticlePreset {
    pub emitter: Vec<Emitter>,
    pub initializer: Vec<Init>,
    pub operator: Vec<Operator>,
    pub renderer: Vec<Renderer>,
    /// 子粒子系统（静态型在本仓已实现，见 [`ParticleChild`]）。
    /// ⚠ 必须走宽容解析：WE 的预设里 `"children": null` 是**常态**（`fog1.json` /
    /// `emberglow_small.json` 都写了 null）—— 直接用 `Vec` + `#[serde(default)]` 会在 null
    /// 上硬错，整条预设解析失败（实测：Gaze 的 `Fog 1` 整层消失）。
    #[serde(default, deserialize_with = "de_children_lenient")]
    pub children: Vec<ParticleChild>,
    /// 预设自己的作者颜色（`particles/*.json` 顶层的 `color`，如 `"1 0.5 0"`）。
    /// 继承链的第 ② 层；保留原始 JSON —— WE 里这个键可能是 `"r g b"`、`[r,g,b]`
    /// 或 `{"value":…}` 绑定对象，交给 `json_color_rgb` 统一解析。
    #[serde(default)]
    pub color: Option<serde_json::Value>,
    /// 预设自己的 `tint`（与 `color` 同义，WE 两个键名都出现过）。
    #[serde(default)]
    pub tint: Option<serde_json::Value>,
    /// 预设级控制点（最多 8 个槽位，按 `id` 索引）。
    #[serde(default, deserialize_with = "de_cp_list")]
    pub controlpoint: Vec<ControlPoint>,
    pub material: String,
    #[serde(default, deserialize_with = "de_f32_lenient")]
    pub maxcount: f32,
    #[serde(default, deserialize_with = "de_f32_lenient")]
    pub sequencemultiplier: f32,
    #[serde(default, deserialize_with = "de_f32_lenient")]
    pub starttime: f32,
    /// `"randomframe"` / `"sequence"` / null（WE 的精灵表播放模式）。
    #[serde(default, deserialize_with = "de_string_opt_lenient")]
    pub animationmode: Option<String>,
    /// 预设级 `flags`。**位 2（值 4）= 3D 粒子**：`flags & 4 == 0` 时粒子是 2D 的，
    /// 参照实现会把方向投影到 XY 平面再归一化（linux-WE `CParticle.cpp:903-910`）。
    /// 本机 17 条全部 `flags: 0`（= 2D），但这条语义影响初速方向，实现里按数据判断。
    #[serde(default, deserialize_with = "de_f32_lenient")]
    pub flags: f32,
}

impl ParticlePreset {
    /// WE 的 `spritetrail` 渲染器参数：`(length, maxlength, minlength)`；
    /// `None` = 不是拖尾渲染器（= 普通 `sprite` billboard）。
    /// 默认值照 linux-WE `ObjectParser::parseParticleRenderer`（length 0.05 / maxlength 10 / minlength 0）。
    pub fn trail(&self) -> Option<[f32; 3]> {
        let r = self.renderer.first()?;
        if r.name != "spritetrail" {
            return None;
        }
        Some([
            if r.length != 0.0 { r.length } else { 0.05 },
            if r.maxlength != 0.0 { r.maxlength } else { 10.0 },
            r.minlength,
        ])
    }

    /// `rope` / `ropetrail` 渲染器参数（`None` = 不是绳索渲染器）。
    ///
    /// 依据（Windows/早期实现）：
    /// * 材质 shader 在 `parseParticleRenderer` 里被**强制换成** `genericropeparticle`
    ///   （早期实现）；
    /// * `rope` 只读 `subdivision`（缺省 3；`ropetrail` 强制 1）；
    /// * `ropetrail` 读 `length`（缺省 0.05 秒）与 `segments`（缺省 4，1..=256），
    ///   采样间隔 = `length / segments`（早期实现）。
    pub fn rope(&self) -> Option<RopeCfg> {
        let r = self.renderer.first()?;
        let kind = match r.name.as_str() {
            "rope" => RopeKind::Rope,
            "ropetrail" => RopeKind::RopeTrail,
            _ => return None,
        };
        let segments = r
            .segments
            .filter(|v| v.is_finite())
            .map(|v| v.round() as i64)
            .unwrap_or(4)
            .clamp(1, 256) as u32;
        let length = if r.length.is_finite() && r.length > 0.0 {
            r.length
        } else {
            0.05
        };
        Some(RopeCfg {
            kind,
            sequence_count: None,
            length,
            segments,
            interval: length / segments as f32,
            subdivision: if kind == RopeKind::RopeTrail {
                1
            } else {
                r.subdivision
                    .filter(|v| v.is_finite())
                    .map(|v| v.round() as i32)
                    .unwrap_or(3)
                    .max(0)
            },
        })
    }

    /// `animationmode == "randomframe"` ⇒ 每颗粒子固定在一帧（早期实现 `ParticleAnimationMode::RANDOMONE`）。
    pub fn random_frame(&self) -> bool {
        self.animationmode.as_deref() == Some("randomframe")
    }

    /// 是不是 **SEQUENCE** 动画（`animationmode` 缺失 / `null` / `"sequence"` /
    /// 其它任何值都算；只有 `"randomframe"` 不是）。
    ///
    /// 依据 早期实现
    /// `ToAnimMode`：只有 `"randomframe"` 映射到 `RANDOMONE`，`"sequence"` **和
    /// 其它所有值（含空串/缺失 ⇒ JSON `null`）**都映射到 `SEQUENCE`。
    /// ⚠ 以前这里只认 `"sequence"` ⇒ `animationmode:null` 的雾（fog1/bubbles2 等）
    /// 漏掉 `SPRITESHEETBLEND` ⇒ 64 帧雾在 30 fps 下逐帧硬跳，肉眼「一卡一卡」。
    pub fn sequence_frame(&self) -> bool {
        !self.random_frame()
    }

    /// `flags` 的 **bit 1（值 2）= `spritenoframeblending`**：关掉精灵表相邻帧混合。
    /// 出处：早期实现（`wordspace=0` / `spritenoframeblending=1`，
    /// 位值 `1<<1 = 2`）。`animationmode:"sequence"` 且该位为 0 时，WE 会给材质加
    /// `SPRITESHEETBLEND=1`，片元对相邻两帧
    /// 按 `v_TexCoordBlend` 插值 —— 否则 64 帧烟雾在 25 fps 下每次跳 1~2 帧，肉眼就是"一顿一顿"。
    pub fn no_frame_blending(&self) -> bool {
        (self.flags as i32) & 2 != 0
    }

    /// 第一个 emitter 的**局部** origin（未乘对象 scale）。`lib.rs` 用它做
    /// `WE_PARTICLE_EMITTER_SCALE` 的作用域判断（乘 scale 会不会把发射点推出画布）。
    pub fn first_emitter_origin(&self) -> [f32; 3] {
        self.emitter
            .first()
            .map(|e| v3(&e.origin, [0.0, 0.0, 0.0]))
            .unwrap_or([0.0, 0.0, 0.0])
    }
}

/// 场景对这个粒子对象做的覆盖（`instanceoverride`）
/// ⚠ **每个字段都可能是绑定对象** `{"user":"<属性>","value":…}`（早期实现 `ParticleInstanceoverride`
/// 对 alpha/count/lifetime/rate/speed/size/brightness/color/colorn **逐个**支持绑定，
/// 见 `ParticleObject.cppm:162-196`）。所以这里一律走宽容反序列化：类型不匹配不再是硬错
/// 否则「一个字段是对象」= 整个 override 丢光（`2080534540` 的雨就是这样：
/// 它的 `count` 是 `{"user":"_6","value":0.95}`，于是作者给的 `size 0.68 / speed 0.78`
/// 一条都没生效）。
#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct InstanceOverride {
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub alpha: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub rate: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub count: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub lifetime: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub size: Option<f32>,
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub speed: Option<f32>,
    /// 颜色覆盖（归一化 0..1），形如 `"0.62 0.89 0.95"`（也可能是绑定对象 / 三元数组）。
    /// **语义是替换**（不是乘子）：早期实现 `ApplyColorOverride` 与
    /// wallpaper-scene-renderer 都在初始化之后直接把粒子色设成该值；WE 编辑器里
    /// 这个字段就是实例的“颜色”。Ice 的 `Light shafts 0` 预设 `colorrandom` 是暖黄
    /// （110~170, 92~110, 20~40），场景用 `colorn 0.753` 灰色把它盖成中性白 ——
    /// 旧实现按乘子算 ⇒ 光束一直是黄的（用户报的"窗口光线成了黄色"）。
    /// 与 [`Self::color`] 互斥，`color` 优先（早期实现的 if/else 口径）。
    #[serde(default, deserialize_with = "de_string_opt_lenient")]
    pub colorn: Option<String>,
    /// 颜色覆盖（0..255，WE 的 `color` 写法）。语义同样是**替换**，换算时 ÷255。
    #[serde(default, deserialize_with = "de_string_opt_lenient")]
    pub color: Option<String>,
    /// 实例亮度（WE 的 `brightness`，缺省 1）。早期实现在初始化后把颜色乘上它。
    #[serde(default, deserialize_with = "de_f32_opt_lenient")]
    pub brightness: Option<f32>,
    // ── 本次：对象级**控制点覆盖** `controlpoint0`..`controlpoint7` ─────────────────
    /// WE 编辑器里每个粒子对象实例都能单独拖 8 个控制点的坐标，写进
    /// `instanceoverride.controlpointN`（本机 `1931934283` 6 处、`2861113973` 2 处、
    /// `3571777169` 4 处）。语义：见 [`ParticleSystem::new`]（早期实现
    ///  的 `UpdateControlpoints`）。
    #[serde(default, rename = "controlpoint0", deserialize_with = "de_vec3_opt_lenient")]
    pub controlpoint0: Option<[f32; 3]>,
    #[serde(default, rename = "controlpoint1", deserialize_with = "de_vec3_opt_lenient")]
    pub controlpoint1: Option<[f32; 3]>,
    #[serde(default, rename = "controlpoint2", deserialize_with = "de_vec3_opt_lenient")]
    pub controlpoint2: Option<[f32; 3]>,
    #[serde(default, rename = "controlpoint3", deserialize_with = "de_vec3_opt_lenient")]
    pub controlpoint3: Option<[f32; 3]>,
    #[serde(default, rename = "controlpoint4", deserialize_with = "de_vec3_opt_lenient")]
    pub controlpoint4: Option<[f32; 3]>,
    #[serde(default, rename = "controlpoint5", deserialize_with = "de_vec3_opt_lenient")]
    pub controlpoint5: Option<[f32; 3]>,
    #[serde(default, rename = "controlpoint6", deserialize_with = "de_vec3_opt_lenient")]
    pub controlpoint6: Option<[f32; 3]>,
    #[serde(default, rename = "controlpoint7", deserialize_with = "de_vec3_opt_lenient")]
    pub controlpoint7: Option<[f32; 3]>,
}

impl InstanceOverride {
    /// 第 `i`（0..8）号槽位的对象级控制点覆盖。
    pub fn cp_override(&self, i: usize) -> Option<[f32; 3]> {
        match i {
            0 => self.controlpoint0,
            1 => self.controlpoint1,
            2 => self.controlpoint2,
            3 => self.controlpoint3,
            4 => self.controlpoint4,
            5 => self.controlpoint5,
            6 => self.controlpoint6,
            7 => self.controlpoint7,
            _ => None,
        }
    }
    /// 任意一个槽位有覆盖？
    pub fn has_cp_override(&self) -> bool {
        (0..8).any(|i| self.cp_override(i).is_some())
    }

    /// 颜色覆盖（**替换**语义，0..1）：`color`（0..255）优先，其次 `colorn`（0..1）。
    /// 依据：早期实现的 if/else + `ParticleModify.h::ApplyColorOverride`
    /// （`InitColor(...)` 直接写值）；wallpaper-scene-renderer 同。linux-WE 把它当乘子，
    /// 与另外两份参照和官方引擎参考表现（Ice 光束中性白）不符。
    pub fn color_override(&self) -> Option<[f32; 3]> {
        if let Some(s) = self.color.as_deref() {
            let c = v3(s, [255.0, 255.0, 255.0]);
            Some([c[0] / 255.0, c[1] / 255.0, c[2] / 255.0])
        } else {
            self.colorn.as_deref().map(|s| v3(s, [1.0, 1.0, 1.0]))
        }
    }
}


fn v3(s: &str, default: [f32; 3]) -> [f32; 3] {
    let p: Vec<f32> = s.split_whitespace().filter_map(|x| x.parse().ok()).collect();
    if p.len() >= 3 {
        [p[0], p[1], p[2]]
    } else {
        default
    }
}

fn v2f(v: &serde_json::Value, default: [f32; 2]) -> [f32; 2] {
    match v {
        serde_json::Value::Number(n) => {
            let x = n.as_f64().unwrap_or(0.0) as f32;
            [x, x]
        }
        serde_json::Value::String(s) => {
            let p: Vec<f32> = s.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            if p.len() >= 2 {
                [p[0], p[1]]
            } else if p.len() == 1 {
                [p[0], p[0]]
            } else {
                default
            }
        }
        _ => default,
    }
}

fn v3j(v: &serde_json::Value, default: [f32; 3]) -> [f32; 3] {
    match v {
        serde_json::Value::Number(n) => {
            let x = n.as_f64().unwrap_or(0.0) as f32;
            [x, x, x]
        }
        serde_json::Value::String(s) => v3(s, default),
        _ => default,
    }
}

/// 极简随机（xorshift）—— 确定性，单测才好写
#[derive(Clone)]
struct Rng(u32);

// ── Perlin 噪声 + curl noise（`turbulence` 算子的地基）──────────────────────────
// 出处：`linux-wallpaperengine/src/WallpaperEngine/Render/Utils/NoiseUtils.h`
// （标准 Ken Perlin 的 perm/grad + 用三个不同 offset 采样成 vec3 + 中心差分求 curl）。
// WE 自己的噪声是引擎内部的 ⇒ 照参照实现**同一套**公式与同一张 perm 表照抄，
// 保证噪声的量级与形态一致（这台机器上没法拿 WE 逐位对比噪声）。
const PERLIN_PERM: [u8; 256] = [
    151, 160, 137, 91, 90, 15, 131, 13, 201, 95, 96, 53, 194, 233, 7, 225,
    140, 36, 103, 30, 69, 142, 8, 99, 37, 240, 21, 10, 23, 190, 6, 148,
    247, 120, 234, 75, 0, 26, 197, 62, 94, 252, 219, 203, 117, 35, 11, 32,
    57, 177, 33, 88, 237, 149, 56, 87, 174, 20, 125, 136, 171, 168, 68, 175,
    74, 165, 71, 134, 139, 48, 27, 166, 77, 146, 158, 231, 83, 111, 229, 122,
    60, 211, 133, 230, 220, 105, 92, 41, 55, 46, 245, 40, 244, 102, 143, 54,
    65, 25, 63, 161, 1, 216, 80, 73, 209, 76, 132, 187, 208, 89, 18, 169,
    200, 196, 135, 130, 116, 188, 159, 86, 164, 100, 109, 198, 173, 186, 3, 64,
    52, 217, 226, 250, 124, 123, 5, 202, 38, 147, 118, 126, 255, 82, 85, 212,
    207, 206, 59, 227, 47, 16, 58, 17, 182, 189, 28, 42, 223, 183, 170, 213,
    119, 248, 152, 2, 44, 154, 163, 70, 221, 153, 101, 155, 167, 43, 172, 9,
    129, 22, 39, 253, 19, 98, 108, 110, 79, 113, 224, 232, 178, 185, 112, 104,
    218, 246, 97, 228, 251, 34, 242, 193, 238, 210, 144, 12, 191, 179, 162, 241,
    81, 51, 145, 235, 249, 14, 239, 107, 49, 192, 214, 31, 181, 199, 106, 157,
    184, 84, 204, 176, 115, 121, 50, 45, 127, 4, 150, 254, 138, 236, 205, 93,
    222, 114, 67, 29, 24, 72, 243, 141, 128, 195, 78, 66, 215, 61, 156, 180,
];

/// C++ 那张表是 512 项（256 重复一遍）⇒ 这里统一用 `& 255` 取，等价。
#[inline]
fn perm_at(i: usize) -> usize {
    PERLIN_PERM[i & 255] as usize
}

#[inline]
fn perlin_grad(hash: u8, x: f32, y: f32, z: f32) -> f32 {
    match hash & 0xF {
        0x0 => x + y,
        0x1 => -x + y,
        0x2 => x - y,
        0x3 => -x - y,
        0x4 => x + z,
        0x5 => -x + z,
        0x6 => x - z,
        0x7 => -x - z,
        0x8 => y + z,
        0x9 => -y + z,
        0xA => y - z,
        0xB => -y - z,
        0xC => y + x,
        0xD => -y + z,
        0xE => y - x,
        _ => -y - z, // 0xF（C++ 里 0xD/0xF 与 0x9/0xB 重复，照抄）
    }
}

#[inline]
fn perlin_ease(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

#[inline]
fn lerpf(t: f32, a: f32, b: f32) -> f32 {
    a + t * (b - a)
}

#[inline]
fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
fn len3(a: [f32; 3]) -> f32 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

/// 单位化；零向量（或近零）退回 `fallback`（参照实现都是这么处理的）。
#[inline]
fn unit3(v: [f32; 3], fallback: [f32; 3]) -> [f32; 3] {
    let l = len3(v);
    if l > 1e-6 {
        [v[0] / l, v[1] / l, v[2] / l]
    } else {
        fallback
    }
}

/// 绕过 `axis`（**单位**向量）旋转 `v` 角 `a` 弧度（Rodrigues 公式）。
/// `turbulentvelocityrandom` 的初速方向就是 `AngleAxis(angle*scale*0.5 + offset, normal) × forward`
/// （早期实现；linux-WE `CParticle.cpp:891-900` 同型）。
#[inline]
fn rot_about(v: [f32; 3], axis: [f32; 3], a: f32) -> [f32; 3] {
    let (s, c) = a.sin_cos();
    let k = cross3(axis, v);
    let d = dot3(axis, v);
    [
        v[0] * c + k[0] * s + axis[0] * d * (1.0 - c),
        v[1] * c + k[1] * s + axis[1] * d * (1.0 - c),
        v[2] * c + k[2] * s + axis[2] * d * (1.0 - c),
    ]
}

/// `turbulentvelocityrandom` 的速度区间**缺省**（两份参照**逐值一致**）：
/// linux-WE `ObjectParser.cpp:660-661` = `it.user("speedmin", …, 100.0f)` / `250.0f`；
/// 早期实现  = `TurbulentRandom{speedmin 100.0f, speedmax 250.0f}`。
/// ⚠ 缺省的 100..250 与**显式写 `0`** 语义完全不同（后者是"没有初速"）——
/// 这正是 `ember.json` / `ember_small.json` / `Stars_copy1.json` 等预设里那个键
/// **整组不写**的原因，也是"Ember 一层一个像素都看不见"的真根因（见 `spawn` 那一臂）。
const TVR_SPEEDMIN_DEFAULT: f32 = 100.0;
const TVR_SPEEDMAX_DEFAULT: f32 = 250.0;

/// `vortex` 的切向速度随半径的插值（linux-WE `CParticle.cpp:1392-1431`；
/// 早期实现 `VortexSpeedAtDistance`逐项等价，只有 `+0.1` 的位置一样）。
#[inline]
fn vortex_speed_cfg(v: &VortexCfg, distance: f32) -> f32 {
    let mid = v.distance_outer - v.distance_inner + 0.1;
    if mid < 0.0 || distance < v.distance_inner {
        v.speed_inner
    } else if distance > v.distance_outer {
        v.speed_outer
    } else {
        lerpf((distance - v.distance_inner) / mid, v.speed_inner, v.speed_outer)
    }
}

/// 标准 Perlin 噪声（`NoiseUtils.h:81`）。
fn perlin_noise(x: f32, y: f32, z: f32) -> f32 {
    let fx = x.floor();
    let fy = y.floor();
    let fz = z.floor();
    let xi = (fx as i32 & 255) as usize;
    let yi = (fy as i32 & 255) as usize;
    let zi = (fz as i32 & 255) as usize;

    let x = x - fx;
    let y = y - fy;
    let z = z - fz;

    let u = perlin_ease(x);
    let v = perlin_ease(y);
    let w = perlin_ease(z);

    let a = perm_at(xi) + yi;
    let aa = perm_at(a) + zi;
    let ab = perm_at(a + 1) + zi;
    let b = perm_at(xi + 1) + yi;
    let ba = perm_at(b) + zi;
    let bb = perm_at(b + 1) + zi;

    lerpf(
        w,
        lerpf(
            v,
            lerpf(
                u,
                perlin_grad(PERLIN_PERM[aa & 255], x, y, z),
                perlin_grad(PERLIN_PERM[ba & 255], x - 1.0, y, z),
            ),
            lerpf(
                u,
                perlin_grad(PERLIN_PERM[ab & 255], x, y - 1.0, z),
                perlin_grad(PERLIN_PERM[bb & 255], x - 1.0, y - 1.0, z),
            ),
        ),
        lerpf(
            v,
            lerpf(
                u,
                perlin_grad(PERLIN_PERM[(aa + 1) & 255], x, y, z - 1.0),
                perlin_grad(PERLIN_PERM[(ba + 1) & 255], x - 1.0, y, z - 1.0),
            ),
            lerpf(
                u,
                perlin_grad(PERLIN_PERM[(ab + 1) & 255], x, y - 1.0, z - 1.0),
                perlin_grad(PERLIN_PERM[(bb + 1) & 255], x - 1.0, y - 1.0, z - 1.0),
            ),
        ),
    )
}

/// 三个不同 offset 的各向异性采样（`NoiseUtils.h:121`）。
fn perlin_noise_vec3(p: [f32; 3]) -> [f32; 3] {
    [
        perlin_noise(p[0], p[1], p[2]),
        perlin_noise(p[0] + 89.2, p[1] + 33.1, p[2] + 57.3),
        perlin_noise(p[0] + 100.3, p[1] + 120.1, p[2] + 142.2),
    ]
}

/// curl noise（`NoiseUtils.h:130`）：中心差分，返回**未归一化**的旋度（调用方按 WE 归一化再乘速度）。
fn curl_noise(p: [f32; 3]) -> [f32; 3] {
    let e = 1e-4f32;
    let off = |d: [f32; 3], s: f32| {
        [p[0] + d[0] * s, p[1] + d[1] * s, p[2] + d[2] * s]
    };
    let (dx, dy, dz) = ([e, 0.0, 0.0], [0.0, e, 0.0], [0.0, 0.0, e]);
    let x0 = perlin_noise_vec3(off(dx, -1.0));
    let x1 = perlin_noise_vec3(off(dx, 1.0));
    let y0 = perlin_noise_vec3(off(dy, -1.0));
    let y1 = perlin_noise_vec3(off(dy, 1.0));
    let z0 = perlin_noise_vec3(off(dz, -1.0));
    let z1 = perlin_noise_vec3(off(dz, 1.0));
    let cx = (y1[2] - y0[2]) - (z1[1] - z0[1]);
    let cy = (z1[0] - z0[0]) - (x1[2] - x0[2]);
    let cz = (x1[1] - x0[1]) - (y1[0] - y0[0]);
    [cx / (2.0 * e), cy / (2.0 * e), cz / (2.0 * e)]
}

impl Rng {
    fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    fn f(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 / (1u32 << 24) as f32
    }
    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.f()
    }
    /// 标准正态（Box-Muller）。只给 `WE_SPHERERANDOM_2D=gauss` 的球面解析采样用
    /// （默认路径不抽这个随机数）。
    fn normal(&mut self) -> f32 {
        let u1 = self.f().max(1e-7);
        let u2 = self.f();
        (-2.0 * u1.ln()).sqrt() * (std::f32::consts::TAU * u2).cos()
    }
}

/// 单值随机初始化器的 WE 口径：`t = rand^exponent`，再 `lerp(t, min, max)`。
///
/// 三份参照一致：早期实现 `GenRandom`、
/// linux-WE `createSizeRandomInitializer`（`std::pow(t, exponent)`）与
/// wallpaper-scene-renderer `SingleRandom::get()`。旧实现整个忽略了 `exponent`
/// ⇒ Gaze 的 `emberglow_small`（alpharandom 0.1~0.2、exponent 2）平均 alpha
/// 比 WE 高约 13%，多颗大光斑叠加更接近纯白。`exponent` 缺失（解析成 0）或
/// 非正时按 1 处理（参照缺省），保证没有该字段的预设逐位不变。
/// HSV → RGB（h/s/v 都是 0..1；WE 的 `hsvcolorrandom` 色相是归一化的，
/// 不是 0..360 —— WE 的缺省 huemax=1）。
#[inline]
fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [f32; 3] {
    let h = h.rem_euclid(1.0);
    let h6 = h * 6.0;
    let i = h6.floor();
    let f = h6 - i;
    let p = v * (1.0 - s);
    let q = v * (1.0 - f * s);
    let t = v * (1.0 - (1.0 - f) * s);
    match (i as i32).rem_euclid(6) {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

#[inline]
fn rand_exp(rng: &mut Rng, min: f32, max: f32, exponent: f32) -> f32 {
    let e = if exponent.is_finite() && exponent > 0.0 {
        exponent
    } else {
        1.0
    };
    let t = if e == 1.0 || !init_exponent_on() {
        rng.f()
    } else {
        rng.f().powf(e)
    };
    min + (max - min) * t
}

/// `WE_PARTICLE_INIT_EXPONENT=0`：关掉单值随机初始化器的 `pow(rand, exponent)`
/// （旧行为，A/B 与逐字节回归用）。默认开。进程级只读一次。
fn init_exponent_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("WE_PARTICLE_INIT_EXPONENT").ok().as_deref() != Some("0")
    })
}

#[derive(Debug, Clone, Copy)]
struct VortexCfg {
    cp: usize,
    flags: u32,
    axis: [f32; 3],
    offset: [f32; 3],
    distance_inner: f32,
    distance_outer: f32,
    speed_inner: f32,
    speed_outer: f32,
    center_force: f32,
    ring_radius: f32,
    ring_width: f32,
    ring_pull_distance: f32,
    ring_pull_force: f32,
    audio_mode: u32,
}

/// `controlpointattract`：按到控制点的距离给一个恒定的向心/离心冲量。
/// 依据：早期实现 （`ControlPointAttractOperator`）——
/// `difference = center - pos`；`distance >= threshold` 直接跳过；
/// `impulse = scale × dt × (1 - distance/threshold)`；`flags & 2` ⇒ `impulse = min(distance, impulse)`
/// （早期实现原文注释：'WE limits the velocity increment near the control point by default'）；
/// `vel += difference × (impulse/distance)`。`scale` 为负 ⇒ 排斥。
/// 默认值：早期实现 `ControlPointForce`= controlpoint 0、flags 2、
/// scale 512、threshold 512、origin (0,0,0)；linux-WE `ObjectParser.cpp:732-736` 给的是
/// scale 100、threshold 1000（**两派不一致，仅影响没写字段的预设**；本机 6 处用到它的预设
/// 都显式写了 scale/threshold）。我们取 早期实现的一套（它有 `flags & 2` 的钳制语义）。
/// 第二种实现（linux-WE `CParticle.cpp:1449-1494`）用 `threshold/2` 且没有距离衰减 ——
/// 两者在 `threshold=64` 时行为差别明显，这里选 早期实现并记录分歧。
#[derive(Debug, Clone, Copy)]
struct AttractCfg {
    cp: usize,
    origin: [f32; 3],
    scale: f32,
    threshold: f32,
    flags: u32,
}

/// `boids`：Reynolds 三条规则（对齐/聚集/分离）。
/// 依据强度：**弱**。两份参照实现都**没有**实现它（早期实现的
/// operator 分派里没有 boids；linux-WE `CParticle.cpp:971-1011` 同样没有），所以语义只能取
/// ① WE 编辑器官方文案（`locale/ui_en-us.json`，**逐字**）：
/// `ui_editor_particle_element_operator_boids` = "Boids"、
/// `ui_editor_particle_element_operator_boids_description` =
/// "Groups close particles and matches their velocity while still keeping a minimum distance
/// between particles."；
/// ② 字段名（编辑器标签逐字：`alignment_factor`="Alignment factor"、
/// `cohesion_factor`="Cohesion factor"、`separation_factor`="Separation factor"、
/// `neighbor_threshold`="Neighbor threshold"、`separation_threshold`="Separation threshold"；
/// 数据里出现于本机 `dripping_water_single` 与官方预览场景）；
/// ③ WE 的 JSON 键名（`separationthreshold` / `neighborthreshold` /
/// `separationfactor` / `alignmentfactor` / `cohesionfactor`）——
/// 注意紧邻的 `maxspeed` 属 **`capvelocity`**（官方
/// `assets/scenes/particleelementpreviews/capvelocity` 实测），**不是** boids 的字段。
/// 采用标准写法：对半径内的邻居分别做
/// `v += (mean(neighbor.v) - v) × alignment × dt`（对齐）、
/// `v += (mean(neighbor.pos) - pos) × cohesion × dt`（聚集）、
/// `v -= (neighbor.pos - pos)/d × separation × dt`（分离，只算比 `separationthreshold` 近的）。
/// 三处都是**加在速度上**（不直接改位置），位置由同一帧末尾的 `pos += v·dt` 积分 ⇒
/// "matches their velocity" 字面成立、"keeping a minimum distance" 由分离项实现。
/// 邻居用**上一帧快照**（同帧内互不影响，顺序无关）。
/// 缺省：三个 factor 0、`neighborthreshold` 0 ⇒ **不生效**（保守：没有依据就不猜一个"好看的"力）。
#[derive(Debug, Clone, Copy)]
struct BoidsCfg {
    alignment: f32,
    cohesion: f32,
    separation: f32,
    neighbour_threshold: f32,
    separation_threshold: f32,
}

/// `WE_DEBUG_BOIDS=1` 的诊断快照（**只读**，不参与物理）。用来离线/在线回答
/// "这组参数下邻居到底有没有出现过" —— 即"0 变化"是**数据**的事还是**实现**的事。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoidsStats {
    /// 本帧存活粒子数。
    pub alive: usize,
    /// 本帧 `neighborthreshold` 内**至少有一个邻居**的粒子数（= 对齐/聚集两项真正作用的粒子数）。
    pub with_neighbour: usize,
    /// 本帧 `separationthreshold` 内至少有一个邻居的粒子数（= 分离项真正作用的粒子数）。
    pub with_separation: usize,
    /// 本帧每个粒子看到的邻居数：最大 / 平均。
    pub max_neighbours: usize,
    pub mean_neighbours: f32,
    /// 两两距离（场景单位）的最小 / 平均 / 最大；粒子 < 2 时全是 0。
    pub min_pair_dist: f32,
    pub mean_pair_dist: f32,
    pub max_pair_dist: f32,
    /// 速度模的均值 / 最大（场景单位每秒）。
    pub mean_speed: f32,
    pub max_speed: f32,
    /// "同向度" = |Σv| / Σ|v| ∈ [0,1]（对齐项该把它推向 1）。
    pub vel_coherence: f32,
    /// 相对质心的均方根半径（聚集项该把它压小）。
    pub rms_radius: f32,
    /// 平均**向心**速度分量（正 = 在往质心靠；聚集项该给正值）。
    pub mean_inward_speed: f32,
    /// 本帧的实际阈值（打印出来才能确认打印的"邻居数"是按哪个半径算的）。
    pub neighbour_threshold: f32,
    pub separation_threshold: f32,
}

/// `mapsequencebetweencontrolpoints`（初始化器）：按序号把粒子摆在 CP0→CP1 之间，
/// 可选抛物弧、镜像往返和沿绳尺寸衰减。依据：wallpaper-scene-renderer
///  + `WPMapSequenceParse.hpp`
/// （count 缺省 1、cp 0/1、`limitbehavior=="mirror"` 或 flags 位 2 为镜像、
/// `arcamount` 以弦长×4t(1-t) 沿 `arcdirection`（缺省屏幕垂线）鼓起、
/// `sizereductionamount` 让尾端缩到 1-amount；粒子的速度被清零）。
#[derive(Debug, Clone, Copy)]
struct MapSeqBetweenCfg {
    count: u32,
    cp_start: usize,
    cp_end: usize,
    mirror: bool,
    arc_amount: f32,
    arc_dir: [f32; 3],
    size_reduction: f32,
}

/// `remapinitialvalue`：出生时把 `distancetocontrolpoint` 经区间/曲线映射成
/// 初始 size 或 color。依据：wallpaper-scene-renderer
/// （输入只支持到控制点的距离；输出 size/color；operation set/remap/add/subtract/
/// multiply；缺省 inputrange 0..100、outputrange 0..1）。官方预览场景用它按到 CP1
/// 的距离给粒子染蓝→红渐变；lightning 预设里没有 `output`（WE 原版行为未知，参照实现
/// 选择丢弃）⇒ 这里同样不猜，跳过。
#[derive(Debug, Clone, Copy)]
struct RemapInitCfg {
    in_min: f32,
    in_max: f32,
    out_min: [f32; 3],
    out_max: [f32; 3],
    /// 0 set/remap、1 add、2 subtract、3 multiply（未知/缺省按 WE 编辑器语义）。
    op: u8,
    /// 0 size、1 color。
    output: u8,
    cp: usize,
}

/// `"multiplysize"` 这类编辑器糖：拆出前缀操作与输出目标。
fn remap_kind(s: &str) -> (u8, u8) {
    let mut rest = s.trim().to_ascii_lowercase();
    let mut op = u8::MAX;
    for (prefix, o) in [
        ("set", 0u8),
        ("add", 1),
        ("subtract", 2),
        ("multiply", 3),
        ("fade", 3),
    ] {
        if rest.len() > prefix.len() && rest.starts_with(prefix) {
            rest = rest[prefix.len()..].to_string();
            op = o;
            break;
        }
    }
    let output = match rest.as_str() {
        "size" | "particlesize" => 0,
        "color" | "particlecolor" | "coloropacity" => 1,
        _ => u8::MAX,
    };
    (op, output)
}

#[inline]
fn remap_op_apply(op: u8, current: f32, mapped: f32) -> f32 {
    match op {
        1 => current + mapped,
        2 => current - mapped,
        3 => current * mapped,
        _ => mapped,
    }
}

/// `remapvalue` 算子的编译结果（WE 2.8.42 的词汇表：20 项输入/输出、
/// 操作/变换、分量，以及各字段缺省）。
///
/// `out_scalar`/`out_cp*`/`flags` 暂未消费（输出控制点/标量区间标志），
/// 保留以便和 WE 的字段语义逐字段对照。
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
struct RemapValueCfg {
    /// 0 remap/set、1 multiply、2 add、3 subtract、其它 = 不写。
    op: u8,
    /// 输入/输出枚举：0 lifetimefraction、1 maxlifetime、2 size、3 opacity、4 speed、
    /// 5 rotation、6 angularspeed、7 distancetocontrolpoint、
    /// 8 positionbetweentwocontrolpoints、9 runtime、10 timeofday、
    /// 11 particlesystemtime、12 layertime、13 color、14 position、15 velocity、
    /// 16 controlpoint、17 deltatocontrolpoint、18 directiontocontrolpoint、
    /// 19 layerorigin；21 = 不认识的字符串。
    input: u8,
    output: u8,
    /// 0 all、1 x、2 y、3 z、4 sum、5 average、6 max、7 min；9 不认识。
    in_comp: u8,
    out_comp: u8,
    /// 0 none、1 sine、2 square、3 saw、4 triangle、5 simplexnoise、6 fbmnoise。
    transform: u8,
    /// 区间（vec3）。`in_scalar`/`out_scalar` = JSON 里写的是**单个数字**
    /// （内部已展开成三分量同值；"all" 分量按单值而不是模长处理）。
    in_min: [f32; 3],
    in_max: [f32; 3],
    out_min: [f32; 3],
    out_max: [f32; 3],
    in_scalar: bool,
    out_scalar: bool,
    in_cp0: usize,
    in_cp1: usize,
    out_cp0: usize,
    out_cp1: usize,
    input_scale: f32,
    octaves: i32,
    flags: i32,
    blend: Option<Blend>,
}

/// WE 输入/输出词汇表（20 项）。
fn remap_io_enum(s: &str) -> u8 {
    match s.trim().to_ascii_lowercase().as_str() {
        "lifetimefraction" => 0,
        "maxlifetime" => 1,
        "size" => 2,
        "opacity" => 3,
        "speed" => 4,
        "rotation" => 5,
        "angularspeed" => 6,
        "distancetocontrolpoint" => 7,
        "positionbetweentwocontrolpoints" => 8,
        "runtime" => 9,
        "timeofday" => 10,
        "particlesystemtime" => 11,
        "layertime" => 12,
        "color" => 13,
        "position" => 14,
        "velocity" => 15,
        "controlpoint" => 16,
        "deltatocontrolpoint" => 17,
        "directiontocontrolpoint" => 18,
        "layerorigin" => 19,
        _ => 21,
    }
}

/// WE 的操作枚举：remap=0 / multiply=1 / add=2 / subtract=3 / 其它=5。
fn remap_operation_enum(s: &str) -> u8 {
    match s.trim().to_ascii_lowercase().as_str() {
        "remap" | "set" => 0,
        "multiply" => 1,
        "add" => 2,
        "subtract" => 3,
        _ => 5,
    }
}

/// WE 的分量枚举：all=0 / x=1 / y=2 / z=3 / sum=4 / average=5 / max=6 / min=7。
fn remap_component_enum(s: &str) -> u8 {
    match s.trim().to_ascii_lowercase().as_str() {
        "all" => 0,
        "x" => 1,
        "y" => 2,
        "z" => 3,
        "sum" => 4,
        "average" => 5,
        "max" => 6,
        "min" => 7,
        _ => 9,
    }
}

/// 变换表（紧挨在输出糖表之后）：none=0 / sine=1 / square=2 / saw=3 /
/// triangle=4 / simplexnoise=5 / fbmnoise=6 / 其它=7。
fn remap_transform_enum(s: &str) -> u8 {
    match s.trim().to_ascii_lowercase().as_str() {
        "none" => 0,
        "sine" => 1,
        "square" => 2,
        "saw" => 3,
        "triangle" => 4,
        "simplexnoise" => 5,
        "fbmnoise" => 6,
        _ => 7,
    }
}

/// JSON 区间 → vec3。数字 = 三分量同值（`scalar=true`）；字符串/数组按空白或
/// 元素解析（1 个值同样展开；2 个值补 0；缺省用 `default`）。
fn remap_range(v: &serde_json::Value, default: f32) -> ([f32; 3], bool) {
    let inner = match v {
        serde_json::Value::Object(m) => m.get("value").unwrap_or(&serde_json::Value::Null),
        other => other,
    };
    match inner {
        serde_json::Value::Number(n) => {
            let x = n.as_f64().unwrap_or(default as f64) as f32;
            ([x, x, x], true)
        }
        serde_json::Value::String(s) => {
            let p: Vec<f32> = s.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            match p.len() {
                0 => ([default; 3], true),
                1 => ([p[0]; 3], true),
                _ => ([p[0], p[1], *p.get(2).unwrap_or(&0.0)], false),
            }
        }
        serde_json::Value::Array(a) => {
            let p: Vec<f32> = a
                .iter()
                .filter_map(|x| x.as_f64().or_else(|| x.as_str().and_then(|s| s.parse().ok())))
                .map(|x| x as f32)
                .collect();
            match p.len() {
                0 => ([default; 3], true),
                1 => ([p[0]; 3], true),
                _ => ([p[0], p[1], *p.get(2).unwrap_or(&0.0)], false),
            }
        }
        _ => ([default; 3], true),
    }
}

impl RemapValueCfg {
    fn from_op(op: &Operator) -> RemapValueCfg {
        // WE 注入的缺省（缺键时等价于这些字符串/数值）。
        let input = op
            .input
            .as_deref()
            .map(remap_io_enum)
            .unwrap_or(0); // lifetimefraction
        let output = op
            .output
            .as_deref()
            .map(remap_io_enum)
            .unwrap_or(2); // size
        let operation = op
            .operation
            .as_deref()
            .map(remap_operation_enum)
            .unwrap_or(1); // multiply
        let transform = op
            .transformfunction
            .as_deref()
            .map(remap_transform_enum)
            .unwrap_or(0); // none
        let (in_min, in_scalar) = remap_range(&op.inputrangemin, 0.0);
        let (in_max, _) = remap_range(&op.inputrangemax, 1.0);
        let (out_min, out_scalar) = remap_range(&op.outputrangemin, 0.0);
        let (out_max, _) = remap_range(&op.outputrangemax, 1.0);
        RemapValueCfg {
            op: operation,
            input,
            output,
            in_comp: op
                .inputcomponent
                .as_deref()
                .map(remap_component_enum)
                .unwrap_or(0),
            out_comp: op
                .outputcomponent
                .as_deref()
                .map(remap_component_enum)
                .unwrap_or(0),
            transform,
            in_min,
            in_max,
            out_min,
            out_max,
            in_scalar,
            out_scalar,
            in_cp0: cp_index(op.inputcontrolpoint0),
            in_cp1: cp_index(Some(op.inputcontrolpoint1.unwrap_or(1.0))),
            out_cp0: cp_index(op.outputcontrolpoint0),
            out_cp1: cp_index(Some(op.outputcontrolpoint1.unwrap_or(1.0))),
            input_scale: op.transforminputscale.unwrap_or(2.0),
            octaves: op.transformoctaves.unwrap_or(3.0).round().clamp(1.0, 8.0) as i32,
            flags: op.flags.unwrap_or(1.0) as i32,
            blend: Blend::from_op(op),
        }
    }
}

/// 向量按分量枚举归约（`all` 对**标量区间**取 x；对真正的向量取模长）。
fn remap_reduce(v: [f32; 3], comp: u8, scalar: bool) -> f32 {
    match comp {
        1 => v[0],
        2 => v[1],
        3 => v[2],
        4 => v[0] + v[1] + v[2],
        5 => (v[0] + v[1] + v[2]) / 3.0,
        6 => v[0].max(v[1]).max(v[2]),
        7 => v[0].min(v[1]).min(v[2]),
        _ => {
            if scalar {
                v[0]
            } else {
                len3(v)
            }
        }
    }
}

/// 分量写掩码：`all`（以及 sum/average/max/min/未知）= 三个分量都写。
fn remap_write_axis(comp: u8) -> [bool; 3] {
    match comp {
        1 => [true, false, false],
        2 => [false, true, false],
        3 => [false, false, true],
        _ => [true, true, true],
    }
}

/// 一个区间的标量归一化 + 变换 + 输出区间（vec3）。`raw` 是输入向量，
/// `raw_scalar` = 输入本身是标量（无需按分量归约）。
fn remap_value(r: &RemapValueCfg, raw: [f32; 3], raw_scalar: bool) -> [f32; 3] {
    let raw_s = if raw_scalar {
        raw[0]
    } else {
        remap_reduce(raw, r.in_comp, false)
    };
    let in_min = remap_reduce(r.in_min, r.in_comp, r.in_scalar);
    let in_max = remap_reduce(r.in_max, r.in_comp, r.in_scalar);
    let span = in_max - in_min;
    let t = if span.abs() > 1e-9 {
        ((raw_s - in_min) / span).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let xs = t * r.input_scale;
    let tx = match r.transform {
        1 => (xs * std::f32::consts::TAU).sin() * 0.5 + 0.5,
        2 => {
            if (xs * std::f32::consts::TAU).sin() >= 0.0 {
                1.0
            } else {
                0.0
            }
        }
        3 => xs - xs.floor(),
        4 => {
            let f = xs - xs.floor();
            (2.0 * f - 1.0).abs()
        }
        5 => ((perlin_noise(xs, 0.0, 0.0) + 1.0) * 0.5).clamp(0.0, 1.0),
        6 => {
            let mut sum = 0.0;
            let mut amp = 1.0;
            let mut freq = 1.0;
            let mut max_amp = 0.0;
            for _ in 0..r.octaves.max(1) {
                sum += amp * perlin_noise(xs * freq, 0.0, 0.0);
                max_amp += amp;
                amp *= 0.5;
                freq *= 2.0;
            }
            if max_amp < 1e-9 {
                max_amp = 1.0;
            }
            ((sum / max_amp + 1.0) * 0.5).clamp(0.0, 1.0)
        }
        _ => xs,
    };
    [
        r.out_min[0] + tx * (r.out_max[0] - r.out_min[0]),
        r.out_min[1] + tx * (r.out_max[1] - r.out_min[1]),
        r.out_min[2] + tx * (r.out_max[2] - r.out_min[2]),
    ]
}

/// 操作数应用（带 blend 权重；remap=替换、multiply 乘、add/subtract 加减）。
fn remap_apply(op: u8, cur: f32, mapped: f32, blend: f32) -> f32 {
    match op {
        0 => cur * (1.0 - blend) + mapped * blend,
        1 => cur * (1.0 + (mapped - 1.0) * blend),
        2 => cur + mapped * blend,
        3 => cur - mapped * blend,
        _ => cur,
    }
}

/// vec3 逐分量应用，按 `comp` 只写选中的轴。
fn remap_apply_vec(op: u8, cur: [f32; 3], mapped: [f32; 3], comp: u8, blend: f32) -> [f32; 3] {
    let axis = remap_write_axis(comp);
    let mut out = cur;
    for i in 0..3 {
        if axis[i] {
            out[i] = remap_apply(op, cur[i], mapped[i], blend);
        }
    }
    out
}

/// `maintaindistancetocontrolpoint`：把粒子约束在以控制点为球心、半径 `distance` 的球面上。
/// 依据：wallpaper-scene-renderer  —— `variablestrength <= 0`
/// 时直接把粒子沿径向放到球面（按 blend 权重插值）；`> 0` 时给一个大小
/// `(distance - dist) × variablestrength × blend` 的径向加速度（WE 的 orbit 环用它）。
#[derive(Debug, Clone, Copy)]
struct MaintainDistanceCfg {
    cp: usize,
    distance: f32,
    variablestrength: f32,
    blend: Option<Blend>,
}

/// `reducemovementnearcontrolpoint`：按到控制点的距离降低粒子速度。
/// 依据：wallpaper-scene-renderer  —— 距离 ≤ inner 用
/// `reductioninner`，inner..outer 之间线性插值到 `reductionouter`（WE 字段；
/// 参照实现按 0 处理），每子步 `v *= 1/(1 + reduction × dt)`。缺省 inner 0 / outer 100 /
/// reductioninner 1 / reductionouter 0。lightning 预设用两处（inner 20 / outer 50 /
/// reductioninner 1000）。
#[derive(Debug, Clone, Copy)]
struct ReduceMovementCfg {
    cp: usize,
    distance_inner: f32,
    distance_outer: f32,
    reduction_inner: f32,
    reduction_outer: f32,
}

/// `collisionsphere`：粒子撞到以控制点为球心的球面时推出表面并处理速度。
/// 依据：wallpaper-scene-renderer （center = CP + origin、
/// radius 缺省 100、从外侧碰撞）；`collisionbehavior` 与 `collisionquad` 同一套
/// slide/bounce/stop/kill。`bouncefactor` 用于 bounce（缺省 1.0）。
#[derive(Debug, Clone, Copy)]
struct CollideSphereCfg {
    cp: usize,
    center: [f32; 3],
    radius: f32,
    behavior: u8,
    bounce: f32,
}

/// `collisionplane`：粒子越过 CP 处的无限平面时压回表面并反射速度。
/// 依据：wallpaper-scene-renderer （plane `a b c d`，
/// 缺省 `0 1 0 0`；平面偏移 `distance`）。没写 `collisionbehavior` 时按 bounce 处理，
/// `bouncefactor` 缺省 1.0。
#[derive(Debug, Clone, Copy)]
struct CollidePlaneCfg {
    cp: usize,
    normal: [f32; 3],
    /// 平面方程里的 `d`（`a x + b y + c z + d = 0`）。
    plane_d: f32,
    /// 沿法线的额外偏移（WE 的 `distance`，如 `-200`）。
    distance: f32,
    behavior: u8,
    bounce: f32,
}

/// WE 的 `collisionbehavior` 字符串 → 0 slide / 1 bounce / 2 stop / 3 kill。
fn collision_behavior(s: Option<&str>, default: u8) -> u8 {
    match s {
        Some("slide") => 0,
        Some("bounce") => 1,
        Some("stop") => 2,
        Some("kill") | Some("die") | Some("destroy") | Some("remove") => 3,
        _ => default,
    }
}

/// `collisionbox` / `collisionbounds`：以控制点为中心的轴对齐盒体碰撞（逐轴压回
/// 表面并沿该轴反射）。依据：wallpaper-scene-renderer
/// —— 半尺寸缺省 `1024 1024 256`、restitution 缺省 1.0；两个名字共用同一实现
/// （bounds 是视口边界的近似）。
#[derive(Debug, Clone, Copy)]
struct CollideBoxCfg {
    cp: usize,
    half: [f32; 3],
    restitution: f32,
}

/// `capvelocity`：把速度模钳到 `maxspeed`。
/// 依据：wallpaper-scene-renderer （`maxspeed` 缺省 100、
/// 速度 ≤ 上限或 < 1e-9 时跳过、有 blend 时向恒等 1.0 插值）、WE 官方 lightning 预设
/// （`maxspeed 50` + `blendinstart/end 0.2`）。缺省无 blend ⇒ 全寿命生效。
#[derive(Debug, Clone, Copy)]
struct CapVelocityCfg {
    maxspeed: f32,
    blend: Option<Blend>,
}

/// `collisionquad`：一块**有限大小的矩形**、**只从一面**碰撞粒子。
/// 依据强度：**弱**（同上，两份参照实现都没有 collisionquad）。
/// · WE 编辑器文案："Collision rectangle" —— "Collides particles against a rectangle of
/// limited size and only from one side."；
/// · 字段名（本机唯一一处，官方预览场景 `particleelementpreviews/collisionquad`）：
/// `size "100 100"`、`origin "0 -100 0"`、`collisionbehavior "slide"`；
/// WE 编辑器另有 `stoprotationoncollision` / `collisionmask`。
/// 实现取"正面（+y 侧）是一块平面矩形"这一读法：矩形中心 = 对象原点 + `origin`，
/// 尺寸 `size`；粒子在矩形 x 跨度内、从 **+y 侧**越过来时贴在矩形上表面（y = 顶边），
/// 行为 `slide`（切向速度归零）/ `bounce`（法向速度反号）/ `stop`（速度全归零）/
/// `kill`（标记消亡）。背面（-y 侧）穿过不碰。
#[derive(Debug, Clone, Copy)]
struct CollideCfg {
    center: [f32; 3],
    half: [f32; 2],
    behavior: u8, // 0 slide / 1 bounce / 2 stop / 3 kill
    stop_rot: bool,
}

/// `mapsequencearoundcontrolpoint`（**初始化器**）：把每颗粒子沿控制点周围的环按序号摆位。
/// 依据：早期实现 （`MapSequenceAroundControlPoint` / `...Program.Initialize`）——
/// `angle = TAU × (seq % count)/count`，再 `angle = angle×(bounds1-bounds0) + TAU×bounds0`；
/// `pos = center + parallel + radius×(cos(angle)×basis + sin(angle)×tangent)`（`basis` 由轴推导、
/// `tangent = basis × axis`）；速度 `+= AngleAxis(-angle, axis) × randVec(speedmin, speedmax)`。
/// 默认值：早期实现结构体 `controlpoint 0 / count 1 / bounds (0,1) / axis (0,0,1) / speed (0,0,0)`；
/// linux-WE `ObjectParser.cpp:668-672` 的 `speedmax` 默认是 `(0,0,100)`（不同）。
/// 第二种实现（linux-WE `CParticle.cpp:919-967`）把位置直接设成控制点中心（丢掉半径）⇒ 明显
/// 不如 早期实现忠实，这里取 早期实现。
#[derive(Debug, Clone, Copy)]
struct MapSeqCfg {
    cp: usize,
    count: f32,
    bounds: [f32; 2],
    axis: [f32; 3],
    speed_min: [f32; 3],
    speed_max: [f32; 3],
}

/// 音频响应（早期实现 `ParticleAudioResponse`，见 `ParticleEmitter.cpp:60-82`）。
/// `scale` 在**没有频谱时返回 1.0（恒等）**—— 这是 早期实现的原行为，也是本机默认。
/// 频谱来源见 [`crate::audio`]：`WE_AUDIO_SPECTRUM=1`（真频谱）或 `WE_AUDIO_BANDS=...`
/// （静态探针）；都不设 ⇒ 全 0 ⇒ 与不开音频逐位相同。
#[derive(Debug, Clone, Copy, Default)]
struct AudioCfg {
    enable: bool,
    amount: f32,
    exponent: f32,
    /// 段区间（`audiofrequencystart/end`）——**是 16 段数组的下标**，不是 Hz！
    /// 依据：早期实现 `ParticleAudioResponse` 默认 `frequency {0.0f, 15.0f}`
    /// （，数组长 16）＋ `AudioResponseScale` 用
    /// `round(value)` 当数组下标（`ParticleEmitter.cpp:62-69`）。
    /// 本机用到它的 3 条预设（`2481886649` 的 ember/torch）只写 `audiofrequencyend: 15`。
    freq: [f32; 2],
    bounds: [f32; 2],
}

impl AudioCfg {
    /// 早期实现 `AudioResponseScale`（`ParticleEmitter.cpp:60-82`）的移植；`spec` = 16 段频谱。
    /// 没有音频（全 0）⇒ 1.0（恒等，绝不改变没有音频的场景）。
    fn scale(&self, spec: &crate::audio::Spectrum) -> f32 {
        if !self.enable || !spec.any() {
            return 1.0;
        }
        let band = spec.range_mean(self.freq);
        let low = self.bounds[0].min(self.bounds[1]);
        let high = self.bounds[0].max(self.bounds[1]);
        let mut level = band;
        if high > low {
            level = (band - low) / (high - low);
        }
        level = level.clamp(0.0, 1.0).powf(self.exponent.max(0.001));
        (1.0 + level * self.amount).max(0.0)
    }
}

/// `0` 当"字段没写"处理 —— 音频响应的 `amount`/`exponent` 在 WE 里缺省是 **1.0**
/// （早期实现），而 serde 的默认是 0.0；`0 × level` 会让整条
/// 响应恒等于 1（实测 `2997301801` 的 emitter 正因此**曾经完全不动**）。
/// 数值 0 在这里没有别的语义（真要关就用 `audioprocessingmode:0`）。
fn none_if_zero(v: f32) -> Option<f32> {
    if v == 0.0 {
        None
    } else {
        Some(v)
    }
}

/// 从字段名解析音频响应（emitter 与 `turbulence` 共用同一套键名）。
/// `mode` 缺省 0 ⇒ 关；`freq` 缺省 (0,0)；`bounds` 缺省 (0,1)；`amount` 缺省 1；`exponent` 缺省 1。
/// （早期实现 `ParticleAudioResponse` 的默认：enable false / amount 1 / exponent 1 / freq (0,15) /
/// bounds (0,1)。linux-WE `ObjectParser.cpp:713-730` 的 `turbulence` 默认是
/// mode 0 / bounds (0,1) / exponent 1 / freq 0..15，与之一致。）
fn audio_cfg(mode: Option<f32>, amount: Option<f32>, exponent: Option<f32>, bounds: &str, freq: (Option<f32>, Option<f32>)) -> AudioCfg {
    AudioCfg {
        enable: mode.unwrap_or(0.0) != 0.0,
        amount: amount.unwrap_or(1.0),
        exponent: exponent.unwrap_or(1.0),
        freq: [freq.0.unwrap_or(0.0), freq.1.unwrap_or(15.0)],
        bounds: v2s(bounds, [0.0, 1.0]),
    }
}

/// 从 "a b" 里取 2 个标量（`_lenient`：数字串 / 单值复制 / 缺省）。
fn v2s(s: &str, default: [f32; 2]) -> [f32; 2] {
    let p: Vec<f32> = s.split_whitespace().filter_map(|x| x.parse().ok()).collect();
    match p.len() {
        0 => default,
        1 => [p[0], p[0]],
        _ => [p[0], p[1]],
    }
}

/// 控制点槽号（WE 只有 8 个槽；早期实现就是 `controlpoint %= 8`）。
fn cp_index(v: Option<f32>) -> usize {
    (v.unwrap_or(0.0).max(0.0) as i64 % 8) as usize
}

/// 频谱快照（真频谱或静态探针；见 [`crate::audio`]）。
/// 没开功能时恒为全 0 ⇒ 所有音频响应恒等（linux-WE 的"没频谱就什么都不做"语义）。
fn audio_now() -> crate::audio::Spectrum {
    crate::audio::spectrum()
}

#[derive(Debug, Clone, Copy)]
pub struct Particle {
    pub pos: [f32; 3],
    pub vel: [f32; 3],
    /// 出生瞬间的速度（算子/积分之前）。诊断用：扇形/方向的**发射口径**必须看这个，
    /// 而不是几帧后的 `vel`（湍流/重力已经把它推歪）。
    pub birth_vel: [f32; 3],
    /// 出生位置（`origin + 局部偏移×emit_scale`，未经过任何算子）。诊断用：`起点→终点`
    /// 的方向/弧度必须从它算，不能从"当前速度"倒推。
    pub birth_pos: [f32; 3],
    pub age: f32,
    pub life: f32,
    pub size: f32,
    pub color: [f32; 3],
    /// 出生 alpha（`alpharandom` 初始化器）。**以前没有这个字段 ⇒ 默认 1.0（全不透明）**，
    /// 而 `Fog 1` 这类预设声明的就是 `alpharandom 0.15~0.2` ⇒ 12 片不透明大白雾糊满屏。
    pub alpha0: f32,
    pub phase: f32,
    pub freq: f32,
    /// 精灵绕三轴的旋转（`rotationrandom` 初始化器 + `angularmovement` 算子改它）。
    /// 布局与 WE 一致：顶点里 `rotation = (a_TexCoordC2.x, a_TexCoordC2.y, a_TexCoordVec4.z)`。
    pub rot: [f32; 3],
    /// 角速度（`angularvelocityrandom` 初始化器 + `angularmovement` 算子积分它）。
    pub ang_vel: [f32; 3],
    /// `oscillatealpha` 的每粒子频率/相位（照 早期实现 `GenFrequency` 在**出生时**抽一次）。
    pub alpha_freq: f32,
    pub alpha_phase: f32,
    /// 每粒子的固定随机数 [0,1)——`animationmode:"randomframe"` 用它把每颗粒子**钉在一帧**上。
    pub rand: f32,
    /// `oscillatesize` 的每粒子频率/相位（早期实现 `FrequencyValue::GenFrequency`，出生时抽一次；
    /// 与 `oscillatealpha` 同一套公式，只是乘在 size 上）。
    pub size_freq: f32,
    pub size_phase: f32,
    /// 全局唯一的出生序号（只增不减）。`rope` 渲染器按 `seq / sequence_count` 分组
    /// （早期实现）；`retain` 保持相对顺序 ⇒ 数组序即出生序。
    pub seq: u64,
    /// 全局唯一 id（历史表键）。`retain` 会压缩数组，不能用下标当历史键。
    pub id: u64,
    /// 事件子层的来源父粒子 id（0 = 不是事件子粒子）。`inheritvaluefromevent` /
    /// `inheritinitialvaluefromevent` 靠它找到父粒子的当前/出生快照。
    pub event_parent: u64,
}

/// 单颗 `ropetrail` 粒子的位置历史（早期实现 `TrailHistoryAttribute`，）。
///
/// 环形缓冲 + `len`（**逻辑长度 = 容量**，初始化时一次性填满）、`sample_count`
/// （真正 push 过的采样数，≥1，用来给 shader 的 `TRAILRENDERER` 分支判断
/// "还在长"）。`At(logical)` 的 0 = **最老**，`len-1` = 最新。
#[derive(Debug, Clone)]
struct TrailHist {
    cap: usize,
    /// 环形缓冲；下标 `head` = 最新一次 push 的采样。
    positions: Vec<[f32; 3]>,
    head: usize,
    len: usize,
    sample_count: usize,
}

impl TrailHist {
    fn new(cap: usize, pos: [f32; 3]) -> TrailHist {
        let cap = cap.max(1);
        TrailHist {
            cap,
            positions: vec![pos; cap],
            head: 0,
            len: cap,
            sample_count: 1,
        }
    }

    fn push(&mut self, pos: [f32; 3]) {
        self.head = (self.head + 1) % self.cap;
        self.positions[self.head] = pos;
        self.sample_count = (self.sample_count + 1).min(self.cap);
        self.len = self.cap;
    }

    /// `logical`：0 = 最老，`len-1` = 最新（早期实现 `TrailHistoryAttribute::At` 的索引式）。
    fn at(&self, logical: usize) -> [f32; 3] {
        let l = logical.min(self.len.saturating_sub(1));
        let idx = (self.head + self.cap - (self.len - 1 - l)) % self.cap;
        self.positions[idx]
    }
}

/// 单个积分子步的上限（秒）。粒子的 `dt` 由主循环夹在 0.25 s 内，这里再把一步切成
/// ≤1/30 s 的子步 ⇒ 慢帧不丢时间、大步长也不至于过冲。取 1/30 而不是 1/60：
/// 离线的确定性口径本来就是 1/30，这样**那一支仍是一次子步**、像素逐字节不变。
const MAX_SUBSTEP: f32 = 1.0 / 30.0;

/// 子步判定的相对容差（见 `update` 里的说明：1/30 的墙钟差值会多出 1 ulp）。
const SUBSTEP_EPS: f32 = 1e-4;

/// Alpha 算子（`alphafade` / `alphachange`）。
///
/// 两者都按 preset 里的声明顺序执行，并且**每个算子都把 alpha 从出生 alpha 重新算一次**
/// （linux-WE `CParticle.cpp`：`p.alpha = p.initial.alpha × multiplier`；WE 的
/// alpha 算子同样写 `initial.alpha × fadeValue(...)`）⇒ 多个 alpha 算子时是"最后一个
/// 生效"，不是逐个累乘。`starttime`/`endtime` 与 `fadeintime`/`fadeouttime` 都是
/// **归一化寿命位置**（0..1）。
#[derive(Debug, Clone, Copy)]
enum AlphaOp {
    /// `alphafade`：`fadeintime` = 淡入结束处，`fadeouttime` = 淡出开始处。
    Fade { fadein: f32, fadeout: f32 },
    /// `alphachange`：`(starttime, endtime, startvalue, endvalue)`。
    Change { st: f32, en: f32, sv: f32, ev: f32 },
}

pub struct ParticleSystem {
    pub preset: ParticlePreset,
    pub particles: Vec<Particle>,
    origin: [f32; 3],
    scale: [f32; 2],
    alpha: f32,
    rate_mul: f32,
    /// `instanceoverride.rate` 是否作为**整台粒子系统的时间倍率**（默认开；
    /// `WE_PARTICLE_RATE_TIME=0` 回旧的“只乘发射率”A/B）。开时 `update(dt)` 内部把
    /// dt 乘 rate，粒子老化、运动、发射调度一起变慢/变快；关时只乘发射率。
    rate_time: bool,
    count_mul: f32,
    /// `instanceoverride.count` 也乘到**发射率**上（Windows 官方引擎、早期实现与 WSR 三处口径相符：
    /// 编辑器里的 count 是粒子数量倍率，既要缩 maxcount 也要缩 rate）。
    /// `WE_PARTICLE_COUNT_RATE=0` 回旧行为（只缩 maxcount），A/B 用。
    count_rate: bool,
    size_mul: f32,
    life_mul: f32,
    speed_mul: f32,
    /// 旧口径的 `colorn` **乘子**（`WE_PARTICLE_COLOR_OVERRIDE=mult` 才用，A/B）。
    color_mul: [f32; 3],
    /// 默认口径：`instanceoverride.color`/`colorn` = **最终替换**粒子颜色（0..1）。
    color_override: Option<[f32; 3]>,
    /// `instanceoverride.brightness`（缺省 1）：乘在颜色上（早期实现口径）。
    brightness: f32,
    /// ★ 材质自己声明的颜色（`materials/*.json` 的 `color` / `tint` /
    /// `constantshadervalues.g_Color*`；缺省 **白 (1,1,1)**）。仅 `=1` 口径用。
    material_color: [f32; 3],
    /// ★ **逐级继承链**的 tint（对象 → preset → 材质）；默认口径里作为乘性 tint。
    base_color: [f32; 3],
    /// 继承链里**是否真有某一层显式写了颜色**。`false` ⇒ 不乘 tint，保留
    /// `colorrandom` 的逐粒子颜色（Gaze 的橙/暖色粒子就只写在 colorrandom 里）。
    base_color_explicit: bool,
    spawn_acc: f32,
    time: f32,
    /// `preset.starttime`：**预模拟**秒数（WE 语义：首帧之前先跑这么多秒，
    /// 粒子在壁纸刚出现时就已经是稳态分布）。不是“延迟出场”。
    start_time: f32,
    /// 首帧是否已经做过一次预模拟（惰性，在第一次 `update` 时执行 ——
    /// 这时 `lib.rs` 的 `set_quad_scale` / `set_motion_scale` 等配置都已就位）。
    prewarmed: bool,
    /// 旧口径（`WE_PARTICLE_STARTTIME=delay`）：把 `starttime` 当“延迟出场”，
    /// 到点之前一颗都不发。仅用于 A/B 与复现旧画面。
    legacy_delay: bool,
    /// ★ emitter **局部偏移**（`emitter.origin` + `distance*` 展布）要乘的缩放。
    ///
    /// 默认 `[1,1]` = **发射点局部偏移不乘对象的 sprite scale**（WE 语义：对象 `scale`
    /// 只是精灵尺寸倍率；早期实现把
    /// `ParticleChild::origin` 注释成 "a WE world-pixel offset"，子粒子还要**预除**父 scale
    /// 才能抵消节点缩放）。旧行为（乘 `self.scale`）用 `WE_PARTICLE_EMITTER_SCALE=0` 回退。
    ///
    /// ⚠ 与 `self.scale` 的分工：`self.scale` 继续只给 `set_quad_scale`/`set_trail_scale`
    /// （精灵四边的对象缩放）用 —— 这正是本字段存在的原因（两件事以前共用一份 scale）。
    emit_scale: [f32; 2],
    /// ★ **局部运动 → 世界运动**的倍率（= 四边形缩放的**绝对值**，与 `emit_scale` 无关）。
    ///
    /// WE 的粒子模拟跑在对象**局部空间**，渲染时整台粒子过模型矩阵 `T·R·S`
    /// （`genericparticle.vert`：`gl_Position = mul(vec4(position,1), MVP)`）⇒
    /// **世界速度 = 局部速度 × |scale|**。本仓以前只把 scale 乘在精灵四边上
    /// （`quad_scale`），`pos += vel·dt` 用的却是未缩放的局部速度 ⇒ 尺寸与速度不在
    /// 同一个空间，叶子/火星只有 WE 的 1/3.6~1/4.3（证据：
    /// `artifacts/particles-motion-20261130/REPORT.md` §2.4/§3.4）。
    ///
    /// 默认 `[1,1]`（构造时）。`set_quad_scale` / `set_trail_scale` 会把**四边形缩放
    /// 的绝对值**写进来 —— 两者必须同源，否则又会分裂成两套空间。负 scale 是镜像，
    /// 速度方向**不能**跟着翻 ⇒ 统一取 `abs`。
    ///
    /// 作用点只有一处：`step()` 的位置积分（`pos += vel·dt·motion_scale`）。
    /// 这样**所有**力项（重力/阻力/湍流/涡旋/向心/boids）都统一跟着缩放，且 `p.vel`
    /// 始终是**局部**速度 —— `spritetrail` 的 `|v|×length` 和 WE 的 shader 一样在局部
    /// 空间算，不会被对象缩放**二次**放大。`WE_PARTICLE_MOTION_SCALE=0` ⇒ `lib.rs`
    /// 显式写回 `[1,1]`（旧行为，逐字节）。
    motion_scale: [f32; 2],
    /// ★ **方向空间**矩阵（仅 `WE_PARTICLE_DIR_SPACE=world`）：`R(angles)·diag(sign(s))`。
    /// `Some` ⇒ 出顶点前把整台粒子绕 `origin` 做一次刚性旋转（中心与速度一起转）；
    /// `None`（默认 `local` / `legacy`）⇒ 一个字节都不碰。见 [`DirSpace`] 与 `lib.rs::build`。
    dir_m3: Option<[f32; 9]>,
    /// 方向口径（见 [`DirSpace`]）：决定 `dir_m3` 是否生效。
    dir_space: DirSpace,
    /// 重力是否按局部空间积分（构造时读一次；见 [`gravity_local`]）。
    gravity_local: bool,
    /// 精灵表帧号口径（见 [`FrameMode`]）。
    frame_mode: FrameMode,
    /// 精灵表一圈的秒数（`.tex-json` 的 `spritesheetsequences[0].duration`）。
    /// `loop` 口径下帧号 = `frac(age × seq_mult / frame_duration)`；`0` ⇒ 退回寿命口径。
    frame_duration: f32,
    /// 帧号播放倍率（`WE_PARTICLE_FRAME_SPEED`，默认 0.25）。见 [`frame_speed`]。
    frame_speed: f32,
    rng: Rng,
    gravity: [f32; 3],
    drag: f32,
    /// `alphafade` / `alphachange` 算子序列（见 [`AlphaOp`]），按 preset 里的声明顺序执行。
    alpha_ops: Vec<AlphaOp>,
    /// `sizechange` / `colorchange` 算子：`(starttime, endtime, startvalue, endvalue)`
    /// （时间都是**寿命比例** 0..1，与 WE 一致；同区间后一个算子覆盖前一个）。
    size_ops: Vec<(f32, f32, f32, f32)>,
    color_ops: Vec<(f32, f32, [f32; 3], [f32; 3])>,
    osc: Option<(f32, f32, [f32; 3], f32, f32)>,
    /// `oscillatealpha`：`(freqmin, freqmax, scalemin, scalemax, phasemin, phasemax)`。
    /// 作用在**alphafade 之后的 alpha** 上（参照实现把当帧 alpha 记成 base 再乘振荡系数）。
    osc_alpha: Option<[f32; 6]>,
    /// `turbulence`：`(scale, timescale, speed, phase, mask)`；phase/speed 是**每个算子抽一次**
    /// （不是每颗粒子），出处 早期实现 `TurbulenceOperator` 的 `.phase = Random::get(...)`。
    turb: Option<(f32, f32, f32, f32, [f32; 3])>,
    /// `angularmovement`：`(drag, force)`；速度倍率走 `speed_mul`（与 WE 一致）。
    angmov: Option<(f32, [f32; 3])>,
    /// `animationmode == "randomframe"` ⇒ 每颗粒子固定一帧。
    random_frame: bool,
    /// `sequencemultiplier`（<=0 时按 1 处理，对齐 linux-WE `animSpeed`）。
    seq_mult: f32,
    /// `sizerandom` 取值喂 shader 前是否 **÷2**（= 参照实现语义，默认 **是**）。
    /// 依据：
    /// · `linux-wallpaperengineCParticle::createSizeRandomInitializer`：
    /// `p.size = (min + t^e*(max-min)) * sizeOverride / 2.0f`；
    /// · `早期实现SizeRandomProgram`：`value.size`（= rand × sizeOverride，
    /// 见 ）在写顶点时再 `* 0.5f`
    /// （`ParticleRawGenerator.cpp:398`）。
    /// 而 WE 官方顶点 shader `ComputeParticlePosition`（`common_particles.h:54-58`）把顶点里的
    /// size 当作**全宽**（`position + size*right*(uv-0.5) - ...` ⇒ 半宽 = size/2）。
    /// ⇒ 屏幕上的全宽 = `sizerandom × sizeOverride ÷ 2`。旧实现漏了那个 ÷2（块大一倍）。
    half_size: bool,
    /// emitter 局部偏移要过的**对象世界变换的上 3×3**（含 angles 旋转 + scale，列主序 `M[r][c]`）。
    /// `None` = 旧行为（偏移只乘 scale，不旋转）。见 lib.rs 的 `WE_PARTICLE_EMITTER_XFORM`。
    emit_xform: Option<[f32; 9]>,
    /// 精灵四边要过的**对象缩放**（`scale.x/scale.y`）+ 贴图高宽比。
    /// `Some([sx, sy])` ⇒ `build` 在 CPU 侧把「对象缩放 × 粒子自转」展开成**场景空间的真实四角**，
    /// 顶点里的 size 写 0（顶点 shader 的 `ComputeParticlePosition` 不再撑开）。
    /// 依据（三方一致）：WE 官方 `genericparticle.vert` 把 size 与中心点放进**同一个**
    /// `g_ModelViewProjectionMatrix`（`position = ComputeParticlePosition(uv, ratio, vec4(a_Position, size), …)`
    /// 之后才 `gl_Position = mul(vec4(position,1), MVP)`）；`linux-wallpaperengine`
    /// `CParticle::updateMatrices` 的模型矩阵 = `T(origin)·Rz(−z)·Ry(y)·Rx(−x)·S(scale)` 且
    /// `mvp = VP·model`；`早期实现SceneParticleObjectParser` 把粒子对象做成
    /// `SceneNode(origin, scale, angles)`（`RenderPosition` 只返回 `instance.position + local`）。
    /// ⇒ 精灵四边**与中心点过同一个变换**。旧实现只把 scale 乘在**发射点偏移**上、size 原样喂
    /// shader ⇒ 少乘了对象缩放：一条 `scale=4.062` 的光束覆盖面积只有它的 `1/(sx·sy)`（线性 `1/4.06`）。
    /// `None` = 旧行为（`WE_PARTICLE_SIZE_SCALE=0` 可回退）。
    quad_scale: Option<[f32; 2]>,
    /// `spritetrail` 的四边展开参数（`length, maxlength, minlength` = WE 的 `g_RenderVar0`）。
    /// `Some(...)` ⇒ `build` 在 CPU 侧按逐字复刻的 `ComputeParticleTrailTangents` +
    /// `ComputeParticlePosition` 算出四角，并把**对象缩放**作用在整个偏移上
    /// （与 `quad_scale` 对 sprite 做的是同一件事、同一份依据：WE 把粒子顶点与中心点放进
    /// **同一个** `g_ModelViewProjectionMatrix`）。旧实现把拖尾整条留在 GPU 侧 ⇒ 对象缩放
    /// 一点没作用到拖尾的宽/长上（`0.23653` 的官方预览场景会大 4 倍）。
    /// `None` = 旧行为（`WE_PARTICLE_SIZE_SCALE=0` 回退）。
    trail_cfg: Option<[f32; 3]>,
    /// 贴图高宽比（= 顶点 shader 的 `textureRatio`：`g_RenderVar1.w` / `g_Texture0Resolution.y÷x`）。
    tex_ratio: f32,
    /// 精灵表帧数：现在**由 shader 自己按寿命选帧**（`g_RenderVar1` 布局 +
    /// `a_TexCoordVec4C1.w` 的寿命进度），这里保留参数以便将来做 CPU 侧选帧。
    #[allow(dead_code)]
    seq_frames: u32,

    // ══ 本次新增的算子/初始化器状态（全部只在 `!legacy` 时被填）═════════════════
    /// 控制点在**场景坐标**里的位置（`origin + cp.offset × scale`；`id` 索引，最多 8 个）。
    cp: Vec<[f32; 3]>,
    /// `vortex`（绕控制点的涡旋力）。
    vortex: Option<VortexCfg>,
    /// `controlpointattract`（控制点向心/离心力）。
    attract: Option<AttractCfg>,
    /// `boids`（对齐/聚集/分离）。
    boids: Option<BoidsCfg>,
    /// `collisionquad`（有限矩形、单面碰撞）。
    collide: Option<CollideCfg>,
    /// `collisionsphere`（球面碰撞）。
    collide_sphere: Option<CollideSphereCfg>,
    /// `collisionplane`（无限平面碰撞）。
    collide_plane: Option<CollidePlaneCfg>,
    /// `collisionbox` / `collisionbounds`（轴对齐盒体）。
    collide_box: Vec<CollideBoxCfg>,
    /// `capvelocity`（速度模上限）。
    cap_velocity: Option<CapVelocityCfg>,
    /// `reducemovementnearcontrolpoint`（靠近控制点时减速；可多次出现）。
    reduce_movement: Vec<ReduceMovementCfg>,
    /// `maintaindistancetocontrolpoint`（把粒子约束在控制点球面上；可多次出现）。
    maintain_cp: Vec<MaintainDistanceCfg>,
    /// `maintaindistancebetweencontrolpoints`：把沿 CP0→CP1 的分量夹在线段内。
    maintain_between: bool,
    /// `oscillatesize`：`(freqmin, freqmax, scalemin, scalemax, phasemin, phasemax)`。
    osc_size: Option<[f32; 6]>,
    /// `mapsequencearoundcontrolpoint`（初始化器）。
    mapseq: Option<MapSeqCfg>,
    /// `mapsequencebetweencontrolpoints`（初始化器）。
    mapseq_between: Option<MapSeqBetweenCfg>,
    /// `remapvalue` 算子（按 preset 声明顺序执行；渲染期输出 opacity/size/color，
    /// 模拟期输出 velocity/speed/rotation/angularspeed/position）。
    remap_ops: Vec<RemapValueCfg>,
    /// `mapsequencearoundcontrolpoint` 的**跨粒子序号**（linux-WE 都是"每 spawn 一次 +1"）。
    seq_index: i32,
    /// `rope` / `ropetrail` 渲染器配置（`None` = 普通 sprite/spritetrail）。
    rope: Option<RopeCfg>,
    /// `ropetrail` 的每粒子位置历史（键 = `Particle.id`；`retain` 压缩数组后仍能对上）。
    trail_hist: std::collections::HashMap<u64, TrailHist>,
    /// `ropetrail` 采样累加器（秒）。
    trail_acc: f32,
    /// `g_RenderVar0.z`：距下一次采样点的比例（0..1，早期实现）。
    trail_time_offset: f32,
    /// 出生序号 / 唯一 id 的计数器（只增不减）。
    next_seq: u64,
    next_id: u64,
    // ── 事件子层（`children[].type = eventspawn/eventfollow/eventdeath`）──────────
    /// `None` = 普通层；`Some` = 本层由父粒子事件驱动。
    event_kind: Option<EventKind>,
    /// 子发射器**实例数上限**（`children[].maxcount`；缺省按父层容量兜底）。
    event_instances: u32,
    /// 本帧父粒子快照（lib.rs 在 update 前喂入；子层数组排在父层之前 ⇒ 滞后一帧）。
    event_snaps: Vec<EventSnap>,
    /// 上一帧的父粒子快照（用来检测出生/死亡事件）。
    event_prev: Vec<EventSnap>,
    /// `eventfollow` 的每父粒子发射累加器（键 = 父 id）。
    event_emit_acc: std::collections::HashMap<u64, f32>,
    /// 首次喂入快照时不要把全部现存父粒子当"刚出生"重复爆发（warmup 后）。
    event_seen_first: bool,
    /// 当前正在为哪个父粒子生成子粒子（`spawn` 读它来放事件载荷）。
    spawn_event: Option<EventSnap>,
    /// 事件子层的发射中心覆盖（父粒子位置）。
    spawn_base: Option<[f32; 3]>,
    /// `inheritinitialvaluefromevent` 的 (op, target) 列表。
    inherit_init: Vec<(u8, u8)>,
    /// `inheritvaluefromevent` 算子。
    inherit_ops: Vec<InheritCfg>,
    /// `layerimage` 发射器的**采样点**（场景坐标；由 lib.rs 从依赖的图片层解码后喂入）。
    layer_samples: Vec<[f32; 3]>,
    /// 与 `layer_samples` 一一对应的像素颜色（0..1）。
    layer_colors: Vec<[f32; 3]>,
    /// "Copy layer color"（flags 位 0x10000，layerimage 缺省开）。
    layer_copy_color: bool,
    /// `turbulentvelocityrandom` 的**噪声场采样点**（早期实现 `TurbulentVelocityRandomProgram::position`，
    /// 是程序级成员、跨 spawn 累积）：每抽一次初速就沿噪声方向推 `0.005 × timescale`，
    /// 于是相邻粒子拿到**逐渐变化**的方向（形成连贯的上升气流），而不是逐粒子独立随机。
    tvr_pos: [f32; 3],
    /// 发射器级音频响应（`emitter.audioprocessing*`）——按 早期实现用在**发射率**上。
    emit_audio: AudioCfg,
    /// `turbulentvelocityrandom` 的音频响应（本机 `2481886649` 的 ember/torch 用它）。
    init_audio: AudioCfg,
    /// `turbulence` 的音频响应（linux-WE 的 `audioprocessing*` 字段）。
    turb_audio: AudioCfg,
    /// 当前频谱快照（每帧刷新；没开音频功能时恒全 0 ⇒ 全部音频响应恒等）。
    /// 来源：`WE_AUDIO_SPECTRUM=1` 的真频谱（内核采集/喂入）或 `WE_AUDIO_BANDS` 静态值。
    audio: crate::audio::Spectrum,
    // ══ 本次：各算子的 blend-in/out 权重（见 [`Blend`]）；`None` = 该算子没写那四个字段 ══
    /// `oscillateposition` 的 blend。
    blend_osc: Option<Blend>,
    /// `oscillatealpha` 的 blend（本机唯一命中：`2887537617` 的 `fireflies`）。
    blend_osc_alpha: Option<Blend>,
    /// `oscillatesize` 的 blend。
    blend_osc_size: Option<Blend>,
    /// `turbulence` 的 blend。
    blend_turb: Option<Blend>,
    /// `controlpointattract` 的 blend。
    blend_attract: Option<Blend>,
    /// `vortex` 的 blend。
    blend_vortex: Option<Blend>,
}

impl ParticleSystem {
    pub fn new(
        preset: ParticlePreset,
        origin: [f32; 3],
        scale: [f32; 2],
        ov: &InstanceOverride,
        seq_frames: u32,
    ) -> Self {
        let mut gravity = [0.0, 0.0, 0.0];
        let mut drag = 0.0;
        let mut alpha_ops: Vec<AlphaOp> = Vec::new();
        let mut osc = None;
        let mut osc_alpha: Option<[f32; 6]> = None;
        let mut turb: Option<(f32, f32, f32, f32, [f32; 3])> = None;
        let mut angmov: Option<(f32, [f32; 3])> = None;
        let mut size_ops: Vec<(f32, f32, f32, f32)> = Vec::new();
        let mut color_ops: Vec<(f32, f32, [f32; 3], [f32; 3])> = Vec::new();
        // ── 本次新增（见各 `*Cfg` 的注释拿依据/默认值）──
        let mut osc_size: Option<[f32; 6]> = None;
        let mut attract: Option<AttractCfg> = None;
        let mut vortex: Option<VortexCfg> = None;
        let mut boids: Option<BoidsCfg> = None;
        let mut collide: Option<CollideCfg> = None;
        let mut collide_sphere: Option<CollideSphereCfg> = None;
        let mut collide_plane: Option<CollidePlaneCfg> = None;
        let mut collide_box: Vec<CollideBoxCfg> = Vec::new();
        let mut cap_velocity: Option<CapVelocityCfg> = None;
        let mut reduce_movement: Vec<ReduceMovementCfg> = Vec::new();
        let mut maintain_cp: Vec<MaintainDistanceCfg> = Vec::new();
        let mut maintain_between = false;
        let mut mapseq: Option<MapSeqCfg> = None;
        let mut mapseq_between: Option<MapSeqBetweenCfg> = None;
        let mut remap_ops: Vec<RemapValueCfg> = Vec::new();
        let mut inherit_init: Vec<(u8, u8)> = Vec::new();
        let mut inherit_ops: Vec<InheritCfg> = Vec::new();
        let mut init_audio = AudioCfg::default();
        let mut turb_audio = AudioCfg::default();
        // 本次：各算子的 blend-in/out（见 [`Blend`]）
        let mut blend_osc: Option<Blend> = None;
        let mut blend_osc_alpha: Option<Blend> = None;
        let mut blend_osc_size: Option<Blend> = None;
        let mut blend_turb: Option<Blend> = None;
        let mut blend_attract: Option<Blend> = None;
        let mut blend_vortex: Option<Blend> = None;
        // 湍流算子的 phase/speed 是\"每个算子抽一次\"，所以这里就要能抽随机数
        let mut rng = Rng(0x9E3779B9);
        for op in &preset.operator {
            match op.name.as_str() {
                "movement" => {
                    gravity = v3(&op.gravity, [0.0, 0.0, 0.0]);
                    drag = op.drag.unwrap_or(0.0);
                }
                "alphafade" => {
                    // ★ 缺省 0.5（三份参照一致），且是**归一化寿命位置**，不是秒：
                    //   Ice 的 `falling_debris` 只写 `fadeintime 0.3`，缺
                    //   `fadeouttime` ⇒ 旧代码让它整段寿命不透明、末尾突然消失；
                    //   Gaze 的 glow（fadein 0.5、缺 fadeout）则反过来整段几乎不透明。
                    let d = if alpha_default_on() { 0.5 } else { 0.0 };
                    alpha_ops.push(AlphaOp::Fade {
                        fadein: op.fadeintime.unwrap_or(d),
                        fadeout: op.fadeouttime.unwrap_or(d),
                    });
                }
                // `alphachange`：与 sizechange 同一套 `(starttime..endtime)` 寿命比例，
                // 但作用在 alpha 上（`p.alpha = p.initial.alpha × multiplier`，linux-WE
                // `createAlphaChangeOperator`）。WE 2.8.42 与 sizechange 共用同一套缺省
                // ⇒ startvalue=1 / endvalue=0 / starttime=0 / endtime=1。
                "alphachange" if !legacy() => {
                    let st = op.starttime.unwrap_or(0.0);
                    let en = op.endtime.unwrap_or(1.0);
                    let sv = op.startvalue.as_ref().map(|v| num_of(v, 1.0)).unwrap_or(1.0);
                    let ev = op.endvalue.as_ref().map(|v| num_of(v, 0.0)).unwrap_or(0.0);
                    alpha_ops.push(AlphaOp::Change { st, en, sv, ev });
                }
                // WE 的 sizechange：`p.size = p.initial.size × multiplier`（参照 CParticle.cpp:1160）
                "sizechange" => {
                    let st = op.starttime.unwrap_or(0.0);
                    let en = op.endtime.unwrap_or(1.0);
                    let sv = op.startvalue.as_ref().map(|v| num_of(v, 1.0)).unwrap_or(1.0);
                    // ★ 缺省 `endvalue = 0`（两参照一致：linux-WE `ObjectParser.cpp:696`
                    //   `it.user("endvalue", properties, 0.0f)`、早期实现
                    //   `float endvalue { 0.0f }`）。旧实现缺省 1.0 ⇒ 只写 `starttime`
                    //   的 sizechange（`ember.json`）完全不缩小；`torch.json` 的
                    //   `starttime 0.2 / startvalue 0.5` 也会从 0.5 涨回 1.0 而不是收到 0。
                    let ev = op.endvalue.as_ref().map(|v| num_of(v, 0.0)).unwrap_or(0.0);
                    size_ops.push((st, en, sv, ev));
                }
                // colorchange：同为"乘在初值上"，`startvalue`/`endvalue` 是 "r g b"
                "colorchange" => {
                    let st = op.starttime.unwrap_or(0.0);
                    let en = op.endtime.unwrap_or(1.0);
                    let sv = op
                        .startvalue
                        .as_ref()
                        .map(|v| vec3_of(v, [1.0, 1.0, 1.0]))
                        .unwrap_or([1.0, 1.0, 1.0]);
                    // ★ 缺省 `endvalue = "0 0 0"`：WE 2.8.42 的 colorchange 缺 `endvalue`
                    //   时按 "0 0 0" 处理（startvalue 才是 "1 1 1"）。
                    //   旧实现两边都用白 ⇒ 只写 startvalue 的 colorchange 不会把粒子压黑。
                    let ev = op
                        .endvalue
                        .as_ref()
                        .map(|v| vec3_of(v, [0.0, 0.0, 0.0]))
                        .unwrap_or([0.0, 0.0, 0.0]);
                    color_ops.push((st, en, sv, ev));
                }
                // 位移振荡：我们的简化实现（幅度取 scalemin/scalemax 的中点、sin 驱动）。
                // WE 默认 frequencymax=5、scale 0..1（早期实现 `FrequencyValue::ReadFromJson`）。
                "oscillateposition" => {
                    let fmax = op.frequencymax.unwrap_or(5.0);
                    let fmax = if fmax == 0.0 {
                        op.frequencymin.unwrap_or(0.0)
                    } else {
                        fmax
                    };
                    osc = Some((
                        op.frequencymin.unwrap_or(0.0),
                        fmax,
                        v3(&op.mask, [1.0, 0.0, 0.0]),
                        op.scalemin.unwrap_or(0.0),
                        op.scalemax.unwrap_or(1.0),
                    ));
                    blend_osc = Blend::from_op(op);
                }
                // `oscillatealpha`：alpha 按余弦在 [scalemin, scalemax] 之间摆动
                // （早期实现 `OscillateScalarOperator` + linux-WE `createOscillateAlphaOperator`）：
                // `multiplier = mix(scalemin, scalemax, (cos(w*age + phase)+1)/2)`，
                // 乘在 **alphafade 之后的 alpha** 上（参照把它叫 base，每帧刷新）。
                // 默认值：frequencymin 0 / frequencymax 10（=0 时退化成 frequencymin）、
                // scale 0..1、phase = rand(phasemin, phasemax + 2π)（linux-WE:1522）。
                "oscillatealpha" if !legacy() => {
                    let fmax = op.frequencymax.unwrap_or(10.0);
                    let fmax = if fmax == 0.0 {
                        op.frequencymin.unwrap_or(0.0)
                    } else {
                        fmax
                    };
                    osc_alpha = Some([
                        op.frequencymin.unwrap_or(0.0),
                        fmax,
                        op.scalemin.unwrap_or(0.0),
                        op.scalemax.unwrap_or(1.0),
                        op.phasemin.unwrap_or(0.0),
                        op.phasemax.unwrap_or(std::f32::consts::TAU),
                    ]);
                    blend_osc_alpha = Blend::from_op(op);
                }
                // `turbulence`：Perlin curl noise 扰动速度（早期实现 `TurbulenceOperator`：
                // 每粒子 `velocity += speed * speedOverride * normalize(curlNoise((pos + (phase + timescale*t)*x̂) * scale * 2)) * mask * dt`）。
                // phase/speed **每个算子抽一次**（不是每颗粒子）。默认 scale 0.01 / timescale 20 / speed 500..1000 / mask (1,1,0)。
                "turbulence" if !legacy() => {
                    let s = op.scale.unwrap_or(0.01);
                    let s = if s != 0.0 { s } else { 0.01 };
                    let ts = op.timescale.unwrap_or(20.0);
                    let smin = op.speedmin.unwrap_or(500.0);
                    let smax = op.speedmax.unwrap_or(1000.0);
                    let speed = rng.range(smin, smax.max(smin));
                    let phase = rng.range(
                        op.phasemin.unwrap_or(0.0),
                        op.phasemax.unwrap_or(0.0).max(op.phasemin.unwrap_or(0.0)),
                    );
                    turb = Some((s, ts, speed, phase, v3(&op.mask, [1.0, 1.0, 0.0])));
                    blend_turb = Blend::from_op(op);
                }
                // `angularmovement`：角速度积分（linux-WE `createAngularMovementOperator`）：
                // `rotation += angularVelocity*dt*speed`；`angularVelocity += force*dt*speed`；
                // `angularVelocity *= clamp(1 - drag*dt)`。初始 rotation/angularVelocity
                // 由 `rotationrandom` / `angularvelocityrandom` 初始化器给。
                "angularmovement" if !legacy() => {
                    angmov = Some((op.drag.unwrap_or(0.0), v3(&op.force, [0.0, 0.0, 0.0])));
                }
                // `oscillatesize`：与 `oscillatealpha` 完全同构（同一套 `FrequencyValue` 字段），
                // 只是乘在 **size** 上。依据：早期实现 （同一个
                // `OscillateScalarOperator`，`Target::Size`）+ `FrequencyValue::ReadFromJson`
                // （`oscillatesize` 的默认 `scalemin 0.8 / scalemax 1.2`，`frequencymax` 0 ⇒
                // 退化成 `frequencymin`）；linux-WE `CParticle.cpp:1540-1582`
                // （`createOscillateSizeOperator`）+ `ObjectParser.cpp:743-748`（同样的默认值）。
                "oscillatesize" if new_ops_on() => {
                    let fmax = op.frequencymax.unwrap_or(10.0);
                    let fmax = if fmax == 0.0 { op.frequencymin.unwrap_or(0.0) } else { fmax };
                    osc_size = Some([
                        op.frequencymin.unwrap_or(0.0),
                        fmax,
                        op.scalemin.unwrap_or(0.8),
                        op.scalemax.unwrap_or(1.2),
                        op.phasemin.unwrap_or(0.0),
                        op.phasemax.unwrap_or(std::f32::consts::TAU),
                    ]);
                    blend_osc_size = Blend::from_op(op);
                }
                // `controlpointattract`：见 `AttractCfg`（取 早期实现的公式与默认值）。
                "controlpointattract" if new_ops_on() => {
                    attract = Some(AttractCfg {
                        cp: cp_index(op.controlpoint),
                        origin: v3(&op.origin, [0.0, 0.0, 0.0]),
                        scale: op.scale.unwrap_or(512.0),
                        threshold: op.threshold.unwrap_or(512.0),
                        flags: op.flags.unwrap_or(2.0) as u32,
                    });
                    blend_attract = Blend::from_op(op);
                }
                // `vortex`（= WE 的 `vortex` 与 `vortex_v2`；两份参照实现的公式见 `VortexCfg`）。
                "vortex" | "vortex_v2" if new_ops_on() => {
                    vortex = Some(VortexCfg {
                        cp: cp_index(op.controlpoint),
                        flags: op.flags.unwrap_or(0.0) as u32,
                        axis: v3(&op.axis, [0.0, 0.0, 1.0]),
                        offset: v3(&op.offset, [0.0, 0.0, 0.0]),
                        distance_inner: op.distanceinner.unwrap_or(500.0),
                        distance_outer: op.distanceouter.unwrap_or(650.0),
                        speed_inner: op.speedinner.unwrap_or(2500.0),
                        speed_outer: op.speedouter.unwrap_or(0.0),
                        center_force: op.centerforce.unwrap_or(1.0),
                        ring_radius: op.ringradius.unwrap_or(300.0),
                        ring_width: op.ringwidth.unwrap_or(50.0),
                        ring_pull_distance: op.ringpulldistance.unwrap_or(50.0),
                        ring_pull_force: op.ringpullforce.unwrap_or(10.0),
                        audio_mode: op.audioprocessingmode.unwrap_or(0.0).max(0.0) as u32,
                    });
                    blend_vortex = Blend::from_op(op);
                }
                // `boids`：见 `BoidsCfg`（依据强度弱 —— 无参照实现，只有官方文案 + 字段名）。
                "boids" if new_ops_on() => {
                    boids = Some(BoidsCfg {
                        alignment: op.alignmentfactor.unwrap_or(0.0),
                        cohesion: op.cohesionfactor.unwrap_or(0.0),
                        separation: op.separationfactor.unwrap_or(0.0),
                        neighbour_threshold: op.neighborthreshold.unwrap_or(0.0),
                        // 没给 `separationthreshold` 时退回 `neighborthreshold`
                        // （编辑器把两者并列，语义上"分离"用的就是更近的那一圈）。
                        separation_threshold: op
                            .separationthreshold
                            .unwrap_or_else(|| op.neighborthreshold.unwrap_or(0.0)),
                    });
                }
                // `capvelocity`：见 `CapVelocityCfg`。
                "capvelocity" if new_ops_on() => {
                    cap_velocity = Some(CapVelocityCfg {
                        maxspeed: op.maxspeed.unwrap_or(100.0),
                        blend: Blend::from_op(op),
                    });
                }
                // `remapvalue`：见 [`RemapValueCfg`]。缺省与词汇表按 WE 2.8.42
                // 的字段语义实现。
                "remapvalue" if new_ops_on() => {
                    remap_ops.push(RemapValueCfg::from_op(op));
                }
                // `inheritvaluefromevent`：WE 缺省 input 是
                // `"setcoloropacity"`；每帧按 blend 窗口把父粒子
                // 的当前属性写进子粒子。
                "inheritvaluefromevent" if new_ops_on() => {
                    let inp = op.input.as_deref().unwrap_or("setcoloropacity");
                    if let Some((o, t)) = InheritCfg::from_input(inp) {
                        inherit_ops.push(InheritCfg {
                            op: o,
                            target: t,
                            blend: Blend::from_op(op),
                        });
                    }
                }
                // `maintaindistancebetweencontrolpoints`：把沿 CP0→CP1 的投影夹在
                // 线段内，垂直偏移保持不变（wallpaper-scene-renderer 同款）。
                "maintaindistancebetweencontrolpoints" if new_ops_on() => {
                    maintain_between = true;
                }
                // `maintaindistancetocontrolpoint`：见 `MaintainDistanceCfg`。
                "maintaindistancetocontrolpoint" if new_ops_on() => {
                    maintain_cp.push(MaintainDistanceCfg {
                        cp: cp_index(op.controlpoint),
                        distance: op.distance.unwrap_or(100.0),
                        variablestrength: op.variablestrength.unwrap_or(0.0),
                        blend: Blend::from_op(op),
                    });
                }
                // `reducemovementnearcontrolpoint`：见 `ReduceMovementCfg`。
                "reducemovementnearcontrolpoint" if new_ops_on() => {
                    reduce_movement.push(ReduceMovementCfg {
                        cp: cp_index(op.controlpoint),
                        distance_inner: op.distanceinner.unwrap_or(0.0),
                        distance_outer: op.distanceouter.unwrap_or(100.0),
                        reduction_inner: op.reductioninner.unwrap_or(1.0),
                        reduction_outer: op.reductionouter.unwrap_or(0.0),
                    });
                }
                // `collisionbox` / `collisionbounds`：见 `CollideBoxCfg`。
                "collisionbox" | "collisionbounds" if new_ops_on() => {
                    collide_box.push(CollideBoxCfg {
                        cp: cp_index(op.controlpoint),
                        half: v3(&op.halfsize, [1024.0, 1024.0, 256.0]),
                        restitution: op.restitution.unwrap_or(1.0),
                    });
                }
                // `collisionsphere`：见 `CollideSphereCfg`。
                "collisionsphere" if new_ops_on() => {
                    collide_sphere = Some(CollideSphereCfg {
                        cp: cp_index(op.controlpoint),
                        center: v3(&op.origin, [0.0, 0.0, 0.0]),
                        radius: op.radius.unwrap_or(100.0),
                        behavior: collision_behavior(op.collisionbehavior.as_deref(), 0),
                        bounce: op.bouncefactor.unwrap_or(1.0),
                    });
                }
                // `collisionplane`：见 `CollidePlaneCfg`。
                "collisionplane" if new_ops_on() => {
                    let nums: Vec<f32> = op
                        .plane
                        .split_whitespace()
                        .filter_map(|s| s.parse::<f32>().ok())
                        .collect();
                    let n = if nums.len() >= 3 {
                        let l = (nums[0] * nums[0] + nums[1] * nums[1] + nums[2] * nums[2])
                            .sqrt()
                            .max(1e-6);
                        [nums[0] / l, nums[1] / l, nums[2] / l]
                    } else {
                        [0.0, 1.0, 0.0]
                    };
                    collide_plane = Some(CollidePlaneCfg {
                        cp: cp_index(op.controlpoint),
                        normal: n,
                        plane_d: nums.get(3).copied().unwrap_or(0.0),
                        distance: op.distance.unwrap_or(0.0),
                        behavior: collision_behavior(op.collisionbehavior.as_deref(), 1),
                        bounce: op.bouncefactor.unwrap_or(1.0),
                    });
                }
                // `collisionquad`：见 `CollideCfg`（依据强度弱）。
                "collisionquad" if new_ops_on() => {
                    let size = v2s(&op.size, [0.0, 0.0]);
                    let behavior = match op.collisionbehavior.as_deref() {
                        Some("bounce") => 1u8,
                        Some("stop") => 2,
                        Some("kill") | Some("die") | Some("destroy") | Some("remove") => 3,
                        // WE 没写的默认取 "slide"（本机唯一一处的显式值也是它）
                        _ => 0,
                    };
                    collide = Some(CollideCfg {
                        center: v3(&op.origin, [0.0, 0.0, 0.0]),
                        half: [size[0].abs() / 2.0, size[1].abs() / 2.0],
                        behavior,
                        stop_rot: op.stoprotationoncollision.unwrap_or(0.0) != 0.0,
                    });
                }
                _ => {}
            }
        }
        // `turbulence` 的音频响应（linux-WE 把 `audioprocessing*` 挂在湍流算子上；
        // `ObjectParser.cpp:713-718` 给默认 mode 0 / bounds (0,1) / exponent 1 / freq 0..15）。
        for op in &preset.operator {
            if op.name == "turbulence" && new_ops_on() {
                turb_audio = audio_cfg(
                    op.audioprocessingmode,
                    None, // linux-WE 的湍流音频没有 `amount` 字段 ⇒ 用 早期实现默认 1.0
                    op.audioprocessingexponent,
                    &op.audioprocessingbounds,
                    (
                        op.audioprocessingfrequencystart,
                        op.audioprocessingfrequencyend,
                    ),
                );
            }
        }
        // `mapsequencebetweencontrolpoints`（初始化器）—— 取第一个出现的。
        // 隐式 count：早期实现取**第一个**
        // `maxtoemitperperiod > 0` 的发射器的该值，否则 2；`count` 显式写了就赢，
        // 但下限同样是 2（`MapSequenceBetweenControlPoints::ReadFromJson`）。
        let implicit_seq = preset
            .emitter
            .iter()
            .find(|e| e.maxtoemitperperiod as u32 > 0)
            .map(|e| e.maxtoemitperperiod as u32)
            .unwrap_or(2);
        for ini in &preset.initializer {
            if ini.name == "mapsequencebetweencontrolpoints" && new_ops_on() {
                let count = ini.count.unwrap_or(implicit_seq as f32).max(2.0) as u32;
                mapseq_between = Some(MapSeqBetweenCfg {
                    count,
                    cp_start: cp_index(ini.controlpointstart),
                    // 早期实现 `MapSequenceBetweenControlPoints` 的缺省 `controlpoint_end = 1`
                    // ；`cp_index(None)` 会落到 0 ⇒ 线段退化成点
                    // （官方 thunderbolt 就靠这个缺省）。
                    cp_end: cp_index(Some(ini.controlpointend.unwrap_or(1.0))),
                    mirror: ini.limitbehavior.eq_ignore_ascii_case("mirror")
                        || (ini.flags as i64 & 2) != 0,
                    arc_amount: ini.arcamount.unwrap_or(0.0),
                    arc_dir: v3(&ini.arcdirection, [0.0, 0.0, 0.0]),
                    size_reduction: ini.sizereductionamount.unwrap_or(0.0),
                });
            }
            if ini.name == "mapsequencearoundcontrolpoint" && new_ops_on() {
                mapseq = Some(MapSeqCfg {
                    cp: cp_index(ini.controlpoint),
                    count: ini.count.unwrap_or(1.0),
                    bounds: v2s(&ini.bounds, [0.0, 1.0]),
                    axis: v3(&ini.axis, [0.0, 0.0, 1.0]),
                    speed_min: vec3_of(&ini.speedmin, [0.0, 0.0, 0.0]),
                    speed_max: vec3_of(&ini.speedmax, [0.0, 0.0, 0.0]),
                });
            }
            // `inheritinitialvaluefromevent`：WE 的缺省 input 是
            // `"setcolor"`，词汇表来自输出糖表。
            if ini.name == "inheritinitialvaluefromevent" && new_ops_on() {
                let inp = ini.input.as_deref().unwrap_or("setcolor");
                if let Some(v) = InheritCfg::from_input(inp) {
                    inherit_init.push(v);
                }
            }
            // `turbulentvelocityrandom` 的音频响应（本机 `2481886649` 的 ember/torch）：
            // 依据强度**中**——字段名与 emitter 的 `audioprocessing*` 同族，公式借用
            // 早期实现 `AudioResponseScale`（同样的 amount/exponent/bounds 语义），但**没有参照实现**
            // 直接把它用在初始化器上，所以只调**初速**（最局部的一处），不动发射率。
            if ini.name == "turbulentvelocityrandom" && new_ops_on() {
                init_audio = audio_cfg(
                    ini.audioprocessingmode,
                    None,
                    ini.audioprocessingexponent,
                    &ini.audioprocessingbounds,
                    (
                        ini.audioprocessingfrequencystart,
                        ini.audioprocessingfrequencyend,
                    ),
                );
            }
        }
        // 发射器音频响应（早期实现把它用在发射率上；没音频时 `scale` 恒为 1.0）。
        // ⚠ `audioamount` / `audioexponent` 在 JSON 里**常常不写**，而 WE 的默认是
        // **1.0 / 1.0**（早期实现：`audioamount { 1.0f }`、
        // `audioexponent { 1.0f }`； 原样透传）。
        // 我们的 serde 默认是 0.0 ⇒ 会把 `scale` 算成 `1 + level×0 = 1`，
        // 等于"这条音频响应永远不生效"（实测 `2997301801` 的 emitter 就是这样：
        // 只有 `audioprocessingmode:3` + `audioprocessingbounds`，没写 amount）。
        // 所以这里把 0 当"未写"处理 ⇒ 回到 WE 的 1.0。
        let emit_audio = if new_ops_on() {
            preset
            .emitter
            .first()
            .map(|em| {
                audio_cfg(
                    Some(em.audioprocessingmode),
                    none_if_zero(em.audioamount),
                    none_if_zero(em.audioexponent),
                    &em.audiobounds,
                    (None, None),
                )
            })
            .unwrap_or_default()
        } else {
            AudioCfg::default()
        };
        // 控制点：`origin + offset × scale`（linux-WE 的非 worldSpace 分支；`id` 当槽号）。
        // 本次补上**对象级覆盖** `instanceoverride.controlpointN`：WE 编辑器里每个粒子
        // 对象实例都能单独拖 8 个控制点的坐标（本机 3 条场景用到：`1931934283` 6 处、
        // `2861113973` 2 处、`3571777169` 4 处）。语义取 **早期实现**（唯一实现了它的参照；
        // `linux-wallpaperengine` 的 `ParticleInstanceOverride` 根本没有控制点字段 ⇒ 两家分歧）：
        //  的 `UpdateControlpoints`——
        // · `offset = base_offset`（预设里的 `controlpoint[].offset`，**相对粒子系统原点**）
        // · 有覆盖时：`worldspace`（预设 flags 位 1 = 2）⇒ `offset = local_from_world × 覆盖值`
        // （覆盖值是**绝对世界/场景坐标**，与对象位置无关；早期实现
        // 注释：'the control point will always be at the same position in the world'）
        // 否则 ⇒ `offset += 覆盖值`（覆盖值是**相对对象原点**的局部偏移）
        // ⇒ 我们没有 早期实现那套 4×4 世界矩阵，改用与别的路径一致的近似：局部量乘对象 scale
        // 再加 `origin`；worldspace 时直接落在绝对坐标上（scale/origin 都不再作用）。
        // `WE_CP_OVERRIDE=0` 回旧行为（忽略覆盖）。
        let mut cp: Vec<[f32; 3]> = vec![[0.0, 0.0, 0.0]; 8];
        let mut cp_base: [[f32; 3]; 8] = [[0.0; 3]; 8];
        let mut cp_ws = [false; 8];
        for c in &preset.controlpoint {
            let slot = (c.id.max(0.0) as i32 as usize).min(7);
            let off = v3(&c.offset, [0.0, 0.0, 0.0]);
            cp_base[slot] = off;
            // 早期实现 `ParticleControlpoint::FlagEnum::worldspace = 1`（位掩码 2）
            cp_ws[slot] = (c.flags as i64) & 2 != 0;
            cp[slot] = [
                origin[0] + off[0] * scale[0],
                origin[1] + off[1] * scale[1],
                origin[2] + off[2],
            ];
        }
        // 对象级覆盖只改**被覆盖的**槽位 ⇒ 没有覆盖的对象逐位不变（`cp_override_on` 默认开）。
        if cp_override_on() && ov.has_cp_override() {
            for slot in 0..8 {
                if let Some(o) = ov.cp_override(slot) {
                    cp[slot] = if cp_ws[slot] {
                        o // 绝对世界/场景坐标（worldspace）
                    } else {
                        let b = cp_base[slot];
                        [
                            origin[0] + (b[0] + o[0]) * scale[0],
                            origin[1] + (b[1] + o[1]) * scale[1],
                            origin[2] + (b[2] + o[2]),
                        ]
                    };
                }
            }
        }
        if std::env::var("WE_DEBUG_CP").is_ok() {
            eprintln!(
                "[控制点] origin={origin:?} scale={scale:?} cp={cp:?} 覆盖={:?} mapseq={:?}",
                (0..8).map(|i| ov.cp_override(i)).collect::<Vec<_>>(),
                mapseq_between.map(|m| m.count)
            );
        }
        // 默认：`color`/`colorn` 是**替换**（WE 编辑器语义，早期实现 + wallpaper-scene-renderer）。
        // `WE_PARTICLE_COLOR_OVERRIDE=mult` 回到旧的“乘子”口径做 A/B。
        let color_replace =
            std::env::var("WE_PARTICLE_COLOR_OVERRIDE").ok().as_deref() != Some("mult");
        let color_override = if color_replace { ov.color_override() } else { None };
        let color_mul = if color_replace {
            [1.0, 1.0, 1.0]
        } else {
            ov.colorn
                .as_deref()
                .map(|s| v3(s, [1.0, 1.0, 1.0]))
                .unwrap_or([1.0, 1.0, 1.0])
        };
        let brightness = ov.brightness.unwrap_or(1.0);
        let seq_mult = if preset.sequencemultiplier > 0.0 {
            preset.sequencemultiplier
        } else {
            1.0
        };
        // `rope` 的分组大小来自 `mapsequencebetweencontrolpoints.count`（早期实现
        // `ParticleRawGenerator.cpp:371-377`）；没有该初始化器 ⇒ 全部存活粒子一组。
        // `WE_PARTICLE_LEGACY=1` 关掉新渲染器（逐字节回到旧画面，A/B 用）。
        let mut rope = if legacy() { None } else { preset.rope() };
        if let Some(rc) = rope.as_mut() {
            if rc.kind == RopeKind::Rope {
                rc.sequence_count = mapseq_between.map(|m| m.count);
            }
        }
        ParticleSystem {
            origin,
            scale: [scale[0].abs().max(0.001), scale[1].abs().max(0.001)],
            alpha: if override_ignored("ALPHA") {
                1.0
            } else {
                ov.alpha.unwrap_or(1.0)
            },
            rate_mul: if override_ignored("RATE") {
                1.0
            } else {
                ov.rate.unwrap_or(1.0)
            },
            rate_time: std::env::var("WE_PARTICLE_RATE_TIME").ok().as_deref() != Some("0"),
            count_mul: ov.count.unwrap_or(1.0),
            count_rate: count_rate_on(),
            size_mul: if override_ignored("SIZE") {
                1.0
            } else {
                ov.size.unwrap_or(1.0)
            },
            life_mul: ov.lifetime.unwrap_or(1.0),
            speed_mul: if override_ignored("SPEED") {
                1.0
            } else {
                ov.speed.unwrap_or(1.0)
            },
            color_mul,
            color_override,
            brightness,
            material_color: [1.0, 1.0, 1.0],
            base_color: [1.0, 1.0, 1.0],
            base_color_explicit: false,
            spawn_acc: 0.0,
            // 模拟时钟从 0 起；`starttime` 在第一次 `update` 时做**预模拟**
            // （见 `prewarm`）。旧实现把它当“延迟出场”，`Light shafts 0`
            // （starttime 10）要到第 10 秒才亮 —— 与 WE 的首帧稳态不符。
            time: 0.0,
            start_time: if preset.starttime.is_finite() {
                preset.starttime.max(0.0)
            } else {
                0.0
            },
            prewarmed: !starttime_prewarm(),
            legacy_delay: !starttime_prewarm(),
            // 默认 = 新语义（局部偏移不乘对象 sprite scale）；见字段注释。
            emit_scale: [1.0, 1.0],
            // 默认 [1,1] = 旧行为；`set_quad_scale`/`set_trail_scale` 会按对象 scale 覆盖。
            motion_scale: [1.0, 1.0],
            // 方向空间：默认 world（`lib.rs` 建层时传 `R·sign(s)`）；`local`/`legacy` ⇒ None。
            dir_m3: None,
            dir_space: dir_space(),
            gravity_local: gravity_local(),
            frame_mode: frame_mode(),
            frame_duration: 0.0,
            frame_speed: frame_speed(),
            rng,
            gravity,
            drag,
            alpha_ops,
            osc,
            osc_alpha,
            turb,
            angmov,
            // 诊断档 `WE_PARTICLE_RANDOMFRAME=1`：强制每颗粒子固定在一张随机帧，
            // 不随寿命播放整张精灵表。用来验证 WE 的“烟”是不是 randomframe 语义。
            random_frame: (preset.random_frame()
                || std::env::var("WE_PARTICLE_RANDOMFRAME").ok().as_deref() == Some("1"))
                && !legacy(),
            seq_mult,
            size_ops,
            color_ops,
            seq_frames: seq_frames.max(1),
            half_size: true,
            emit_xform: None,
            cp,
            vortex,
            attract,
            boids,
            collide,
            collide_sphere,
            collide_plane,
            collide_box,
            cap_velocity,
            reduce_movement,
            maintain_cp,
            maintain_between,
            osc_size,
            mapseq,
            mapseq_between,
            remap_ops,
            seq_index: 0,
            rope,
            trail_hist: std::collections::HashMap::new(),
            trail_acc: 0.0,
            trail_time_offset: 0.0,
            next_seq: 0,
            next_id: 0,
            event_kind: None,
            event_instances: 1,
            event_snaps: Vec::new(),
            event_prev: Vec::new(),
            event_emit_acc: std::collections::HashMap::new(),
            event_seen_first: false,
            spawn_event: None,
            spawn_base: None,
            inherit_init,
            inherit_ops,
            layer_samples: Vec::new(),
            layer_colors: Vec::new(),
            layer_copy_color: false,
            tvr_pos: [0.0, 0.0, 0.0],
            emit_audio,
            init_audio,
            turb_audio,
            audio: audio_now(),
            blend_osc,
            blend_osc_alpha,
            blend_osc_size,
            blend_turb,
            blend_attract,
            blend_vortex,
            particles: Vec::new(),
            preset,
            quad_scale: None,
            trail_cfg: None,
            tex_ratio: 1.0,
        }
    }

    /// 本帧写进 `a_TexCoordVec4C1.w` 的**精灵表寿命进度**（WE 官方顶点 shader 用它选帧：
    /// `ComputeSpriteFrame(frac(lifetime))` → `frame = floor(frac(lifetime) * numFrames)`，见 `common_particles.h:61-85`）。
///
    /// * `animationmode:"randomframe"` ⇒ **每颗粒子固定在一帧**：写它出生时抽的那个
    /// `rand ∈ [0,1)`（早期实现 `AnimationLifetime` 的 `RANDOMONE` 分支：
    /// `min(1-ε, max(0, value.random))`）⇒ 帧号 = `floor(rand × frames)`，一辈子不变。
///
    /// * 其余（`sequence` / 未声明）⇒ 按寿命推进：`frac(寿命比例 × sequencemultiplier)`。
    /// 同一式子在两份参照实现里都有：早期实现 `SEQUENCE` 分支 `(1 - lifetime/initial_lifetime) * sequence_multiplier`
    /// （`lifetime` 是**剩余**寿命 ⇒ 这就是 `age/life × mult`）；linux-WE `CParticle.cpp:299-301`
    /// `fmod(lifetimePos * frames * animSpeed, frames)` 再被 shader 除回帧数 ⇒ 等价。
    /// `sequencemultiplier` 为 null/0 时按 1 处理（linux-WE:279）。
    #[inline]
    fn frame_value(&self, p: &Particle) -> f32 {
        // 诊断档 `WE_PARTICLE_FRAME_FORCE=<0..1>`：把所有粒子钉在同一个精灵表位置。
        // 用来验证「`a_TexCoordVec4C1.w → ComputeSpriteFrame` 的帧号/行序」是否与
        // 素材一致（0 ⇒ 第 0 帧，63/64 ⇒ 最后一帧）；默认不设，不改变生产路径。
        if let Some(v) = std::env::var("WE_PARTICLE_FRAME_FORCE")
            .ok()
            .and_then(|s| s.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite())
        {
            return v.clamp(0.0, 1.0 - f32::EPSILON);
        }
        if self.random_frame {
            p.rand.min(1.0 - f32::EPSILON).max(0.0)
        } else if self.frame_mode == FrameMode::Loop && self.frame_speed > 1e-6 {
            // ★ 帧号按**素材时间 × 播放倍率**推进：`duration` = 整张序列一圈的
            //   素材秒数；`frame_speed` 默认 1.0 ⇒ 一圈 `duration` 秒
            //   （fog1 64 帧 × duration 1 s = 1 s 一圈；60 fps 下每帧 +1.07 帧）。
            //   `=0.25` 回到上一轮（4 s 一圈），`=0` 由下面的 `age/life` 分支接管。
            let period = (self.effective_frame_duration() / self.frame_speed).max(1e-4);
            (p.age * self.seq_mult / period).fract().max(0.0)
        } else {
            let t = p.age / p.life.max(1e-6);
            (t * self.seq_mult).fract().max(0.0)
        }
    }

    /// 一圈的素材秒数：`.tex-json` 的 `duration`，**素材没写时按 `帧数 / 30`**
    /// （WE 的默认序列播放率，30 fps）。
    ///
    /// 为什么需要这条兜底：不是每张精灵表都写 `duration`（旧实现没写就退回
    /// `age/life`，把整张表拉长到粒子寿命只播一遍 ⇒ 少帧的表看起来"卡/像被裁掉"）。
    /// 有 `duration` 的表（fog1 = 1 s / 64 帧）仍按作者值走，兜底不影响它们。
    #[inline]
    fn effective_frame_duration(&self) -> f32 {
        if self.frame_duration > 1e-4 {
            self.frame_duration
        } else {
            self.seq_frames.max(1) as f32 / 30.0
        }
    }


    /// `sizerandom` 结果喂 shader 前是否 ÷2（参照实现语义，默认 true）。
    /// `false` 回旧行为（块大一倍）做 A/B —— 对应 `WE_PARTICLE_SIZE_LEGACY=1`。
    pub fn set_half_size(&mut self, on: bool) {
        self.half_size = on;
    }

    /// ★ 材质颜色（见 `material_color` 字段）。由建层时从材质文件读出后传入；
    /// 没调用 ⇒ 白（= 材质无 color 字段的作者口径）。
    pub fn set_material_color(&mut self, c: [f32; 3]) {
        self.material_color = c;
    }

    /// ★ 逐级继承链的 tint（对象 → preset → 材质）以及"是否真有某一层写了颜色"。
    /// 默认口径下：显式写了才乘到 `colorrandom` 上；没写就保留 `colorrandom`。
    pub fn set_base_color(&mut self, c: [f32; 3], explicit: bool) {
        self.base_color = c;
        self.base_color_explicit = explicit;
    }

    /// 精灵四边要过的**对象缩放**（见 `quad_scale` 字段上的注释）。
    /// `scale = [1,1]` 是**自证模式**：CPU 展开的几何必须与旧路径（GPU 侧展开）逐像素一致
    /// ⇒ 用来验证旋转/尺寸代数没写反。
    pub fn set_quad_scale(&mut self, scale: [f32; 2], tex_ratio: f32) {
        self.quad_scale = Some(scale);
        // ★ 运动缩放与四边形缩放**同源**（同一个对象 scale）：尺寸与速度必须在一个空间。
        //   `abs`：负 scale 是镜像，只该翻转展布，不该把速度方向也翻过来。
        self.motion_scale = [scale[0].abs(), scale[1].abs()];
        self.tex_ratio = tex_ratio;
    }

    /// `spritetrail` 的四边：同样在 CPU 侧展开，但 `right/up` 来自**速度 + 眼位**
    /// 而不是粒子自转（见 `trail_cfg` 字段）。参数自带（`preset.renderer[0]`），
    /// 所以调用点只需给缩放/贴图比。`scale = [1,1]` 是**自证模式**（应与旧的 GPU 路径逐像素一致）。
    pub fn set_trail_scale(&mut self, scale: [f32; 2], tex_ratio: f32) {
        if let Some(t) = self.preset.trail() {
            self.trail_cfg = Some(t);
            self.quad_scale = Some(scale);
            // 同 `set_quad_scale`：运动缩放跟四边形缩放同源（取绝对值）。
            self.motion_scale = [scale[0].abs(), scale[1].abs()];
            self.tex_ratio = tex_ratio;
        }
    }

    /// 场景属性脚本驱动的**发射率乘子**（`instanceoverride.rate` 是 `{"script": …}` 时，
    /// 由 [`crate::propscript::NumScript`] 每帧算出）。语义与静态 `ov.rate` 完全相同：
    /// `发射率 = emitter.rate × rate_mul × 音频响应`。默认（不开 `WE_SCRIPT_AUDIO`）
    /// 永远走构造时的静态值 ⇒ 不碰这里。
    pub fn set_rate_mul(&mut self, v: f32) {
        self.rate_mul = v;
    }

    /// 发射率公式里的 rate 倍率：`rate_time` 模式下时间是倍率，发射公式不再乘，
    /// 否则会乘两次（发射率 = em.rate × rate × 每秒模拟时间 × rate）。
    #[inline]
    fn rate_scale(&self) -> f32 {
        if self.rate_time {
            1.0
        } else {
            self.rate_mul
        }
    }

    /// 让 emitter 的局部偏移过一遍**对象的世界变换上 3×3**（含 angles 旋转 + scale）。
    /// ⚠ 与 `world_of` 同语义：`v = M3 · (base_origin + dir·dist)`，然后**只把 v 的 y 反号**
    /// 再叠到（未镜像的）`origin` 上 —— 与 lib.rs 里"origin 取消那次 y 镜像"是同一套约定。
    /// 依据：`早期实现` 把粒子对象做成 `SceneNode(T(origin)·R(angles)·S(scale))`，
    /// 粒子局部坐标（含 emitter origin）整体过该节点 MVP（`RenderPosition` 返回局部坐标后由节点变换）；
    /// `linux-wallpaperengine` 只翻 y、不旋转（旧实现的来源）。本开关默认走 早期实现语义。
    pub fn set_emit_xform(&mut self, m3: [f32; 9]) {
        self.emit_xform = Some(m3);
    }

    /// 发射点**局部偏移**的缩放（见 [`ParticleSystem::emit_scale`]）。
    /// 默认 `[1,1]`；`WE_PARTICLE_EMITTER_SCALE=0` 时由 `lib.rs` 传对象 `scale` 回旧语义。
    pub fn set_emitter_scale(&mut self, s: [f32; 2]) {
        self.emit_scale = s;
    }

    /// **运动缩放**的显式覆盖（见 [`ParticleSystem::motion_scale`]）。
    /// `WE_PARTICLE_MOTION_SCALE=0` ⇒ `lib.rs` 传 `[1,1]` 回旧行为；默认值由
    /// `set_quad_scale`/`set_trail_scale` 按对象 scale 写入。
    pub fn set_motion_scale(&mut self, s: [f32; 2]) {
        self.motion_scale = s;
    }

    /// ★ **方向空间**：对象/父链的纯旋转 + `scale` 符号（行主序 `M[r][c]`）。
    /// 生产路径只在 `WE_PARTICLE_DIR_SPACE=world` 时由 `lib.rs` 传入；显式调用本
    /// setter（诊断/单测）则无条件生效，便于单独验证旋转数学。
    pub fn set_dir_xform(&mut self, m3: [f32; 9]) {
        self.dir_m3 = Some(m3);
    }

    /// 精灵表一圈的秒数（`.tex-json` 的 `duration`）。`WE_PARTICLE_FRAME_MODE=loop` 时
    /// 帧号 = `frac(age × seq_mult / duration)`；`0`/未设 ⇒ 退回寿命口径。
    pub fn set_frame_duration(&mut self, secs: f32) {
        self.frame_duration = secs.max(0.0);
    }

    /// 覆盖精灵表播放倍率（`WE_PARTICLE_FRAME_SPEED` 的测试入口；默认 0.25）。
    pub fn set_frame_speed(&mut self, speed: f32) {
        self.frame_speed = if speed.is_finite() { speed.max(0.0) } else { 0.25 };
    }

    /// **每帧**改发射器中心（父对象跟随用；见 `lib.rs` 的 `ParticleFollow`）。
    /// 只影响**之后**出生的粒子 —— 已经飞出去的粒子位置不变（WE 里父节点动时
    /// 子发射器跟着动，历史粒子留在世界里）。
    pub fn set_origin(&mut self, origin: [f32; 3]) {
        self.origin = origin;
    }

    /// 当前发射器中心（诊断/测试用）。
    pub fn emitter_center(&self) -> [f32; 3] {
        self.origin
    }

    /// 当前窗口实际使用的帧号序列（诊断打印用）。
    pub fn frame_count(&self) -> u32 {
        self.seq_frames
    }

    /// 诊断用（`WE_PARTICLE_GEOM=1`）：把「配置推出的落点」需要的参数一次性交出 ——
    /// `(emitter 名, directions, distancemin, distancemax, sizerandom min, sizerandom max, speedmin, speedmax)`。
    /// 距离/速度都是 **vec3/标量按 WE 语义**（`boxrandom` 的盒子逐轴，见 `Emitter` 注释）。
    /// 只读，不改任何状态（默认路径不调用）。
    pub fn emitter_debug(&self) -> (String, [f32; 3], [f32; 3], [f32; 3], f32, f32, f32, f32) {
        let em = self.preset.emitter.first();
        let name = em.map(|e| e.name.clone()).unwrap_or_default();
        let dir = em
            .map(|e| v3(&e.directions, [1.0, 1.0, 0.0]))
            .unwrap_or([1.0, 1.0, 0.0]);
        let dmn = em
            .map(|e| vec3_of(&e.distancemin, [0.0; 3]))
            .unwrap_or([0.0; 3]);
        let dmx = em
            .map(emitter_distancemax)
            .unwrap_or([0.0; 3]);
        let smin0 = em.map(|e| e.speedmin).unwrap_or(0.0);
        let smax0 = em.map(|e| e.speedmax).unwrap_or(0.0);
        let mut smn = 0.0f32;
        let mut smx = 0.0f32;
        for ini in &self.preset.initializer {
            if ini.name == "sizerandom" {
                smn = v2f(&ini.min, [10.0, 10.0])[0];
                smx = v2f(&ini.max, [50.0, 50.0])[0];
            }
        }
        (name, dir, dmn, dmx, smn, smx, smin0, smax0)
    }

    /// 诊断用：第一个 emitter 的**局部原点**（对象局部空间，**未**乘对象 `scale`）。
    /// `lib.rs` 的 `WE_PARTICLE_GEOM=1` 用它算「配置推出的发射中心」（见那里的 `[粒子落点]` 行）。
    /// 只读，不改任何状态（默认路径不调用）。
    /// 为什么单列一个：`emitter_debug` 返回的是方向/距离/尺寸区间，**没有原点**；
    /// 而「这层到底落在画布哪儿」的第一判据就是 `对象 origin + emitter.origin × 对象 scale`
    /// （`2482408967` 的 Sakura 层 0px 就是发射中心被 `scale.y=4.31616` 放大到画布外）。
    pub fn emitter_origin_debug(&self) -> [f32; 3] {
        self.preset
            .emitter
            .first()
            .map(|e| v3(&e.origin, [0.0, 0.0, 0.0]))
            .unwrap_or([0.0, 0.0, 0.0])
    }

    pub fn count(&self) -> usize {
        self.particles.len()
    }

    /// 逐颗粒子快照 `(age, pos, vel)` —— `WE_DEBUG_BOIDS_DUMP=1` 用。
    /// 定位"邻居到底长什么样"（两颗是不是同一帧生成、年龄差多少）时必需的原始数据。
    pub fn particle_dump(&self) -> Vec<(f32, [f32; 3], [f32; 3])> {
        self.particles
            .iter()
            .map(|p| (p.age, p.pos, p.vel))
            .collect()
    }

    /// 这个实例的**有效**变换（`(origin, scale)`）—— 诊断/复现用。
    /// ⚠ 离线探针（`boids_probe` / `particle_probe`）必须在 `--origin/--scale` 里给**同样的值**，
    /// 否则粒子布局与渲染器不同（本机 `3571777169` 的对象 426 就带 `parent: 385`，
    /// 渲染器走的是**父链合成后**的变换：物体自己写的 `1028.97` 并不是粒子实际落点）。
    pub fn xform(&self) -> ([f32; 3], [f32; 2]) {
        (self.origin, self.scale)
    }

    /// `boids` 诊断（`WE_DEBUG_BOIDS`；**只读，不改物理**）。
    /// 有 `boids` 算子时返回本帧快照，否则 `None`（没这个算子的层不留噪声）。
    pub fn boids_stats(&self) -> Option<BoidsStats> {
        let b = self.boids?;
        let n = self.particles.len();
        let (nt, st) = (b.neighbour_threshold, b.separation_threshold);
        // 质心（位置）单独算：速度均值不是位置均值，同向度用 `vsum` 直接比。
        let mut csum = [0.0f32; 3];
        let mut vsum = [0.0f32; 3];
        for p in &self.particles {
            for k in 0..3 {
                csum[k] += p.pos[k];
                vsum[k] += p.vel[k];
            }
        }
        let centre = if n == 0 {
            [0.0; 3]
        } else {
            [csum[0] / n as f32, csum[1] / n as f32, csum[2] / n as f32]
        };
        let mut s = BoidsStats {
            alive: n,
            with_neighbour: 0,
            with_separation: 0,
            max_neighbours: 0,
            mean_neighbours: 0.0,
            min_pair_dist: 0.0,
            mean_pair_dist: 0.0,
            max_pair_dist: 0.0,
            mean_speed: 0.0,
            max_speed: 0.0,
            vel_coherence: 0.0,
            rms_radius: 0.0,
            mean_inward_speed: 0.0,
            neighbour_threshold: nt,
            separation_threshold: st,
        };
        if n == 0 {
            return Some(s);
        }
        let (mut sp_sum, mut sp_max, mut r2, mut inward) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let (mut dmin, mut dsum, mut dmax, mut pairs) = (f32::MAX, 0.0f32, 0.0f32, 0usize);
        let (mut nb_sum, mut nb_cnt) = (0usize, 0usize);
        for (i, p) in self.particles.iter().enumerate() {
            let sp = len3(p.vel);
            sp_sum += sp;
            sp_max = sp_max.max(sp);
            let to_c = [centre[0] - p.pos[0], centre[1] - p.pos[1], centre[2] - p.pos[2]];
            let d = len3(to_c);
            r2 += d * d;
            if d > 1e-6 {
                inward += dot3(p.vel, [to_c[0] / d, to_c[1] / d, to_c[2] / d]);
            }
            let mut nb = 0usize;
            for (j, q) in self.particles.iter().enumerate() {
                if i == j {
                    continue;
                }
                let dd = [
                    q.pos[0] - p.pos[0],
                    q.pos[1] - p.pos[1],
                    q.pos[2] - p.pos[2],
                ];
                let dist = len3(dd);
                if dist <= 1e-4 {
                    continue;
                }
                if j > i {
                    dmin = dmin.min(dist);
                    dmax = dmax.max(dist);
                    dsum += dist;
                    pairs += 1;
                }
                if nt > 0.0 && dist < nt {
                    nb += 1;
                }
                if st > 0.0 && dist < st {
                    s.with_separation += 1;
                }
            }
            if nb > 0 {
                s.with_neighbour += 1;
            }
            s.max_neighbours = s.max_neighbours.max(nb);
            nb_sum += nb;
            nb_cnt += 1;
        }
        s.with_separation /= 2; // 上面按有序对累的，除 2 才是粒子数
        s.mean_speed = sp_sum / n as f32;
        s.max_speed = sp_max;
        s.vel_coherence = if sp_sum > 1e-9 { len3(vsum) / sp_sum } else { 0.0 };
        s.rms_radius = (r2 / n as f32).sqrt();
        s.mean_inward_speed = inward / n as f32;
        s.mean_neighbours = if nb_cnt > 0 {
            nb_sum as f32 / nb_cnt as f32
        } else {
            0.0
        };
        s.min_pair_dist = if pairs > 0 { dmin } else { 0.0 };
        s.mean_pair_dist = if pairs > 0 { dsum / pairs as f32 } else { 0.0 };
        s.max_pair_dist = if pairs > 0 { dmax } else { 0.0 };
        Some(s)
    }

    /// 这个系统**实际**允许的粒子上限（= maxcount × count override，与 `update` 同一条公式）。
    /// 建 GL 批的容量必须用它 —— 之前建批只看了 `maxcount`，而模拟乘了 override，
    /// 萤火多长一颗就 66 顶点 > 60 容量 ⇒ 报错 ⇒ 内核丢掉整个渲染器重建。
    pub fn capacity(&self) -> usize {
        (self.preset.maxcount * self.count_mul).clamp(1.0, 4096.0) as usize
    }

    /// 把本层设为事件子层（`children[].type` + 实例数上限）。容量由调用方在
    /// **建层之前**把 `preset.maxcount × 实例数` 预乘好（批缓冲要用同一个数）。
    pub fn set_event_kind(&mut self, kind: EventKind, instances: u32) {
        self.event_kind = Some(kind);
        self.event_instances = instances.max(1);
    }

    /// `layerimage` 发射器：由 lib.rs 解码依赖图片层后喂入的采样点（场景坐标）、
    /// 每点颜色与 "Copy layer color" 开关。
    pub fn set_layer_image_samples(
        &mut self,
        samples: Vec<[f32; 3]>,
        colors: Vec<[f32; 3]>,
        copy_color: bool,
    ) {
        self.layer_samples = samples;
        self.layer_colors = colors;
        self.layer_copy_color = copy_color;
    }

    /// lib.rs 每帧喂入父粒子快照（子层数组排在父层之前 ⇒ 用的是上一帧的父状态）。
    pub fn set_event_parents(&mut self, snaps: &[EventSnap]) {
        self.event_snaps.clear();
        self.event_snaps.extend_from_slice(snaps);
    }

    /// 生成本层**当前**粒子的事件快照（父层被事件子层读取）。`alpha` 是本层 alpha
    /// 的近似（真实 alpha 在渲染期由 alphafade/remap 等决定）。
    pub fn event_snapshot(&self) -> Vec<EventSnap> {
        let alpha = self.alpha;
        self.particles
            .iter()
            .map(|p| EventSnap {
                id: p.id,
                pos: p.pos,
                vel: p.vel,
                color: p.color,
                size: p.size,
                alpha: (p.alpha0 * alpha).clamp(0.0, 1.0),
                rot: p.rot,
                light: p.color,
                ang_vel: p.ang_vel,
            })
            .collect()
    }

    /// 顶点批要预留的**粒子当量**：`ropetrail` 每颗粒子最多出 `segments` 个绳段
    /// （早期实现：`capacity = mesh_capacity × trail_length`）。
    /// 其它渲染器 = [`Self::capacity`]。总量封顶 65536 个粒子当量（约 26 MB 顶点缓冲）。
    pub fn vertex_capacity(&self) -> usize {
        match self.rope {
            Some(RopeCfg {
                kind: RopeKind::RopeTrail,
                segments,
                ..
            }) => self.capacity().saturating_mul(segments as usize).min(65536),
            _ => self.capacity(),
        }
    }

    /// `g_RenderVar0`：`ropetrail` ⇒ `(length, 0, timeOffset, segmentMaxCount)`
    /// （WE `genericropeparticle.vert` 的 `in_SegmentUVTimeOffset` / `in_SegmentMaxCount`；
    /// `.z` 每帧变，见 [`Self::trail_time_offset`]）。`rope` 不读它 ⇒ 全 0。
    pub fn render_var0(&self) -> [f32; 4] {
        match self.rope {
            Some(RopeCfg {
                kind: RopeKind::RopeTrail,
                length,
                segments,
                ..
            }) => [length, 0.0, self.trail_time_offset, segments as f32],
            _ => [0.0; 4],
        }
    }

    /// `remapvalue` 的输入源 → `(vec3, 是否标量)`。
    /// 枚举顺序与 WE 的 20 项词汇表一致（见 [`RemapValueCfg`]）。
    fn remap_input(
        r: &RemapValueCfg,
        p: &Particle,
        alpha: f32,
        size: f32,
        color: [f32; 3],
        cp: &[[f32; 3]],
        origin: [f32; 3],
        time: f32,
    ) -> ([f32; 3], bool) {
        let scalar = |v: f32| ([v, v, v], true);
        match r.input {
            0 => scalar(p.age / p.life.max(1e-6)), // lifetimefraction
            1 => scalar(p.life),                   // maxlifetime
            2 => scalar(size),
            3 => scalar(alpha),
            4 => scalar(len3(p.vel)), // speed
            5 => (p.rot, false),
            6 => scalar(len3(p.ang_vel)), // angularspeed
            7 => {
                let cp = cp[r.in_cp0];
                scalar(len3([p.pos[0] - cp[0], p.pos[1] - cp[1], p.pos[2] - cp[2]]))
            }
            8 => {
                let cp0 = cp[r.in_cp0];
                let cp1 = cp[r.in_cp1];
                let line = [cp1[0] - cp0[0], cp1[1] - cp0[1], cp1[2] - cp0[2]];
                let len2 = dot3(line, line);
                let t = if len2 > 1e-9 {
                    (dot3(
                        [p.pos[0] - cp0[0], p.pos[1] - cp0[1], p.pos[2] - cp0[2]],
                        line,
                    ) / len2)
                        .clamp(0.0, 1.0)
                } else {
                    0.0
                };
                scalar(t)
            }
            // runtime / layertime / particlesystemtime：本渲染器只有一个模拟时钟。
            9 | 11 | 12 => scalar(time),
            10 => {
                let secs = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs_f64())
                    .unwrap_or(0.0);
                scalar((secs.rem_euclid(86400.0) / 86400.0) as f32)
            }
            13 => (color, false),
            14 => (p.pos, false),
            15 => (p.vel, false),
            16 => (cp[r.in_cp0], false),
            17 => {
                let cp = cp[r.in_cp0];
                ([p.pos[0] - cp[0], p.pos[1] - cp[1], p.pos[2] - cp[2]], false)
            }
            18 => {
                let cp = cp[r.in_cp0];
                let mut d = [cp[0] - p.pos[0], cp[1] - p.pos[1], cp[2] - p.pos[2]];
                let l = len3(d);
                if l > 1e-9 {
                    d = [d[0] / l, d[1] / l, d[2] / l];
                } else {
                    d = [0.0; 3];
                }
                (d, false)
            }
            19 => (origin, false),
            _ => scalar(0.0),
        }
    }

    /// `remapvalue` 的**模拟期**输出（velocity / speed / rotation / angularspeed / position）。
    /// 每个子步执行一次（WE 的算子按 tick 执行，多个乘法输出会逐帧累积）。
    /// `cp`/`origin`/`time`/`alpha_mul` 从 `self` 复制进来 —— 调用点在
    /// `self.particles.iter_mut()` 里，不能再借 `self`。
    fn apply_remap_sim(
        ops: &[RemapValueCfg],
        cp: &[[f32; 3]],
        origin: [f32; 3],
        time: f32,
        alpha_mul: f32,
        p: &mut Particle,
    ) {
        if ops.is_empty() {
            return;
        }
        let t01 = p.age / p.life.max(1e-6);
        let alpha = p.alpha0 * alpha_mul;
        let size = p.size;
        let color = p.color;
        for r in ops {
            let out = r.output;
            if !matches!(out, 4 | 5 | 6 | 14 | 15) {
                continue;
            }
            let blend = r.blend.map(|b| b.weight(t01)).unwrap_or(1.0);
            let (raw, sc) = Self::remap_input(r, p, alpha, size, color, cp, origin, time);
            let mapped = remap_value(r, raw, sc);
            match out {
                // speed：改速度**模长**，方向保留（`remap` = 直接设定）。
                4 => {
                    let sp = len3(p.vel);
                    let ns = remap_apply(r.op, sp, mapped[0], blend);
                    if sp > 1e-9 {
                        let k = ns / sp;
                        p.vel = [p.vel[0] * k, p.vel[1] * k, p.vel[2] * k];
                    }
                }
                5 => p.rot = remap_apply_vec(r.op, p.rot, mapped, r.out_comp, blend),
                6 => {
                    let sp = len3(p.ang_vel);
                    let ns = remap_apply(r.op, sp, mapped[0], blend);
                    if sp > 1e-9 {
                        let k = ns / sp;
                        p.ang_vel = [p.ang_vel[0] * k, p.ang_vel[1] * k, p.ang_vel[2] * k];
                    }
                }
                14 => p.pos = remap_apply_vec(r.op, p.pos, mapped, r.out_comp, blend),
                15 => p.vel = remap_apply_vec(r.op, p.vel, mapped, r.out_comp, blend),
                _ => {}
            }
        }
    }

    /// `remapvalue` 的**渲染期**输出（opacity / size / color）：在 `build` 里按
    /// `alpha`/`size`/`col` 的当前值应用（输入 opacity/size/color 也看到当前值）。
    fn apply_remap_render(
        &self,
        p: &Particle,
        mut a: f32,
        mut size: f32,
        mut col: [f32; 3],
        t01: f32,
    ) -> (f32, f32, [f32; 3]) {
        for r in &self.remap_ops {
            let out = r.output;
            if !matches!(out, 2 | 3 | 13) {
                continue;
            }
            let blend = r.blend.map(|b| b.weight(t01)).unwrap_or(1.0);
            let (raw, sc) =
                Self::remap_input(r, p, a, size, col, &self.cp, self.origin, self.time);
            let mapped = remap_value(r, raw, sc);
            match out {
                3 => a = remap_apply(r.op, a, mapped[0], blend),
                2 => size = remap_apply(r.op, size, mapped[0], blend),
                13 => col = remap_apply_vec(r.op, col, mapped, r.out_comp, blend),
                _ => {}
            }
        }
        (a, size, col)
    }


    /// 把一粒子的局部 `(pos, vel)` 过 [`Self::dir_m3`]（方向空间）后的**场景**值。
    /// 诊断/探针必须看这个 —— `WE_PARTICLE_DIR_SPACE=world` 时转过去的方向才与 dump
    /// 一致（默认 local 下 `dir_m3` 为 `None`，两者相同）。
    fn world_pv(&self, p: &Particle) -> ([f32; 3], [f32; 3]) {
        match self.dir_m3 {
            None => (p.pos, p.vel),
            Some(m) => {
                let o = self.origin;
                let r = [p.pos[0] - o[0], p.pos[1] - o[1], p.pos[2] - o[2]];
                let pos = [
                    o[0] + m[0] * r[0] + m[1] * r[1] + m[2] * r[2],
                    o[1] + m[3] * r[0] + m[4] * r[1] + m[5] * r[2],
                    o[2] + m[6] * r[0] + m[7] * r[1] + m[8] * r[2],
                ];
                let vel = [
                    m[0] * p.vel[0] + m[1] * p.vel[1] + m[2] * p.vel[2],
                    m[3] * p.vel[0] + m[4] * p.vel[1] + m[5] * p.vel[2],
                    m[6] * p.vel[0] + m[7] * p.vel[1] + m[8] * p.vel[2],
                ];
                (pos, vel)
            }
        }
    }

    /// 诊断聚合量（`WE_PARTICLE_PROBE`，只读、不改物理）：一行 = 一个系统**本帧后**的状态。
    /// 用来回答 那种「慢帧下粒子是不是丢了物理时间」——判据必须是位置/寿命/速度的
    /// 数值对比，不是"看起来慢"。默认不设环境变量 ⇒ 调用方一行都不写。
    pub fn probe_line(&self, name: &str) -> String {
        let n = self.particles.len();
        let (mut px, mut py, mut pz) = (0.0f64, 0.0f64, 0.0f64);
        let (mut sp2, mut age, mut life) = (0.0f64, 0.0f64, 0.0f64);
        for p in &self.particles {
            let (pos, vel) = self.world_pv(p);
            px += pos[0] as f64;
            py += pos[1] as f64;
            pz += pos[2] as f64;
            sp2 += (vel[0] * vel[0] + vel[1] * vel[1] + vel[2] * vel[2]) as f64;
            age += p.age as f64;
            life += p.life as f64;
        }
        let inv = if n > 0 { 1.0 / n as f64 } else { 0.0 };
        format!(
            "{name}\tt={:.4}\tn={n}\tpos=({:.3},{:.3},{:.3})\tsp2={:.3}\tage={:.4}\tlife={:.4}",
            self.time,
            px * inv,
            py * inv,
            pz * inv,
            sp2 * inv,
            age * inv,
            life * inv
        )
    }

    /// 推进 dt 秒：**照单全收**（`dt` 上限与主循环一致 0.25 s），内部按 ≤1/30 s 的子步积分。
    /// 以前这里把 `dt` 再夹到 0.1 s ⇒ 单圈 >100 ms 时粒子**系统性丢物理时间**
    /// （ 实测转储期间每圈 222.5 ms ⇒ 只进 45% 的时间，看起来"慢一半"）
    /// 而场景其余部分（`g_Time`、网格动画、脚本标量）走的是主循环夹过的 0.25 s
    /// ⇒ 慢帧时粒子与画面其余部分**脱同期**。
    /// 现在：总时长一分不丢，但一步也不跨太远（欧拉积分在大步长下会过冲/穿模）。
    /// WE `starttime`：**首帧前预模拟**若干秒，让粒子在壁纸刚出现时已经是稳态。
    /// 步长与离线确定性口径一致（1/30 s）；上限 60 s 防止脏数据写出天量 `starttime`
    /// 把加载卡死（正常素材 ≤ 20 s）。
    fn prewarm(&mut self) {
        const PREWARM_DT: f32 = 1.0 / 30.0;
        const PREWARM_MAX_SECS: f32 = 60.0;
        let target = self.start_time.min(PREWARM_MAX_SECS);
        self.start_time = 0.0;
        if target <= 0.0 {
            return;
        }
        let steps = (target / PREWARM_DT).floor() as usize;
        for _ in 0..steps {
            self.step(PREWARM_DT);
        }
    }

    pub fn update(&mut self, dt: f32) {
        // 首帧前按 WE 语义预模拟 `starttime` 秒（早期实现 `ParticleSubSystem::Warmup`
        // 与 wallpaper-scene-renderer `ParticleSystem::PreSimulate` 都是“首帧前先跑”）。
        // 惰性执行保证 `lib.rs` 的 quad/motion/emit 等 setter 已经生效。
        if !self.prewarmed {
            self.prewarmed = true;
            self.prewarm();
        }
        let dt = dt.clamp(0.0, 0.25);
        // `WE_PARTICLE_RATE_TIME`（默认开）：rate 是**时间倍率**。把 dt 整体乘上去，
        // 老化/运动/发射累加器都按缩放后的时间走；发射公式里则不再乘 rate
        // （见 `rate_scale`），否则会乘两次。`=0` 回旧口径（只乘发射率）。
        let dt = if self.rate_time {
            (dt * self.rate_mul.max(0.0)).clamp(0.0, 0.25)
        } else {
            dt
        };
        // 正常路径（60 fps 的 16.7 ms、离线 1/30 的 33.3 ms）**只有一次子步、步长就是 dt**
        // ⇒ 与改动前逐字节相同。
        // ⚠ 必须带容差：`dt` 是**墙钟差值**（`now - self.time`），1/30 的累加结果实测比常量
        // 大 1 个 ulp（`0.1+1/30-0.1 = 0.033333343 > 0.033333335`）。直接比 `<= MAX_SUBSTEP`
        // 会把离线 1/30 口径误判成"两步"⇒ 像素不再逐字节相同（本次就是这么撞出来的）。
        let cap = MAX_SUBSTEP * (1.0 + SUBSTEP_EPS);
        if dt <= cap {
            self.step(dt);
            return;
        }
        // 子步**踩在绝对时间的 1/30 网格上**：先走到下一个网格点，然后整步 1/30，末尾吃余量。
        // 这样慢帧与"1/30 口径"的发射量化边界**落在同一组时刻**上（发射按步边重量化），
        // 位置/岁数才真正可比；`dt/n` 均分（0.25/8 = 31.25 ms）会统统偏离网格。
        let mut left = dt;
        while left > 0.0 {
            let phase = self.time.rem_euclid(MAX_SUBSTEP);
            let mut d = MAX_SUBSTEP - phase;
            if !(d > SUBSTEP_EPS) {
                d = MAX_SUBSTEP;
            }
            if d > left {
                d = left;
            }
            self.step(d);
            left -= d;
        }
    }

    /// 一个积分子步：先发射，再逐粒子积分 + 老化。`dt` 必须已在 `[0, MAX_SUBSTEP]` 内。
    fn step(&mut self, dt: f32) {
        self.time += dt;
        // 旧口径（`WE_PARTICLE_STARTTIME=delay`）：到点之前不发射（A/B 用）。
        if self.legacy_delay && self.time < self.start_time {
            return;
        }
        let maxcount = self.capacity();

        // 频谱每帧刷新一次（内核采集线程/控制面随时在写；没开功能时是全 0 ⇒ 恒等）。
        // 放在这里而不是构造时：真频谱是**随时间变化**的，这是"音频响应真正生效"的前提。
        self.audio = audio_now();

        // 发射：rate 是"每秒几个"，乘 override 的 rate
        // 音频响应（早期实现把它乘在发射率上；`AudioResponseScale` 在**没有音频**时返回 1.0
        // ⇒ 本机默认一个粒子都不会多也不会少）。
        if let Some(em) = self.preset.emitter.first().cloned() {
            if self.event_kind.is_some() {
                // 事件子层：粒子由父粒子出生/死亡/跟随事件驱动（见 `event_emit`）。
                self.event_emit(&em, dt);
            } else {
                // count 覆盖同时缩发射率（WE 的 count = 粒子数量倍率；见 `count_rate`）。
                let count_r = if self.count_rate {
                    self.count_mul
                } else {
                    1.0
                };
                let rate = (em.rate * count_r * self.rate_scale() * self.emit_audio.scale(&self.audio))
                    .max(0.0);
                self.spawn_acc += rate * dt;
                while self.spawn_acc >= 1.0 && self.particles.len() < maxcount {
                    self.spawn_acc -= 1.0;
                    let p = self.spawn(&em);
                    self.particles.push(p);
                }
            }
        }

        let life_mul = self.life_mul;
        let speed = self.speed_mul;
        // ★ 实例 `speed` 倍率也乘在**重力加速度**上（linux-WE
        //   `CParticle.cpp:1040`：`p.velocity += gravity * dt * speed`）。以前只乘
        //   初速/湍流力、漏了重力 ⇒ 有 speed override 的层（本场景 Ash speed=5、
        //   Torch speed=2.99）轨迹完全不同：灰落得慢、火星下坠得浅。
        //   `WE_PARTICLE_GRAVITY_SPEED=0` 回旧行为。
        let gravity = if std::env::var("WE_PARTICLE_GRAVITY_SPEED").ok().as_deref() == Some("0") {
            self.gravity
        } else {
            [
                self.gravity[0] * speed,
                self.gravity[1] * speed,
                self.gravity[2] * speed,
            ]
        };
        // ★ **运动缩放**：局部速度 → 世界位移的倍率（见 `motion_scale` 字段）。
        //   默认 [1,1]（乘 1.0 在 IEEE 下精确）⇒ 与改动前逐字节相同。
        let motion = self.motion_scale;
        // 湍流噪声场：相位随**绝对时间**推进（早期实现 `position.x += phase + timescale * frame->time`）。
        // 湍流速度区间再乘它的音频响应（同为恒等，除非喂了 `WE_PARTICLE_AUDIO`）。
        let turb = self.turb.map(|(sc, ts, sp, ph, mask)| {
            (
                sc,
                sp * self.turb_audio.scale(&self.audio),
                ph + ts * self.time,
                mask,
            )
        });
        let angmov = self.angmov;
        // 本次：blend-in/out 权重所需的算子拷贝（见 [`Blend`]）。
        let blend_turb = self.blend_turb;
        let blend_vortex = self.blend_vortex;
        let blend_attract = self.blend_attract;
        // ── 本次新增算子（Copy 出来再进 `iter_mut`，避免借用冲突）──
        // `remapvalue` 的模拟期输出也要在 `iter_mut` 里执行 ⇒ 连同控制点/原点/时钟一起复制。
        let (remap_ops, remap_cp) = if self.remap_ops.is_empty() {
            (Vec::new(), Vec::new())
        } else {
            (self.remap_ops.clone(), self.cp.clone())
        };
        let (remap_origin, remap_time, remap_alpha) = (self.origin, self.time, self.alpha);
        let (inherit_ops, inherit_snaps) = if self.inherit_ops.is_empty() {
            (Vec::new(), Vec::new())
        } else {
            (self.inherit_ops.clone(), self.event_snaps.clone())
        };
        // `vortex` 的音频模式 >0 且**没有音频** ⇒ 整条算子跳过（linux-WE `CParticle.cpp:1324-1327`）。
        let vortex = self
            .vortex
            .filter(|v| v.audio_mode == 0 || self.audio.any());
        let attract = self.attract;
        let boids = self.boids;
        let collide = self.collide;
        let collide_sphere = self.collide_sphere;
        let collide_plane = self.collide_plane;
        let collide_box = self.collide_box.clone();
        let cap_velocity = self.cap_velocity;
        let reduce_movement = self.reduce_movement.clone();
        let maintain_cp = self.maintain_cp.clone();
        let maintain_between = self.maintain_between;
        // boids 需要邻居的**上一帧**位置/速度（不能边算边改）；上限保护见 BoidsCfg 注释。
        let snap: Vec<([f32; 3], [f32; 3])> = if boids.is_some() && self.particles.len() <= 512 {
            self.particles.iter().map(|p| (p.pos, p.vel)).collect()
        } else {
            Vec::new()
        };
        let collide_center = collide.map(|c| {
            [
                self.origin[0] + c.center[0] * self.scale[0],
                self.origin[1] + c.center[1] * self.scale[1],
                self.origin[2] + c.center[2],
            ]
        });
        for (pi, p) in self.particles.iter_mut().enumerate() {
            p.age += dt;
            // movement：重力 + 阻力（简化：vel *= 1 - drag*dt）
            p.vel[0] += gravity[0] * dt;
            p.vel[1] += gravity[1] * dt;
            p.vel[2] += gravity[2] * dt;
            let damp = (1.0 - self.drag * dt).clamp(0.0, 1.0);
            p.vel[0] *= damp;
            p.vel[1] *= damp;
            p.vel[2] *= damp;
            // turbulence：Perlin curl noise 推速度（在 movement 之后、位置积分之前 —— 与预设里
            // operator 的排列顺序一致：movement → alphafade/sizechange → oscillate* → turbulence → angularmovement）
            if let Some((scale, amp, phase_t, mask)) = turb {
                // blend-in/out：湍流的强度按权重从 0 插进来（见 [`Blend`]）。
                let amp = match blend_turb {
                    Some(b) => blend_add(b.weight(p.age / p.life), amp),
                    None => amp,
                };
                let k = scale * 2.0;
                let np = [
                    (p.pos[0] + phase_t) * k,
                    p.pos[1] * k,
                    p.pos[2] * k,
                ];
                let mut c = curl_noise(np);
                let l = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
                if l > 1e-4 {
                    for i in 0..3 {
                        c[i] = c[i] / l * amp * speed;
                    }
                }
                p.vel[0] += c[0] * mask[0] * dt;
                p.vel[1] += c[1] * mask[1] * dt;
                p.vel[2] += c[2] * mask[2] * dt;
            }
            // `vortex`：绕控制点的涡旋力。公式/默认值/分歧见 `VortexCfg`。
            if let Some(v) = vortex {
                let center = [
                    self.cp[v.cp][0] + v.offset[0],
                    self.cp[v.cp][1] + v.offset[1],
                    self.cp[v.cp][2] + v.offset[2],
                ];
                let mut axis = v.axis;
                let al = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
                axis = if al > 1e-6 {
                    [axis[0] / al, axis[1] / al, axis[2] / al]
                } else {
                    [0.0, 0.0, 1.0]
                };
                let to_p = [p.pos[0] - center[0], p.pos[1] - center[1], p.pos[2] - center[2]];
                // flags 位 1 = infinite axis（把轴向分量投影掉 ⇒ 柱面而不是球面）
                let (radial, distance) = if v.flags & 1 != 0 {
                    let ax = dot3(to_p, axis);
                    let r = [to_p[0] - axis[0] * ax, to_p[1] - axis[1] * ax, to_p[2] - axis[2] * ax];
                    (r, len3(r))
                } else {
                    (to_p, len3(to_p))
                };
                let mut tangent = cross3(axis, radial);
                let tl = len3(tangent);
                if tl > 1e-3 {
                    tangent = [tangent[0] / tl, tangent[1] / tl, tangent[2] / tl];
                } else {
                    // 粒子正好在轴上 ⇒ 没有切向可言（linux-WE 也是 `continue`）
                    tangent = [0.0, 0.0, 0.0];
                }
                let sp = vortex_speed_cfg(&v, distance);
                // blend-in/out：整条 vortex 的作用按权重 `vt` 缩放（`dtv = dt × vt`）。
                let dtv = dt
                    * match blend_vortex {
                        Some(b) => b.weight(p.age / p.life),
                        None => 1.0,
                    };
                let ring = v.flags & 4 != 0 && v.ring_radius > 0.0 && v.ring_width > 0.0 && v.ring_pull_distance > 0.0;
                if len3(tangent) > 0.0 && ring {
                    // 环带模式（linux-WE `CParticle.cpp:1395-1419`）：空心环 + 环外回拉
                    let ring_inner = v.ring_radius - v.ring_width * 0.5;
                    let ring_outer = v.ring_radius + v.ring_width * 0.5;
                    let mut ring_speed = 0.0;
                    let mut radial_force = [0.0, 0.0, 0.0];
                    if distance < ring_inner {
                        ring_speed = 0.0;
                    } else if distance <= ring_outer {
                        let t = (distance - ring_inner) / v.ring_width;
                        ring_speed = lerpf(t, v.speed_inner, v.speed_outer);
                    } else if distance <= ring_outer + v.ring_pull_distance {
                        let pull_t = (distance - ring_outer) / v.ring_pull_distance;
                        ring_speed = v.speed_outer * (1.0 - pull_t);
                        if distance > 0.001 {
                            let inv = 1.0 / distance;
                            radial_force = [
                                -radial[0] * inv * v.ring_pull_force * pull_t,
                                -radial[1] * inv * v.ring_pull_force * pull_t,
                                -radial[2] * inv * v.ring_pull_force * pull_t,
                            ];
                        }
                    }
                    p.vel[0] += tangent[0] * ring_speed * dtv * speed;
                    p.vel[1] += tangent[1] * ring_speed * dtv * speed;
                    p.vel[2] += tangent[2] * ring_speed * dtv * speed;
                    p.vel[0] += radial_force[0] * dtv * speed;
                    p.vel[1] += radial_force[1] * dtv * speed;
                    p.vel[2] += radial_force[2] * dtv * speed;
                } else if len3(tangent) > 0.0 {
                    if v.flags & 2 != 0 {
                        // maintain distance：只改切向分量，保持径/轴向速度（linux-WE:1441-1444）
                        let t_speed = dot3(p.vel, tangent) + sp * dtv * speed;
                        let ax_v = dot3(p.vel, axis);
                        p.vel = [
                            axis[0] * ax_v + tangent[0] * t_speed,
                            axis[1] * ax_v + tangent[1] * t_speed,
                            axis[2] * ax_v + tangent[2] * t_speed,
                        ];
                        if distance > 0.001 {
                            let inv = 1.0 / distance;
                            p.vel[0] += -radial[0] * inv * v.center_force * dtv * speed;
                            p.vel[1] += -radial[1] * inv * v.center_force * dtv * speed;
                            p.vel[2] += -radial[2] * inv * v.center_force * dtv * speed;
                        }
                    } else {
                        p.vel[0] += tangent[0] * sp * dtv * speed;
                        p.vel[1] += tangent[1] * sp * dtv * speed;
                        p.vel[2] += tangent[2] * sp * dtv * speed;
                    }
                }
            }
            // `controlpointattract`：控制点向心/离心冲量（取 早期实现的公式与默认值，见 `AttractCfg`）。
            if let Some(a) = attract {
                let center = [
                    self.cp[a.cp][0] + a.origin[0],
                    self.cp[a.cp][1] + a.origin[1],
                    self.cp[a.cp][2] + a.origin[2],
                ];
                let diff = [center[0] - p.pos[0], center[1] - p.pos[1], center[2] - p.pos[2]];
                let d = len3(diff);
                if d > 0.0 && d < a.threshold {
                    let mut impulse = a.scale * dt * (1.0 - d / a.threshold);
                    // blend-in/out：向心冲量按权重从 0 插进来（见 [`Blend`]）。
                    if let Some(b) = blend_attract {
                        impulse = blend_add(b.weight(p.age / p.life), impulse);
                    }
                    if a.flags & 2 != 0 {
                        impulse = impulse.min(d); // `min(distance, impulse)`（早期实现原文注释）
                    }
                    let k = impulse / d;
                    p.vel[0] += diff[0] * k;
                    p.vel[1] += diff[1] * k;
                    p.vel[2] += diff[2] * k;
                }
            }
            // `boids`：对齐 / 聚集 / 分离（依据强度**弱**，见 `BoidsCfg`；邻居用上一帧快照）
            if let Some(b) = boids {
                if b.neighbour_threshold > 0.0 && !snap.is_empty() && pi < snap.len() {
                    let (mut av, mut cv, mut sv) = ([0.0f32; 3], [0.0f32; 3], [0.0f32; 3]);
                    let (mut an, mut cn, mut sn) = (0.0f32, 0.0f32, 0.0f32);
                    for (j, (pj, vj)) in snap.iter().enumerate() {
                        if j == pi {
                            continue;
                        }
                        let dd = [pj[0] - p.pos[0], pj[1] - p.pos[1], pj[2] - p.pos[2]];
                        let dist = len3(dd);
                        if dist <= 1e-4 {
                            continue;
                        }
                        if dist < b.neighbour_threshold {
                            for k in 0..3 {
                                av[k] += vj[k];
                                cv[k] += pj[k];
                            }
                            an += 1.0;
                            cn += 1.0;
                        }
                        if b.separation_threshold > 0.0 && dist < b.separation_threshold {
                            let inv = -1.0 / dist;
                            for k in 0..3 {
                                sv[k] += dd[k] * inv;
                            }
                            sn += 1.0;
                        }
                    }
                    if an > 0.0 {
                        let inv = 1.0 / an;
                        for k in 0..3 {
                            p.vel[k] += (av[k] * inv - p.vel[k]) * b.alignment * dt;
                        }
                    }
                    if cn > 0.0 {
                        let inv = 1.0 / cn;
                        for k in 0..3 {
                            p.vel[k] += (cv[k] * inv - p.pos[k]) * b.cohesion * dt;
                        }
                    }
                    if sn > 0.0 {
                        let inv = b.separation * dt / sn;
                        for k in 0..3 {
                            p.vel[k] += sv[k] * inv;
                        }
                    }
                }
            }
            // angularmovement：rotation/角速度积分（linux-WE `createAngularMovementOperator`）
            if let Some((drag_a, force)) = angmov {
                let dfac = (1.0 - drag_a * dt).clamp(0.0, 1.0);
                for i in 0..3 {
                    p.rot[i] += p.ang_vel[i] * dt * speed;
                    p.ang_vel[i] = (p.ang_vel[i] + force[i] * dt * speed) * dfac;
                    // 绕到 [-π, π]，避免长时间累积把浮点精度烧掉（同一份参照实现也这么做）
                    let two_pi = std::f32::consts::TAU;
                    while p.rot[i] > std::f32::consts::PI {
                        p.rot[i] -= two_pi;
                    }
                    while p.rot[i] < -std::f32::consts::PI {
                        p.rot[i] += two_pi;
                    }
                }
            }
            // `maintaindistancetocontrolpoint`：硬约束（variablestrength=0）直接贴到
            // 球面；软约束给径向弹簧加速度（wallpaper-scene-renderer 同款）。
            for m in &maintain_cp {
                let cp = self.cp[m.cp];
                let d = [
                    p.pos[0] - cp[0],
                    p.pos[1] - cp[1],
                    p.pos[2] - cp[2],
                ];
                let dist = len3(d);
                if dist < 1e-6 {
                    continue;
                }
                let w = m
                    .blend
                    .map(|b| b.weight(p.age / p.life))
                    .unwrap_or(1.0);
                if w <= 0.0 {
                    continue;
                }
                if m.variablestrength <= 0.0 {
                    let k = m.distance / dist;
                    let target = [cp[0] + d[0] * k, cp[1] + d[1] * k, cp[2] + d[2] * k];
                    p.pos[0] += (target[0] - p.pos[0]) * w;
                    p.pos[1] += (target[1] - p.pos[1]) * w;
                    p.pos[2] += (target[2] - p.pos[2]) * w;
                } else {
                    let pull = (m.distance - dist) * m.variablestrength * w;
                    let inv = 1.0 / dist;
                    p.vel[0] += d[0] * inv * pull * dt;
                    p.vel[1] += d[1] * inv * pull * dt;
                    p.vel[2] += d[2] * inv * pull * dt;
                }
            }
            // `reducemovementnearcontrolpoint`：越靠近控制点速度衰减越强；每个子步
            // 乘 `1/(1 + reduction × dt)`（wallpaper-scene-renderer 同款）。
            for r in &reduce_movement {
                let cp = self.cp[r.cp];
                let d = [
                    p.pos[0] - cp[0],
                    p.pos[1] - cp[1],
                    p.pos[2] - cp[2],
                ];
                let dist = len3(d);
                if dist >= r.distance_outer && r.distance_outer > 0.0 {
                    continue;
                }
                let reduction = if dist <= r.distance_inner {
                    r.reduction_inner
                } else if r.distance_outer > r.distance_inner {
                    let t = (dist - r.distance_inner) / (r.distance_outer - r.distance_inner);
                    r.reduction_inner + (r.reduction_outer - r.reduction_inner) * t
                } else {
                    r.reduction_outer
                };
                let factor = 1.0 / (1.0 + reduction * dt);
                p.vel[0] *= factor;
                p.vel[1] *= factor;
                p.vel[2] *= factor;
            }
            // `capvelocity`：把速度模钳到 `maxspeed`（blend-in/out 时向恒等 1.0 插值）。
            // 放在所有力项之后、位置积分之前 —— 只约束本帧的位移，不改速度方向。
            if let Some(c) = cap_velocity {
                let sp = len3(p.vel);
                if sp > c.maxspeed && sp > 1e-9 {
                    let mut factor = c.maxspeed / sp;
                    if let Some(b) = c.blend {
                        let w = b.weight(p.age / p.life);
                        factor = 1.0 + (factor - 1.0) * w;
                    }
                    p.vel[0] *= factor;
                    p.vel[1] *= factor;
                    p.vel[2] *= factor;
                }
            }
            let y_before = p.pos[1];
            // ★ 位置积分：**世界位移 = 局部速度 × |对象 scale|**（WE 的模型矩阵在渲染时乘 S，
            //   见 `motion_scale` 字段）。放在这一步而不是在 `spawn` 里乘 `vel`：
            //   ① 重力/阻力/湍流/涡旋/向心/boids 只通过 `vel` 影响位移 ⇒ 一次覆盖全部力项，
            //      不会留下"半套语义"；② `p.vel` 保持局部空间 ⇒ `spritetrail` 的
            //      `|v|×length`（WE shader 也在局部空间算）不会被对象缩放二次放大。
            p.pos[0] += p.vel[0] * dt * motion[0];
            p.pos[1] += p.vel[1] * dt * motion[1];
            p.pos[2] += p.vel[2] * dt;
            // ★ **重力**：默认（`WE_PARTICLE_GRAVITY_LOCAL=1`）与其它力一样在局部空间
            //   积分 —— 上面那三行已经把它乘进 `motion = |scale|`，这里**不再**做任何
            //   差补。WE 的模拟确实跑在局部空间（`genericparticle.vert` 的 MVP 才乘 S），
            //   所以 per-axis 缩放是语义的一部分：Doge 的 `gravity x=40` 在 scale.x=3.585
            //   下就是 143 单位/s²，叶子因此在寿命中段转成右下（−40°~−55°）。
            //   `=0` = 上一轮的"重力是场景空间加速度"差补档：把 `g·age·dt·(1−motion)`
            //   加回去，让重力方向不被缩放（A/B 用；实测会把叶子按在左下）。
            if self.dir_space != DirSpace::Legacy && !self.gravity_local {
                let age = p.age;
                for i in 0..3 {
                    let m = if i < 2 { motion[i] } else { 1.0 };
                    p.pos[i] += gravity[i] * age * dt * (1.0 - m);
                }
            }
            // `collisionbox` / `collisionbounds`：逐轴压回盒体表面并反射该轴速度。
            for c in &collide_box {
                let cp = self.cp[c.cp];
                for a in 0..3 {
                    let local = p.pos[a] - cp[a];
                    let h = c.half[a];
                    if local > h {
                        p.pos[a] = cp[a] + h;
                        if p.vel[a] > 0.0 {
                            p.vel[a] = -p.vel[a] * c.restitution;
                        }
                    } else if local < -h {
                        p.pos[a] = cp[a] - h;
                        if p.vel[a] < 0.0 {
                            p.vel[a] = -p.vel[a] * c.restitution;
                        }
                    }
                }
            }
            // `maintaindistancebetweencontrolpoints`：把沿 CP0→CP1 的投影夹在
            // [0,1]，垂直分量保留（wallpaper-scene-renderer 同款）。
            if maintain_between && self.cp.len() >= 2 {
                let cp0 = self.cp[0];
                let cp1 = self.cp[1];
                let line = [cp1[0] - cp0[0], cp1[1] - cp0[1], cp1[2] - cp0[2]];
                let len2 = dot3(line, line);
                if len2 > 1e-10 {
                    let rel = [p.pos[0] - cp0[0], p.pos[1] - cp0[1], p.pos[2] - cp0[2]];
                    let proj = dot3(rel, line) / len2;
                    if proj < 0.0 || proj > 1.0 {
                        let t = proj.clamp(0.0, 1.0);
                        p.pos[0] += (t - proj) * line[0];
                        p.pos[1] += (t - proj) * line[1];
                        p.pos[2] += (t - proj) * line[2];
                    }
                }
            }
            // `collisionsphere`：球面碰撞（从外侧）。推出到表面后按行为处理速度。
            if let Some(c) = collide_sphere {
                let cp = self.cp[c.cp];
                let center = [
                    cp[0] + c.center[0],
                    cp[1] + c.center[1],
                    cp[2] + c.center[2],
                ];
                let d = [p.pos[0] - center[0], p.pos[1] - center[1], p.pos[2] - center[2]];
                let dist = len3(d);
                if dist < c.radius && dist > 1e-9 {
                    let n = [d[0] / dist, d[1] / dist, d[2] / dist];
                    p.pos = [
                        center[0] + n[0] * c.radius,
                        center[1] + n[1] * c.radius,
                        center[2] + n[2] * c.radius,
                    ];
                    let vn = dot3(p.vel, n);
                    match c.behavior {
                        1 => {
                            let k = (1.0 + c.bounce) * vn;
                            p.vel[0] -= n[0] * k;
                            p.vel[1] -= n[1] * k;
                            p.vel[2] -= n[2] * k;
                        }
                        2 => p.vel = [0.0, 0.0, 0.0],
                        3 => p.age = p.life + 1.0,
                        _ => {
                            if vn < 0.0 {
                                p.vel[0] -= n[0] * vn;
                                p.vel[1] -= n[1] * vn;
                                p.vel[2] -= n[2] * vn;
                            }
                        }
                    }
                }
            }
            // `collisionplane`：无限平面（方程 a·x + d = 0，按控制点平移，`distance` 再偏移）。
            if let Some(c) = collide_plane {
                let cp = self.cp[c.cp];
                let plane_d = c.plane_d - dot3(c.normal, cp) - c.distance;
                let sd = dot3(c.normal, p.pos) + plane_d;
                if sd < 0.0 {
                    for i in 0..3 {
                        p.pos[i] -= c.normal[i] * sd;
                    }
                    let vn = dot3(p.vel, c.normal);
                    if vn < 0.0 {
                        match c.behavior {
                            0 => {
                                for i in 0..3 {
                                    p.vel[i] -= c.normal[i] * vn;
                                }
                            }
                            1 => {
                                let k = (1.0 + c.bounce) * vn;
                                for i in 0..3 {
                                    p.vel[i] -= c.normal[i] * k;
                                }
                            }
                            2 => p.vel = [0.0, 0.0, 0.0],
                            3 => p.age = p.life + 1.0,
                            _ => {}
                        }
                    }
                }
            }
            // `collisionquad`：有限矩形、**只从 +y 一面**碰（见 `CollideCfg` 的依据说明与
            // 坐标读法）。放在位置积分之后 —— 它是位置约束，不是力。
            // 判据用"**积分前**在前脸侧（`dy_before >= 0`）且本帧跨进了矩形"，
            // 这样贴面停住的粒子每帧会被重新接住（重力每帧都会重新给一点法向速度），
            // 而从背面来的粒子（`dy_before < 0`）永远碰不上 ⇒ 就是"只从一面"。
            if let (Some(c), Some(cc)) = (collide, collide_center) {
                if c.half[0] > 0.0 && c.half[1] > 0.0 {
                    let dy_before = y_before - cc[1];
                    let dy_after = p.pos[1] - cc[1];
                    if (p.pos[0] - cc[0]).abs() <= c.half[0] && dy_before >= 0.0 && dy_after <= c.half[1] {
                        p.pos[1] = cc[1];
                        match c.behavior {
                            1 => p.vel[1] = -p.vel[1],      // bounce：法向反号
                            2 => p.vel = [0.0, 0.0, 0.0],   // stop：全停
                            3 => p.age = p.life + 1.0,      // kill：交给下面的 retain 收走
                            _ => p.vel[1] = 0.0,            // slide：只去法向，切向保留
                        }
                        if c.stop_rot {
                            p.ang_vel = [0.0, 0.0, 0.0];
                        }
                    }
                }
            }
            // `remapvalue` 的模拟期输出（velocity/speed/rotation/angularspeed/position）。
            Self::apply_remap_sim(
                &remap_ops,
                &remap_cp,
                remap_origin,
                remap_time,
                remap_alpha,
                p,
            );
            // `inheritvaluefromevent`：按父粒子当前快照写入（父已死 ⇒ 保持不变）。
            Self::inherit_from_events(
                &inherit_ops,
                &inherit_snaps,
                p,
                p.age / p.life.max(1e-6),
            );
            let _ = life_mul;
        }
        self.particles.retain(|p| p.age < p.life);
        // `ropetrail` 的位置历史采样（早期实现 `TrailUpdateProgram`，）。
        // 每步把 `dt` 累加进采样累加器，跨过整间隔就 push；`g_RenderVar0.z` =
        // 余量 / 间隔（0..1），给 shader 的 "first element is shorter" 分支用。
        if let Some(cfg) = self.rope.filter(|c| c.kind == RopeKind::RopeTrail) {
            let interval = cfg.interval.max(1e-6);
            self.trail_acc += dt;
            let total = (self.trail_acc / interval).floor();
            // 早期实现把一次更新里的采样步数夹到历史容量。
            let steps = (total as usize).min(cfg.segments as usize);
            if steps > 0 {
                self.trail_acc -= total * interval;
            }
            self.trail_time_offset = (self.trail_acc / interval).clamp(0.0, 1.0);
            let cap = cfg.segments as usize;
            for p in &mut self.particles {
                use std::collections::hash_map::Entry;
                match self.trail_hist.entry(p.id) {
                    // 早期实现：第一帧只做 Initialize（全部采样点 = 当前位置、sample_count = 1），
                    // 不 push。
                    Entry::Vacant(e) => {
                        e.insert(TrailHist::new(cap, p.pos));
                    }
                    Entry::Occupied(mut e) => {
                        for _ in 0..steps {
                            e.get_mut().push(p.pos);
                        }
                    }
                }
            }
            // 已死粒子的历史没有读者；历史表超过存活数两倍时清一次（常规时一帧 0 次分配）。
            if self.trail_hist.len() > self.particles.len() * 2 + 32 {
                let alive: std::collections::HashSet<u64> =
                    self.particles.iter().map(|p| p.id).collect();
                self.trail_hist.retain(|id, _| alive.contains(id));
            }
        }
    }

    fn spawn(&mut self, em: &Emitter) -> Particle {
        // 方向锥：directions 是各轴的**范围/掩膜**（`"1 0.1 0"` ⇒ y 轴只有 1/10 幅度）
        let dir = v3(&em.directions, [1.0, 1.0, 0.0]);
        let sign = v3(&em.sign, [0.0, 0.0, 0.0]);
        // `boxrandom` 的盒子是**逐轴**的；`sphererandom` 走"单位方向 × 半径"。
        // `WE_PARTICLE_BOX=legacy` 回旧行为（见 `offset` 的说明）。
        let box_mode = em.name == "boxrandom"
            && std::env::var("WE_PARTICLE_BOX").ok().as_deref() != Some("legacy");
        // `sphererandom` 的**分布口径**（`WE_SPHERERANDOM_2D`）：
        // * 默认 2D = `disk`：linux-WE `CParticle.cpp:578-594` 的均匀圆盘
        //   （angle 均匀、半径 sqrt 均匀）再逐轴乘 `directions`；
        // * `=gauss`：球面解析采样（活跃轴 Gaussian 方向 + 体积均匀半径 + 逐轴
        //   `|directions|`），作为 3D/圆盘的 A/B 档；
        // * `=legacy` / 默认 3D：旧实现（在 `[-dir,dir]` 盒里采样再归一化 × 标量半径）。
        // 为什么 2D 默认圆盘：旧口径把 `directions` 归一化**抹平**了（方向在正方形上
        // 采样），`"1 0.1 0"` 这类扁方向完全失效（torchembers 的火星本应只在水平
        // 窄带里出生）。圆盘 × `directions` 才是 linux-WE 里"椭球 → 2D 投影"的写法。
        let is_2d = (self.preset.flags as i32) & 4 == 0;
        let sphere_legacy =
            std::env::var("WE_SPHERERANDOM_2D").ok().as_deref() == Some("legacy");
        let sphere_gauss =
            em.name == "sphererandom"
                && std::env::var("WE_SPHERERANDOM_2D").ok().as_deref() == Some("gauss");
        let disk_mode =
            em.name == "sphererandom" && is_2d && !sphere_legacy && !sphere_gauss;
        let (dmin, dmax) = (
            vec3_of(&em.distancemin, [0.0, 0.0, 0.0]),
            emitter_distancemax(em),
        );
        // 每轴一个随机量（含 sign 处理）——`turbulentvelocityrandom` 的初始方向也用它
        let mut d = [0.0f32; 3];
        if disk_mode {
            // 2D 圆盘：面积均匀（r = sqrt(U)），再逐轴乘 `directions`（见 offset）。
            // z 也抽一个随机偏移（linux-WE 2D 分支同款；2D 渲染用不到，但保持
            // 随机数消耗数与旧路径一致，后面的初始化器相位不会整体漂移）。
            let ang = self.rng.range(0.0, std::f32::consts::TAU);
            let rmin = dmin[0].max(0.0);
            let rmax = dmax[0].max(rmin);
            let r = self.rng.range(rmin * rmin, rmax * rmax).max(0.0).sqrt();
            let rz = self.rng.range(-rmax, rmax);
            d = [r * ang.cos(), r * ang.sin(), rz];
        } else if box_mode {
            // `boxrandom`（逐轴盒）：`d[c] = lerp(u∈[-1,1], min[c], max[c])`
            // 照 早期实现逐行；linux-WE
            // `CParticle.cpp:470-484` 的"逐轴 random(min,max) + 随机翻符号"同型。
            // ⚠ 旧实现是「随机向量**归一化** × 一个标量距离」⇒ 某一轴幅度小时（Ember 的
            // `directions "1 0.1 0"`）归一化会把**小轴放大到 ~1** ⇒ 盒子形状/半宽全错
            // （实测 `2961776805` 的 Ember y 展开 ±489，而配置推出只有 ±24）。
            for i in 0..3 {
                let t = self.rng.range(-1.0, 1.0);
                d[i] = dmin[i] + t * (dmax[i] - dmin[i]);
            }
        } else if sphere_gauss {
            // 球面解析采样（`=gauss` A/B 档）：活跃轴 Gaussian(0,1) → 归一化；半径按
            // 活跃轴数做**体积均匀**（D 维 `lerp(u, min^D, max^D)^(1/D)`）；再逐轴乘
            // `|directions|`。默认不使用（3D 仍走 legacy，等有 Windows 证据再定）。
            let mut u = [0.0f32; 3];
            let mut dims = 0u32;
            for i in 0..3 {
                if dir[i].abs() > 1e-6 {
                    u[i] = self.rng.normal();
                    dims += 1;
                }
            }
            let mut n = (u[0] * u[0] + u[1] * u[1] + u[2] * u[2]).sqrt();
            if n <= 1e-6 {
                u = [1.0, 0.0, 0.0];
                n = 1.0;
            }
            let rmin = dmin[0].max(0.0);
            let rmax = dmax[0].max(rmin);
            let dim = dims.max(1) as f32;
            let r = if dims <= 1 {
                self.rng.range(rmin, rmax)
            } else {
                let lo = rmin.powf(dim);
                let hi = rmax.powf(dim);
                self.rng.range(lo, hi).max(0.0).powf(1.0 / dim)
            };
            d = [
                u[0] / n * r * dir[0].abs(),
                u[1] / n * r * dir[1].abs(),
                u[2] / n * r * dir[2].abs(),
            ];
        } else {
            d = [
                self.rng.range(-dir[0], dir[0]),
                self.rng.range(-dir[1], dir[1]),
                self.rng.range(-dir[2], dir[2]),
            ];
        }
        for i in 0..3 {
            if sign[i] != 0.0 {
                d[i] = d[i].abs() * sign[i].signum();
            }
        }
        // ⚠ 这次"距离"随机数**两条路都抽**（盒模式下不用它）：保持与旧路径**同样的随机数
        // 消耗序列**，否则后面所有初始化器的随机相位都会漂移，A/B 就分不清究竟是
        // "几何改了" 还是 "随机相位换了"。
        let dist = self.rng.range(num_of(&em.distancemin, 0.0), emitter_distancemax(em)[0]);
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(0.0001);
        // 局部偏移（相对 `emitter.origin`）：`sphererandom` = 单位方向 × 半径
        // （`distancemin/distancemax` 的第 0 个分量，与旧行为逐位相同）；`boxrandom` = 逐轴。
        let offset = if box_mode {
            [d[0] * dir[0], d[1] * dir[1], d[2] * dir[2]]
        } else if disk_mode {
            // 圆盘点已在 `distancemin..distancemax` 半径内；`directions` 做逐轴掩膜
            // （linux-WE 的 `randomPos *= emitter.directions`）。
            [d[0] * dir[0], d[1] * dir[1], d[2] * dir[2]]
        } else if sphere_gauss {
            // `d` 已含半径和 `|directions|`（解析球面采样）。
            d
        } else {
            [d[0] / len * dist, d[1] / len * dist, d[2] / len * dist]
        };
        let base_origin = v3(&em.origin, [0.0, 0.0, 0.0]);
        // 发射器初速：`normalize(局部偏移) × random(speedmin, speedmax)`（两份参照一致）。
        // `WE_PARTICLE_EMITTER_SPEED=0` 回旧行为（= 发射器不给初速）。
        // ⚠ 只在**声明了**初速时才抽随机数：绝大多数预设没有这两个字段，
        // 不抽 ⇒ 随机数序列与旧路径完全一致（改动面只剩"有初速的那几条"）。
        let mut vel = [0.0f32, 0.0, 0.0];
        if (em.speedmin != 0.0 || em.speedmax != 0.0)
            && std::env::var("WE_PARTICLE_EMITTER_SPEED").ok().as_deref() != Some("0")
        {
            let sp = self.rng.range(em.speedmin, em.speedmax);
            let n = len3(offset);
            if sp != 0.0 && n > 1e-6 {
                vel = [offset[0] / n * sp, offset[1] / n * sp, offset[2] / n * sp];
            }
        }

        // initializer
        let mut life = 1.0;
        let mut size = 20.0;
        let mut color = [1.0, 1.0, 1.0];
        let mut alpha0 = 1.0;
        // `vel` 已由发射器初速初始化（见上）；带速度的初始化器**叠加**在它上面
        // 早期实现的 spawn pipeline 就是 `columns.velocities[slot] += value`
        // （ 的 `Target::Velocity` 分支）。
        let mut rot = [0.0, 0.0, 0.0];
        let mut ang_vel = [0.0, 0.0, 0.0];
        let mut position_offset = 0.0;
        let mut remap_init: Option<RemapInitCfg> = None;
        for ini in &self.preset.initializer {
            match ini.name.as_str() {
                // 以前漏了这个 ⇒ alpha 落到默认 1.0。`Fog 1` 声明 0.15~0.2，
                // 12 片全不透明的大白雾就是这么糊满屏的（用户报的第 4 条）。
                "alpharandom" => {
                    // Gaze `emberglow_small`：0.1~0.2 exponent 2 ⇒ 偏向 0.1 端。
                    // 缺省区间按 WE 2.8.42：min 0.05、
                    // max 1.0、exponent 1.0（旧实现缺省 1.0~1.0 ⇒ 漏写 min/max 时恒为 1）。
                    alpha0 = rand_exp(
                        &mut self.rng,
                        v2f(&ini.min, [0.05, 0.05])[0],
                        v2f(&ini.max, [1.0, 1.0])[0],
                        ini.exponent,
                    )
                }
                "lifetimerandom" => {
                    // WE 缺省：min 0.0、max 1.0、exponent 1.0。
                    life = rand_exp(
                        &mut self.rng,
                        v2f(&ini.min, [0.0, 0.0])[0],
                        v2f(&ini.max, [1.0, 1.0])[0],
                        ini.exponent,
                    )
                }
                // 量纲（见 `half_size` 字段说明）：参照实现把 sizerandom 的取值 **÷2** 再喂 shader。
                // 两份独立实现（linux-wallpaperengine / 早期实现）+ WE 官方顶点 shader
                // 三方一致 ⇒ 屏幕全宽 = `sizerandom × sizeOverride ÷ 2`。
                "sizerandom" => {
                    // 缺省区间按 WE 2.8.42：2D 场景
                    // min 0.001 / max 1.0，3D 场景 5.0 / 50.0（exponent 1.0）。
                    // 本渲染器目前只走 2D 场景 ⇒ 用 0.001..1.0（旧实现是 10..50）。
                    let s = rand_exp(
                        &mut self.rng,
                        v2f(&ini.min, [0.001, 0.001])[0],
                        v2f(&ini.max, [1.0, 1.0])[0],
                        ini.exponent,
                    );
                    size = if self.half_size { s / 2.0 } else { s };
                }
                "colorrandom" => {
                    // WE 的 colorrandom 是 0..255，得归一化。缺省区间按 WE
                    // 2.8.42：min "0 0 0"、max "255 255 255"
                    // （旧实现 min 也用白 ⇒ 漏写 min 时粒子恒为白色）。
                    let a = v3j(&ini.min, [0.0, 0.0, 0.0]);
                    let b = v3j(&ini.max, [255.0, 255.0, 255.0]);
                    color = [
                        self.rng.range(a[0], b[0]) / 255.0,
                        self.rng.range(a[1], b[1]) / 255.0,
                        self.rng.range(a[2], b[2]) / 255.0,
                    ];
                }
                // `colorlist`：从作者给的调色板里随机取一个颜色（官方 magic 预设用）。
                "colorlist" => {
                    let mut palette: Vec<[f32; 3]> = Vec::new();
                    if let Some(arr) = ini.colors.as_array() {
                        for c in arr {
                            let mut rgb = if let Some(s) = c.as_str() {
                                v3(s, [1.0, 1.0, 1.0])
                            } else if let Some(a) = c.as_array() {
                                let f = |i: usize| a.get(i).and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
                                [f(0), f(1), f(2)]
                            } else {
                                [1.0, 1.0, 1.0]
                            };
                            // 作者可能写 0..255；任一通道 > 1.5 就按 255 归一化。
                            if rgb.iter().any(|v| *v > 1.5) {
                                for v in &mut rgb {
                                    *v /= 255.0;
                                }
                            }
                            palette.push(rgb);
                        }
                    }
                    if palette.is_empty() {
                        palette.push([1.0, 1.0, 1.0]);
                    }
                    let idx = ((self.rng.f() * palette.len() as f32).floor() as usize)
                        .min(palette.len() - 1);
                    color = palette[idx];
                }
                // `hsvcolorrandom`：HSV 随机色（色相归一化 0..1；huesteps 把色相分成
                // 有限几档）。缺省值见 WE 的对应配置。
                "hsvcolorrandom" => {
                    let huemin = ini.huemin.unwrap_or(0.0);
                    let huemax = ini.huemax.unwrap_or(1.0);
                    let mut range = huemax - huemin;
                    if range < 0.0 {
                        range += 1.0; // 跨 0/1 边界
                    }
                    let steps = ini.huesteps.unwrap_or(6.0);
                    let h = if steps >= 1.0 {
                        let bucket = (self.rng.f() * steps).floor().min(steps - 1.0);
                        huemin + bucket * (range / steps)
                    } else {
                        huemin + self.rng.f() * range
                    };
                    let s = self.rng.range(
                        ini.saturationmin.unwrap_or(0.5),
                        ini.saturationmax.unwrap_or(1.0),
                    );
                    let v = self.rng.range(
                        ini.valuemin.unwrap_or(0.5),
                        ini.valuemax.unwrap_or(1.0),
                    );
                    color = hsv_to_rgb(h, s, v);
                }
                "velocityrandom" => {
                    // 缺省 min/max 是标量 0.1 / 0.2；JSON 里给了值才覆盖。
                    // `v3j` 把标量按三轴铺开。
                    let a = v3j(&ini.min, [0.1, 0.1, 0.1]);
                    let b = v3j(&ini.max, [0.2, 0.2, 0.2]);
                    vel = [
                        vel[0] + self.rng.range(a[0], b[0]),
                        vel[1] + self.rng.range(a[1], b[1]),
                        vel[2] + self.rng.range(a[2], b[2]),
                    ];
                }
                "turbulentvelocityrandom" => {
                    // ⚠ `speedmin`/`speedmax` 现在是 `Value`（`mapsequencearoundcontrolpoint` 用的是
                    // vec3 同名字段）⇒ 取标量走 `num_of`（数字 / 数字串 / 向量串取首项），
                    // 与旧的 `de_f32_lenient` **同值**。
                    // 音频响应：本机 `2481886649` 的 ember/torch 在这个初始化器上挂了
                    // `audioprocessingmode 3` / `bounds "0.8 1"` / `exponent 5`；没有频谱时
                    // `scale` 恒为 1.0（见 `AudioCfg`）。
                    // ══ 本次真根因 ：初速的**速度区间缺省** + `scale` 的语义 ══
                    // 旧实现取 `random(声明的 speedmin, 声明的 speedmax) × scale`，
                    // **键缺失 ⇒ 0** ⇒ `ember.json` / `ember_small.json` / `Stars_copy1.json`
                    // 这些只写 `offset`+`scale`、不写速度区间的预设拿到 `random(0,0)=0`
                    // ⇒ **初速恒 0**。后果（实测 `2961776805`）：粒子永远停在发射盒里
                    // （场景 y∈[-148.6,-99.7]，画布 y∈[0,1620]）⇒ 整层在画布外、0 像素。
                    // 两份参照**逐值一致**：缺省 `speedmin=100 / speedmax=250`；`scale`
                    // **不是速度倍率**，而是"方向偏离 `forward` 的锥角系数"
                    // （最终角 = `angle*scale*0.5 + offset`，见 [`rot_about`]）：
                    // linux-WE `ObjectParser.cpp:660-667` + `CParticle.cpp:817-915`
                    // 早期实现  + `:320-348`
                    // 第三方旁证：`linux-wallpaperengine` 渲同一条壁纸时粒子铺满整帧。
                    // `WE_PARTICLE_TVR=legacy` 回旧行为做 A/B。
                    if std::env::var("WE_PARTICLE_TVR").ok().as_deref() == Some("legacy") {
                        let sp = self.rng.range(num_of(&ini.speedmin, 0.0), num_of(&ini.speedmax, 0.0))
                            * ini.scale.max(0.01)
                            * self.init_audio.scale(&self.audio);
                        vel = [
                            vel[0] + d[0] / len * sp,
                            vel[1] + d[1] / len * sp,
                            vel[2] + d[2] / len * sp,
                        ];
                    } else {
                        // 速度区间：**只有键缺失/null** 才用缺省 —— 显式 `0` 仍是 0
                        // （`torch.json` / `emberglow_small.json` 就是这么写的）。
                        let smin = opt_number(&ini.speedmin).unwrap_or(TVR_SPEEDMIN_DEFAULT);
                        let smax = opt_number(&ini.speedmax).unwrap_or(TVR_SPEEDMAX_DEFAULT);
                        let speed =
                            self.rng.range(smin, smax.max(smin)) * self.init_audio.scale(&self.audio);
                        // 方向基：`forward`（缺省"向上"）与旋转轴 `normal`（`right` 优先；早期实现两个键名都认）。
                        let f = unit3(v3(&ini.forward, [0.0, 1.0, 0.0]), [0.0, 1.0, 0.0]);
                        let n_raw = if !ini.right.trim().is_empty() {
                            v3(&ini.right, [0.0, 0.0, 1.0])
                        } else {
                            v3(&ini.normal, [0.0, 0.0, 1.0])
                        };
                        let n = unit3(n_raw, [0.0, 0.0, 1.0]);
                        let ts = ini.timescale.unwrap_or(1.0);
                        let phase = self.rng.range(
                            ini.phasemin.unwrap_or(0.0),
                            ini.phasemax.unwrap_or(0.1),
                        );
                        // 采样点 = 累积场位置 + normal×phase（早期实现）。
                        let sp3 = [
                            self.tvr_pos[0] + n[0] * phase,
                            self.tvr_pos[1] + n[1] * phase,
                            self.tvr_pos[2] + n[2] * phase,
                        ];
                        // 去掉法向分量再归一化（早期实现 `:337-341`）。
                        let mut c = curl_noise(sp3);
                        let dn = dot3(c, n);
                        for i in 0..3 {
                            c[i] -= n[i] * dn;
                        }
                        let c = if dot3(c, c) <= 1e-8 { f } else { unit3(c, f) };
                        // 从 `forward` 到噪声方向的**带符号**夹角 → 压成作者写的 `scale` 锥角 → 再加 `offset`。
                        let cosine = dot3(c, f).clamp(-1.0, 1.0);
                        let angle = dot3(n, cross3(f, c)).atan2(cosine);
                        let s = (ini.scale * 0.5).max(0.0);
                        // 锥角口径（`WE_PARTICLE_TVR_CONE`）：
                        // * `pi`（默认）：linux-WE 口径 —— 偏差超过 `(scale/2)·π` 才钳回，
                        //   即 scale 0.2 ⇒ ±18°；官方引擎参考渲染的横向展布与此相符。
                        // * `linear`（A/B）：线性压到 ±scale/2 rad（⇒ ±5.7°）。
                        let dir = if tvr_cone_pi() {
                            let max_ang = s * std::f32::consts::PI;
                            let clamped = angle.clamp(-max_ang, max_ang);
                            rot_about(f, n, clamped + ini.offset)
                        } else {
                            rot_about(f, n, angle * s + ini.offset)
                        };
                        let mut dir = dir;
                        // 2D 粒子（`flags & 4 == 0`）把方向投到 XY 平面（linux-WE `CParticle.cpp:903-910`）。
                        if ((self.preset.flags as i32) & 4) == 0 {
                            dir[2] = 0.0;
                        }
                        let dir = unit3(dir, f);
                        vel = [
                            vel[0] + dir[0] * speed,
                            vel[1] + dir[1] * speed,
                            vel[2] + dir[2] * speed,
                        ];
                        // 噪声场自身推进（早期实现 `position += result * 0.005 * timescale`）。
                        for i in 0..3 {
                            self.tvr_pos[i] += c[i] * 0.005 * ts;
                        }
                    }
                }
                // `rotationrandom`：每颗粒子一个随机朝向。WE 的默认是 min (0,0,0)、
                // **max (0,0,2π)**（早期实现）⇒ 不写字段时只有绕 z 的随机。
                // 这就是"树叶/雾片/火星为什么在 WE 里是乱七八糟的角度、在我们这儿全正着"的原因。
                "rotationrandom" if !legacy() => {
                    let a = v3j(&ini.min, [0.0, 0.0, 0.0]);
                    let b = v3j(&ini.max, [0.0, 0.0, std::f32::consts::TAU]);
                    rot = [
                        self.rng.range(a[0], b[0]),
                        self.rng.range(a[1], b[1]),
                        self.rng.range(a[2], b[2]),
                    ];
                }
                // `angularvelocityrandom`：默认 min (0,0,-5) / max (0,0,5)（早期实现）。
                "angularvelocityrandom" if !legacy() => {
                    let a = v3j(&ini.min, [0.0, 0.0, -5.0]);
                    let b = v3j(&ini.max, [0.0, 0.0, 5.0]);
                    ang_vel = [
                        self.rng.range(a[0], b[0]),
                        self.rng.range(a[1], b[1]),
                        self.rng.range(a[2], b[2]),
                    ];
                }
                // `positionoffsetrandom`：给出生点加一个极小的随机抖动。
                // 依据：wallpaper-scene-renderer  ——
                // `r = distance × 0.02 × cbrt(rand)`，方向取单位球面上的随机点；若场景声明了至少
                // 两个控制点，把沿 CP0→CP1 的分量投影掉（只留垂直于连线的锯齿）。lightning 预设
                // 用它给电弧加自然抖动（`distance 100` ⇒ 最大 ~2 单位）。
                "positionoffsetrandom" => {
                    position_offset = ini.distance.unwrap_or(0.0);
                }
                // `remapinitialvalue`：见 `RemapInitCfg`。
                "remapinitialvalue" if new_ops_on() => {
                    let out_s = ini.output.as_deref().unwrap_or("");
                    let (prefix_op, out_kind) = remap_kind(out_s);
                    if out_kind != u8::MAX {
                        let explicit_op =
                            ini.operation.as_deref().map(|s| s.trim().to_ascii_lowercase());
                        let op = match explicit_op.as_deref() {
                            Some("set") | Some("remap") => 0,
                            Some("add") => 1,
                            Some("subtract") => 2,
                            Some("multiply") | Some("fade") => 3,
                            Some("") | None => {
                                if prefix_op != u8::MAX {
                                    prefix_op
                                } else {
                                    0
                                }
                            }
                            _ => 3,
                        };
                        remap_init = Some(RemapInitCfg {
                            in_min: ini.inputrangemin.unwrap_or(0.0),
                            in_max: ini.inputrangemax.unwrap_or(100.0),
                            out_min: vec3_of(&ini.outputrangemin, [0.0, 0.0, 0.0]),
                            out_max: vec3_of(&ini.outputrangemax, [1.0, 1.0, 1.0]),
                            op,
                            output: out_kind,
                            cp: cp_index(ini.inputcontrolpoint0),
                        });
                    }
                }
                _ => {}
            }
        }
        // 场景覆盖：life/size/speed 是倍率。`speed` 同时乘**角速度初值**
        // （linux-WE 的 `createAngularVelocityRandomInitializer` 里
        // `* speedOverride->getFloat()`）。
        life *= self.life_mul.max(0.0);
        size *= self.size_mul;
        vel = [
            vel[0] * self.speed_mul,
            vel[1] * self.speed_mul,
            vel[2] * self.speed_mul,
        ];
        ang_vel = [
            ang_vel[0] * self.speed_mul,
            ang_vel[1] * self.speed_mul,
            ang_vel[2] * self.speed_mul,
        ];
        // ★ 颜色口径（`WE_PARTICLE_MATERIAL_COLOR`）：
        //   · Chain（默认）：出生色 = `colorrandom`（上面循环已算好，缺省白）
        //     × 继承链 tint（**只有上层显式写了颜色才乘**）；
        //   · StrictMaterial（=1）：只取材质色（错误口径，A/B 用）；
        //   · Legacy（=0）：只用 `colorrandom`（不乘继承链 tint）。
        //   `colorchange` 算子另算（见 build），Chain/Legacy 下照常叠。
        // ⚠ 不能把 `color` 直接赋成 `base_color`：Gaze 的 Ember/Glow 颜色只写在
        //   `colorrandom`（橙 251,124,23→255,218,108 / 暖 255,196,175→255,221,155），
        //   材质/预设/对象都没写 color ⇒ 赋值会把它们全变成纯白。
        match color_mode() {
            ColorMode::Chain => {
                if self.base_color_explicit {
                    color = [
                        color[0] * self.base_color[0],
                        color[1] * self.base_color[1],
                        color[2] * self.base_color[2],
                    ];
                }
            }
            ColorMode::StrictMaterial => color = self.material_color,
            ColorMode::Legacy => {}
        }
        // `instanceoverride.color/colorn` 是**替换**（WE 编辑器语义）：出生时先盖掉
        // `colorrandom` 与继承 tint；`build` 里还会在 `colorchange` 之后再盖一次，
        // 保证最终颜色不会被逐帧算子染色。
        if let Some(c) = self.color_override {
            color = c;
        }
        color = [
            color[0] * self.color_mul[0] * self.brightness,
            color[1] * self.color_mul[1] * self.brightness,
            color[2] * self.color_mul[2] * self.brightness,
        ];

        // 位置：场景坐标（origin + 局部偏移，再按对象变换放大/旋转）
        // 局部偏移 = emitter.origin + 上面算出的 `offset`（都在对象局部空间）。
        let local = [
            base_origin[0] + offset[0],
            base_origin[1] + offset[1],
            base_origin[2] + offset[2],
        ];
        // 对象自带 `angles` 时，发射点偏移必须跟着旋转（`emit_xform`，列主序 M[r][c]）。
        // 没给 `emit_xform` ⇒ 旧行为（只乘 scale、不旋转）。
        // 事件子层：`spawn_base` = 父粒子位置（实例原点），局部偏移叠在它上面。
        let base = self.spawn_base.unwrap_or(self.origin);
        let mut pos = match self.emit_xform {
            Some(m3) => {
                let vx = m3[0] * local[0] + m3[1] * local[1] + m3[2] * local[2];
                let vy = m3[3] * local[0] + m3[4] * local[1] + m3[5] * local[2];
                let vz = m3[6] * local[0] + m3[7] * local[1] + m3[8] * local[2];
                // origin 已经是"取消那次 y 镜像"后的值 ⇒ 偏移的 y 也反号（同一套约定）
                [
                    base[0] + vx,
                    base[1] - vy,
                    base[2] + vz,
                ]
            }
            None => [
                base[0] + local[0] * self.emit_scale[0],
                base[1] + local[1] * self.emit_scale[1],
                base[2] + local[2],
            ],
        };
        // `layerimage`：出生点 = 依赖图片层里一个不透明像素映射到场景坐标的位置，
        // 初速 = 随机方向 × random(speedmin, speedmax)（WE 缺省 0.1..0.2），
        // 再加 `offsetmin/offsetmax` 抖动。采样点由 lib.rs 解码依赖图片后喂入。
        if em.name == "layerimage" && !self.layer_samples.is_empty() {
            let n = self.layer_samples.len();
            let idx = ((self.rng.f() * n as f32) as usize).min(n - 1);
            let mut sp = self.layer_samples[idx];
            let omin = v3(&em.offsetmin, [0.0; 3]);
            let omax = v3(&em.offsetmax, [0.0; 3]);
            sp[0] += self.rng.range(omin[0], omax[0]);
            sp[1] += self.rng.range(omin[1], omax[1]);
            sp[2] += self.rng.range(omin[2], omax[2]);
            pos = sp;
            // "Copy layer color"：出生色 = 图片在该采样点的像素色（仍乘实例
            // brightness / color 乘子，保持与普通颜色同一条收尾）。
            if self.layer_copy_color {
                if let Some(c) = self.layer_colors.get(idx) {
                    color = [
                        c[0] * self.color_mul[0] * self.brightness,
                        c[1] * self.color_mul[1] * self.brightness,
                        c[2] * self.color_mul[2] * self.brightness,
                    ];
                }
            }
            let spd = if em.speedmin == 0.0 && em.speedmax == 0.0 {
                // WE 的缺省（"Inherit layer motion" 的 min/max speed）。
                self.rng.range(0.1, 0.2)
            } else {
                self.rng.range(em.speedmin, em.speedmax)
            };
            let ang = self.rng.range(0.0, std::f32::consts::TAU);
            vel = [ang.cos() * spd, ang.sin() * spd, 0.0];
        }
        // `mapsequencearoundcontrolpoint`（初始化器）：把粒子沿控制点周围的环按序号摆位，
        // 位置/速度都按 早期实现的公式（见 `MapSeqCfg`）。`seq_index` 是**跨粒子**计数器
        // （早期实现的 `SpawnSequence` / linux-WE 的 `sequenceIndex` 都是"每 spawn 一次 +1"）。
        if let Some(ms) = self.mapseq {
            let count = ms.count.max(1.0);
            let seq = self.seq_index;
            self.seq_index = ((self.seq_index + 1) as f32 % count) as i32;
            let two_pi = std::f32::consts::TAU;
            let mut angle = two_pi * (seq as f32) / count;
            angle = angle * (ms.bounds[1] - ms.bounds[0]) + two_pi * ms.bounds[0];
            let center = self.cp[ms.cp];
            let mut axis = ms.axis;
            let al = len3(axis);
            axis = if al > 1e-6 {
                [axis[0] / al, axis[1] / al, axis[2] / al]
            } else {
                [0.0, 0.0, 1.0]
            };
            // 与轴正交的基底（早期实现 `SequenceBasis`：轴偏 z 时取 y、否则取 x）
            let mut basis = if axis[2].abs() > 0.5 {
                [0.0, 1.0, 0.0]
            } else {
                [1.0, 0.0, 0.0]
            };
            let d = dot3(basis, axis);
            basis = [basis[0] - axis[0] * d, basis[1] - axis[1] * d, basis[2] - axis[2] * d];
            let bl = len3(basis);
            if bl > 1e-6 {
                basis = [basis[0] / bl, basis[1] / bl, basis[2] / bl];
            }
            let mut tangent = cross3(basis, axis);
            let tl = len3(tangent);
            if tl > 1e-6 {
                tangent = [tangent[0] / tl, tangent[1] / tl, tangent[2] / tl];
            }
            let rel = [pos[0] - center[0], pos[1] - center[1], pos[2] - center[2]];
            let par = dot3(rel, axis);
            let parallel = [axis[0] * par, axis[1] * par, axis[2] * par];
            let radial = [
                rel[0] - parallel[0],
                rel[1] - parallel[1],
                rel[2] - parallel[2],
            ];
            let radius = len3(radial);
            let (sa, ca) = (angle.sin(), angle.cos());
            pos = [
                center[0] + parallel[0] + radius * (ca * basis[0] + sa * tangent[0]),
                center[1] + parallel[1] + radius * (ca * basis[1] + sa * tangent[1]),
                center[2] + parallel[2] + radius * (ca * basis[2] + sa * tangent[2]),
            ];
            // 速度：把随机的速度向量绕轴转 -angle（早期实现的最后一步）
            if ms.speed_max != [0.0, 0.0, 0.0] || ms.speed_min != [0.0, 0.0, 0.0] {
                let v0 = [
                    self.rng.range(ms.speed_min[0], ms.speed_max[0]),
                    self.rng.range(ms.speed_min[1], ms.speed_max[1]),
                    self.rng.range(ms.speed_min[2], ms.speed_max[2]),
                ];
                let (s2, c2) = (-angle).sin_cos();
                let k = 1.0 - c2;
                let (x, y, z) = (axis[0], axis[1], axis[2]);
                // Rodrigues 旋转（绕任意轴转 -angle）
                let rot = [
                    v0[0] * (c2 + k * x * x) + v0[1] * (k * x * y - s2 * z) + v0[2] * (k * x * z + s2 * y),
                    v0[0] * (k * y * x + s2 * z) + v0[1] * (c2 + k * y * y) + v0[2] * (k * y * z - s2 * x),
                    v0[0] * (k * z * x - s2 * y) + v0[1] * (k * z * y + s2 * x) + v0[2] * (c2 + k * z * z),
                ];
                vel[0] += rot[0];
                vel[1] += rot[1];
                vel[2] += rot[2];
            }
        }
        // `mapsequencebetweencontrolpoints`：按序号把粒子摆在 CP0→CP1 之间（含抛物弧、
        // 镜像往返、尺寸衰减与相干噪声）；速度清零（WE 是"摆放"不是"发射"）。
        if let Some(ms) = self.mapseq_between {
            let seq = self.seq_index.max(0) as u32;
            self.seq_index = self.seq_index.wrapping_add(1);
            let period = if ms.mirror {
                2 * (ms.count - 1)
            } else {
                ms.count
            };
            let pos_idx = seq % period;
            let idx = if ms.mirror && pos_idx >= ms.count {
                period - pos_idx
            } else {
                pos_idx
            };
            let t = idx as f32 / (ms.count - 1) as f32;
            let cp0 = self.cp[ms.cp_start];
            let cp1 = self.cp[ms.cp_end];
            let line = [cp1[0] - cp0[0], cp1[1] - cp0[1], cp1[2] - cp0[2]];
            let line_len = len3(line);
            let mut path = [cp0[0] + line[0] * t, cp0[1] + line[1] * t, cp0[2] + line[2] * t];
            let mut arc = ms.arc_dir;
            if len3(arc) < 1e-6 {
                arc = [-line[1], line[0], 0.0];
            }
            if len3(arc) < 1e-6 {
                arc = [0.0, 0.0, 1.0];
            }
            let al = len3(arc);
            arc = [arc[0] / al, arc[1] / al, arc[2] / al];
            if ms.arc_amount.abs() > 1e-6 {
                let k = ms.arc_amount * 4.0 * t * (1.0 - t) * line_len;
                path[0] += arc[0] * k;
                path[1] += arc[1] * k;
                path[2] += arc[2] * k;
            }
            if ms.size_reduction > 1e-6 {
                size *= (1.0 - ms.size_reduction * t).max(0.0);
            }
            // 与 WSR 相同的三阶正弦叠加；幅度 = 弦长×15%，两端用 sin(πt) 收口。
            let mut perp = [-line[1], line[0], 0.0];
            if len3(perp) < 1e-6 {
                perp = [0.0, 0.0, 1.0];
            }
            let pl = len3(perp);
            perp = [perp[0] / pl, perp[1] / pl, perp[2] / pl];
            let noise = (t * 2.5 * std::f32::consts::PI).sin() * 0.55
                + (t * 5.7 * std::f32::consts::PI).sin() * 0.30
                + (t * 11.3 * std::f32::consts::PI).sin() * 0.15;
            let amp = line_len * 0.15 * (t * std::f32::consts::PI).sin();
            path[0] += perp[0] * noise * amp;
            path[1] += perp[1] * noise * amp;
            path[2] += perp[2] * noise * amp;
            pos = path;
            vel = [0.0, 0.0, 0.0];
        }
        // `positionoffsetrandom`：在出生点上加一个极小的随机偏移；有 ≥2 个控制点时
        // 投影掉沿 CP0→CP1 的分量，只留垂直抖动（闪电的锯齿）。
        if position_offset > 0.0 {
            let r = position_offset * 0.02 * self.rng.f().cbrt();
            let z = self.rng.range(-1.0, 1.0);
            let phi = self.rng.range(0.0, std::f32::consts::TAU);
            let rxy = (1.0 - z * z).max(0.0).sqrt();
            let mut off = [rxy * phi.cos() * r, rxy * phi.sin() * r, z * r];
            if self.cp.len() >= 2 {
                let line = [
                    self.cp[1][0] - self.cp[0][0],
                    self.cp[1][1] - self.cp[0][1],
                    self.cp[1][2] - self.cp[0][2],
                ];
                let len2 = dot3(line, line);
                if len2 > 1e-10 {
                    let inv = 1.0 / len2.sqrt();
                    let dir = [line[0] * inv, line[1] * inv, line[2] * inv];
                    let d = dot3(off, dir);
                    off[0] -= dir[0] * d;
                    off[1] -= dir[1] * d;
                    off[2] -= dir[2] * d;
                }
            }
            pos[0] += off[0];
            pos[1] += off[1];
            pos[2] += off[2];
        }
        // `remapinitialvalue`：用最终出生位置到控制点的距离重映射 size/color。
        if let Some(ri) = remap_init {
            let cp = self.cp[ri.cp];
            let dist = len3([pos[0] - cp[0], pos[1] - cp[1], pos[2] - cp[2]]);
            let t = if ri.in_max > ri.in_min {
                ((dist - ri.in_min) / (ri.in_max - ri.in_min)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            match ri.output {
                0 => {
                    let mapped = ri.out_min[0] + (ri.out_max[0] - ri.out_min[0]) * t;
                    size = remap_op_apply(ri.op, size, mapped);
                }
                1 => {
                    for i in 0..3 {
                        let mapped = ri.out_min[i] + (ri.out_max[i] - ri.out_min[i]) * t;
                        color[i] = remap_op_apply(ri.op, color[i], mapped);
                    }
                }
                _ => {}
            }
        }
        let (freq, phase) = match self.osc {
            Some((fmin, fmax, _, _, _)) => (
                self.rng.range(fmin.max(0.01), fmax.max(0.01)),
                self.rng.range(0.0, 1.0),
            ),
            None => (0.0, 0.0),
        };
        // `oscillatealpha`：每粒子频率/相位（早期实现 `GenFrequency`：`phase = rand(phasemin, phasemax + 2π)`）
        let (alpha_freq, alpha_phase) = match self.osc_alpha {
            Some([fmin, fmax, _, _, pmin, pmax]) => (
                self.rng.range(fmin, fmax.max(fmin)),
                self.rng.range(pmin, pmax + std::f32::consts::TAU),
            ),
            None => (0.0, 0.0),
        };
        // 每颗粒子一个固定随机数：`animationmode:"randomframe"` 靠它把帧钉住
        let rand01 = self.rng.f();
        // `oscillatesize`：每粒子频率/相位（早期实现 `FrequencyValue::GenFrequency`：
        // `frequency = rand(fmin, fmax)`、`phase = rand(phasemin, phasemax + 2π)`）。
        let (size_freq, size_phase) = match self.osc_size {
            Some([fmin, fmax, _, _, pmin, pmax]) => (
                self.rng.range(fmin, fmax.max(fmin)),
                self.rng.range(pmin, pmax + std::f32::consts::TAU),
            ),
            None => (0.0, 0.0),
        };
        let seq = self.next_seq;
        self.next_seq += 1;
        let id = self.next_id;
        self.next_id += 1;
        Particle {
            pos,
            vel,
            birth_vel: vel,
            birth_pos: pos,
            age: 0.0,
            life: life.max(0.01),
            size,
            color,
            alpha0: alpha0.clamp(0.0, 1.0),
            phase,
            freq,
            rot,
            ang_vel,
            alpha_freq,
            alpha_phase,
            rand: rand01,
            size_freq,
            size_phase,
            seq,
            id,
            event_parent: 0,
        }
    }

    /// 事件子层的一帧发射：检测父粒子出生/死亡 + `eventfollow` 的持续发射。
    ///
    /// 语义依据官方 `particleelementpreviews`：
    /// * `eventspawn` / `eventdeath` 子预设是 `instantaneous: N` + `rate: 0`
    ///   ⇒ 每个事件在父粒子位置一次性喷 N 颗；
    /// * `eventfollow`（firefliestrail 等）是 `rate: R` ⇒ 每个父粒子一个发射器实例，
    ///   跟随父粒子、按 R 持续发射（本实现直接在父粒子当前位置生成，粒子出生后独立）。
    fn event_emit(&mut self, em: &Emitter, dt: f32) {
        let kind = match self.event_kind {
            Some(k) => k,
            None => return,
        };
        let burst = em.instantaneous.max(0.0).round() as usize;
        let count_r = if self.count_rate {
            self.count_mul
        } else {
            1.0
        };
        let rate =
            (em.rate * count_r * self.rate_scale() * self.emit_audio.scale(&self.audio)).max(0.0);
        let snaps = self.event_snaps.clone();
        let prev = self.event_prev.clone();
        let prev_ids: std::collections::HashSet<u64> = prev.iter().map(|s| s.id).collect();
        let cur_ids: std::collections::HashSet<u64> = snaps.iter().map(|s| s.id).collect();
        let first = !self.event_seen_first;
        self.event_seen_first = true;

        // 出生事件（eventspawn / eventfollow）。第一次喂快照时把所有现存父粒子
        // 视作已出生 —— 父层在子层 warmup 期间不喂快照，这里补一次爆发。
        if kind != EventKind::Death {
            for s in &snaps {
                if first || !prev_ids.contains(&s.id) {
                    for _ in 0..burst {
                        if !self.emit_event_child(em, *s) {
                            break;
                        }
                    }
                }
            }
        }
        // 死亡事件：上一帧有、这一帧没有的父粒子。
        if !first && kind == EventKind::Death {
            for s in &prev {
                if !cur_ids.contains(&s.id) {
                    for _ in 0..burst {
                        if !self.emit_event_child(em, *s) {
                            break;
                        }
                    }
                }
            }
        }
        // `eventfollow` 的持续发射：逐父粒子累加。
        if kind == EventKind::Follow && rate > 0.0 {
            let mut counts: Vec<(EventSnap, usize)> = Vec::new();
            for s in &snaps {
                let acc = self.event_emit_acc.entry(s.id).or_insert(0.0);
                *acc += rate * dt;
                let n = acc.floor() as usize;
                if n > 0 {
                    *acc -= n as f32;
                    counts.push((*s, n));
                }
            }
            self.event_emit_acc.retain(|id, _| cur_ids.contains(id));
            for (s, n) in counts {
                for _ in 0..n {
                    if !self.emit_event_child(em, s) {
                        break;
                    }
                }
            }
        }
        self.event_prev = snaps;
    }

    /// 在父粒子快照位置生成一颗事件子粒子（带 inheritinitialvaluefromevent 初始值）。
    fn emit_event_child(&mut self, em: &Emitter, snap: EventSnap) -> bool {
        if self.particles.len() >= self.capacity() {
            return false;
        }
        self.spawn_event = Some(snap);
        self.spawn_base = Some(snap.pos);
        let mut p = self.spawn(em);
        self.spawn_base = None;
        self.spawn_event = None;
        p.event_parent = snap.id;
        let list = self.inherit_init.clone();
        for (op, target) in list {
            Self::inherit_apply(&mut p, &snap, op, target, 1.0);
        }
        self.particles.push(p);
        true
    }

    /// 把父粒子的一个属性写进子粒子（`inheritinitialvaluefromevent` /
    /// `inheritvaluefromevent` 共用；`blend` = 0 不变、1 完全写入）。
    fn inherit_apply(p: &mut Particle, ev: &EventSnap, op: u8, target: u8, blend: f32) {
        if blend <= 0.0 {
            return;
        }
        let write_color = |p: &mut Particle| {
            p.color = remap_apply_vec(op, p.color, ev.color, 0, blend);
        };
        match target {
            0 => write_color(p),
            1 => {
                write_color(p);
                p.alpha0 = remap_apply(op, p.alpha0, ev.alpha, blend);
            }
            2 => p.alpha0 = remap_apply(op, p.alpha0, ev.alpha, blend),
            3 => p.vel = remap_apply_vec(op, p.vel, ev.vel, 0, blend),
            4 => p.size = remap_apply(op, p.size, ev.size, blend),
            5 => p.rot = remap_apply_vec(op, p.rot, ev.rot, 0, blend),
            6 => p.ang_vel = remap_apply_vec(op, p.ang_vel, ev.ang_vel, 0, blend),
            _ => {}
        }
    }

    /// `inheritvaluefromevent` 的每帧部分：按父粒子 id 找当前快照并写入（父已死 ⇒ 不变）。
    fn inherit_from_events(
        ops: &[InheritCfg],
        snaps: &[EventSnap],
        p: &mut Particle,
        t01: f32,
    ) {
        if ops.is_empty() || p.event_parent == 0 {
            return;
        }
        let Some(ev) = snaps.iter().find(|s| s.id == p.event_parent) else {
            return;
        };
        for cfg in ops {
            let blend = cfg.blend.map(|b| b.weight(t01)).unwrap_or(1.0);
            Self::inherit_apply(p, ev, cfg.op, cfg.target, blend);
        }
    }

    /// 生成粒子顶点（每个 17 个 f32，见 `gl_ctx::PARTICLE_FLOATS` 的布局说明）
    /// 诊断开关 `WE_PARTICLE_ALPHA_FORCE=<0..1>`（第三轮加的探针，**默认不开 ⇒ 逐字节不变**）：
    /// 把所有粒子的最终 alpha 钉成给定值。用途：区分「这层粒子没被发射/没画」与
    /// 「画了但 alpha 算成 0」——`WE_DEBUG_PARTICLES_BIG=1`（染红 + 20 倍尺寸）能让
    /// **alpha≠0** 的粒子显形，但强不了 alpha；两者一起用才能把 夏日影 「平整积雪」
    /// （`snowflat`，instanceoverride alpha=3.0/rate=0.6）那条「整层 0 像素」定位到 alpha。
    pub fn build(&self, out: &mut Vec<[f32; 17]>) {
        // `rope` / `ropetrail`：完全不同的几何（把粒子或位置历史连成带宽的四边形）。
        // 两者都走 WE 官方 `genericropeparticle` 的**无几何 shader**展开路径
        // （早期实现在 `geometry_shader_supported=false` 时同样走这条，CPU 展开 4 角）。
        if self.rope.is_some() {
            self.build_rope(out);
            return;
        }
        let aforce: Option<f32> = std::env::var("WE_PARTICLE_ALPHA_FORCE")
            .ok()
            .and_then(|v| v.parse::<f32>().ok());
        // `alphafade` 的 `fadeintime`/`fadeouttime` 是**归一化寿命位置**（0..1 的
        // age01），不是秒 —— 三份参照一致：
        // * linux-WE `CParticle.cpp` 的 `createAlphaFadeOperator`：`life =
        //   p.getLifetimePos()`（`age/lifetime`），再与 fadeInTime/fadeOutTime 比较；
        // * 早期实现的 `AlphaFadeOperator`：`LifetimePosition(...)`；
        // * wallpaper-scene-renderer （alphafade 一节）：注释明写
        //   "FRACTION-OF-LIFETIME thresholds on normalised age"，缺省 0.5/0.5。
        // 旧代码把两者当**秒**用 ⇒ Gaze 的 emberglow（fadeintime 0.5、缺 fadeouttime）
        // 全寿命几乎不透明、多颗大光斑叠成一片死白；ember（fadeouttime 1）反被错误地
        // 在生命最后 1 秒压暗。`WE_PARTICLE_ALPHA_NORM=0` 回旧口径做 A/B。
        let norm_fade = std::env::var("WE_PARTICLE_ALPHA_NORM").ok().as_deref() != Some("0");
        // 诊断档 `WE_PARTICLE_FRAME_DEBUG=1`：本帧实际写进 `a_TexCoordVec4C1.w` 的
        // 寿命进度统计（以及换算出的精灵帧号）。对齐 Windows `ComputeSpriteFrame`
        // 时用它确认「送进去的是归一化寿命 × sequencemultiplier」，不是别的口径。
        let frame_dbg = std::env::var("WE_PARTICLE_FRAME_DEBUG").is_ok();
        let mut frame_dbg_vals: Vec<f32> = Vec::new();
        let mut frame_dbg_ages: Vec<(f32, f32)> = Vec::new();
        for p in &self.particles {
            let t = p.age / p.life;
            // alpha 算子按声明顺序执行；每个算子都从出生 alpha 重算（WE / linux-WE：
            // `p.alpha = p.initial.alpha × multiplier`），不是逐个累乘 ⇒ 多个算子时
            // 最后一个生效。
            let mut a = p.alpha0;
            for op in &self.alpha_ops {
                let factor = match *op {
                    AlphaOp::Fade { fadein, fadeout } => {
                        if norm_fade {
                            let age01 = t.clamp(0.0, 1.0);
                            // 参照实现是 **if / else if**（linux-WE 都是先判淡入、
                            // 否则再判淡出）⇒ 两个窗口重叠时以淡入为准，不能两边乘。
                            if fadein > 0.0 && age01 <= fadein {
                                (age01 / fadein).clamp(0.0, 1.0)
                            } else if fadeout < 1.0 - 1e-6 && age01 > fadeout {
                                ((1.0 - age01) / (1.0 - fadeout)).clamp(0.0, 1.0)
                            } else {
                                1.0
                            }
                        } else {
                            // 旧口径（秒）：`WE_PARTICLE_ALPHA_NORM=0` 逐字节复现。
                            let mut f = 1.0;
                            if fadein > 0.0 {
                                f *= (p.age / fadein).clamp(0.0, 1.0);
                            }
                            if fadeout > 0.0 {
                                f *= ((p.life - p.age) / fadeout).clamp(0.0, 1.0);
                            }
                            f
                        }
                    }
                    // `alphachange`：与 sizechange 同一个 fadeValue 公式，只是乘在 alpha 上。
                    AlphaOp::Change { st, en, sv, ev } => {
                        if en > st {
                            sv + (ev - sv) * ((t - st) / (en - st)).clamp(0.0, 1.0)
                        } else if t >= en {
                            ev
                        } else {
                            sv
                        }
                    }
                };
                a = p.alpha0 * factor;
            }
            a *= self.alpha;
            // oscillatealpha：乘在**上面那一串（alphafade 之后的 alpha）**上
            // 参照实现把它当作 base（每帧由 alphafade 刷新）再乘振荡系数。
            // `multiplier = mix(scalemin, scalemax, (cos(freq*age + phase) + 1) / 2)`。
            if let Some([_, _, smin, smax, _, _]) = self.osc_alpha {
                let w = p.alpha_freq;
                let cos01 = ((w * p.age + p.alpha_phase).cos() + 1.0) * 0.5;
                let m = smin + (smax - smin) * cos01;
                // blend-in/out：乘子按权重从恒等 1.0 插进来（`w>=1` 时原值直通）。
                a *= match self.blend_osc_alpha {
                    Some(b) => blend_mul(b.weight(t), m),
                    None => m,
                };
            }
            if let Some(x) = aforce {
                a = x;
            }
            if a <= 0.001 {
                continue;
            }
            // sizechange / colorchange：**与参照 `fadeValue` 完全一致** —— 端点钳制、无条件应用、
            // 后一个算子覆盖前一个（`CParticle.cpp:1159/1160`：`p.size = p.initial.size × fadeValue(life,…)`）。
            // ⚠ 之前我写成"窗口外回落到初值" ⇒ 火把尺寸在 20% 寿命后弹回 1.0、颜色从红弹回白。
            let mut size = p.size;
            for (st, en, sv, ev) in &self.size_ops {
                let f = if en > st {
                    ((t - st) / (en - st)).clamp(0.0, 1.0)
                } else if t >= *en {
                    1.0
                } else {
                    0.0
                };
                size = p.size * (sv + (ev - sv) * f);
            }
            // `oscillatesize`：乘在**上面算出的 size**（= sizechange 之后）上，
            // `multiplier = mix(scalemin, scalemax, (cos(freq×age + phase)+1)/2)` —— 与
            // `oscillatealpha` 同一套公式（早期实现 `OscillateScalarOperator` / linux-WE
            // `createOscillateSizeOperator`：`p.size = base × multiplier`，base 是"每帧刷新的 size"）。
            if let Some([_, _, smin, smax, _, _]) = self.osc_size {
                let cos01 = ((p.size_freq * p.age + p.size_phase).cos() + 1.0) * 0.5;
                let m = smin + (smax - smin) * cos01;
                // blend-in/out：同 `oscillatealpha`。
                size *= match self.blend_osc_size {
                    Some(b) => blend_mul(b.weight(t), m),
                    None => m,
                };
            }
            let mut col = p.color;
            // ★ `StrictMaterial`（=1，错误口径）下不叠 colorchange；默认 Chain 与
            //   Legacy 都照常叠（`torch.json` 的 `1 0.749 0 → 1 0 0` 是 Ice 暖色火的来源）。
            if color_mode() != ColorMode::StrictMaterial {
                for (st, en, sv, ev) in &self.color_ops {
                    let f = if en > st {
                        ((t - st) / (en - st)).clamp(0.0, 1.0)
                    } else if t >= *en {
                        1.0
                    } else {
                        0.0
                    };
                    col = [
                        p.color[0] * (sv[0] + (ev[0] - sv[0]) * f),
                        p.color[1] * (sv[1] + (ev[1] - sv[1]) * f),
                        p.color[2] * (sv[2] + (ev[2] - sv[2]) * f),
                    ];
                }
            }
            // `remapvalue` 的渲染期输出（opacity/size/color；在其它算子之后、
            // 顶点颜色生成之前，与 WE 的算子声明顺序一致）。
            let (ra, rs, rc) = self.apply_remap_render(p, a, size, col, t);
            a = ra;
            size = rs;
            col = rc;
            // ★ 实例覆盖色是**最终替换**：`colorchange` 不能再把它染回去。
            //   SteamLogoShattered 的 Torch：作者 colorchange 红/橙，但对象
            //   `colorn 0.753` 灰覆盖后 Windows 显示白；旧顺序会留下红焰。
            if color_override_final() {
                if let Some(c) = self.color_override {
                    col = c;
                }
            }
            // oscillateposition：按 mask 方向做正弦位移（简化）
            let mut pos = p.pos;
            let mut vel = p.vel;
            // ★ 方向空间：整台粒子绕发射器原点做一次刚性旋转（+ scale 符号镜像）。
            //   模拟仍在对象局部空间（所有算子、控制点、碰撞都不动），只在出顶点前把
            //   **中心与速度**一起转到场景方向 ⇒ 发射点的局部偏移也一起转（早期实现的
            //   `SceneNode(T·R·S)` 语义）。`None`（local/legacy）⇒ 一个字节都不碰。
            if let Some(m) = self.dir_m3 {
                let o = self.origin;
                let rel = [pos[0] - o[0], pos[1] - o[1], pos[2] - o[2]];
                pos = [
                    o[0] + m[0] * rel[0] + m[1] * rel[1] + m[2] * rel[2],
                    o[1] + m[3] * rel[0] + m[4] * rel[1] + m[5] * rel[2],
                    o[2] + m[6] * rel[0] + m[7] * rel[1] + m[8] * rel[2],
                ];
                vel = [
                    m[0] * vel[0] + m[1] * vel[1] + m[2] * vel[2],
                    m[3] * vel[0] + m[4] * vel[1] + m[5] * vel[2],
                    m[6] * vel[0] + m[7] * vel[1] + m[8] * vel[2],
                ];
            }
            if let Some((_, _, mask, smin, smax)) = self.osc {
                let amp0 = smin + (smax - smin) * 0.5;
                // blend-in/out：位移幅度按权重从 0 插进来。
                let amp = match self.blend_osc {
                    Some(b) => blend_add(b.weight(t), amp0),
                    None => amp0,
                };
                let s = (self.time * p.freq * std::f32::consts::TAU + p.phase * std::f32::consts::TAU).sin();
                pos[0] += mask[0] * s * amp;
                pos[1] += mask[1] * s * amp;
                pos[2] += mask[2] * s * amp;
            }
            let c0 = [col[0], col[1], col[2], a];
            // 隔离实验：WE_DEBUG_PARTICLES_BIG=1 时染红 + 放大 20 倍
            let (c0, size) = if std::env::var("WE_DEBUG_PARTICLES_BIG").is_ok() {
                ([1.0, 0.0, 0.0, 1.0], size * 20.0)
            } else {
                (c0, size)
            };
            // 四边形角（0/1）—— shader 用它既当纹理 uv 又当撑开方向
            let corners = [
                [0.0f32, 0.0f32],
                [1.0, 0.0],
                [1.0, 1.0],
                [0.0, 0.0],
                [1.0, 1.0],
                [0.0, 1.0],
            ];
            // 精灵表选帧用的"寿命进度"：`randomframe` ⇒ 每颗粒子固定的随机值（帧钉住），
            // 其余 ⇒ `frac(寿命比例 × sequencemultiplier)`。见 `frame_value`。
            let frame_life = self.frame_value(p);
            if frame_dbg {
                frame_dbg_vals.push(frame_life);
                frame_dbg_ages.push((p.age, p.life));
            }
            // `spritetrail`：`right/up` 由「眼位 + 速度」算（WE 官方
            // `common_particles.h:42-52` 的 `ComputeParticleTrailTangents` 逐行复刻），
            // 再把**对象缩放**作用到整个偏移上 —— 与下面 sprite 的 `quad_scale` 同一件事。
            if let Some([tlen, tmax, tmin]) = self.trail_cfg {
                let eye = std::env::var("WE_TRAIL_EYE")
                    .ok()
                    .and_then(|v| v.parse::<f32>().ok())
                    .unwrap_or(1.0e6);
                let sx = self.quad_scale.map(|s| s[0]).unwrap_or(1.0);
                let sy = self.quad_scale.map(|s| s[1]).unwrap_or(1.0);
                let vlen = len3(vel);
                // 速度为 0 ⇒ GPU 侧 `normalize(cross(...,0)) = normalize(0)`（未定义/NaN），
                // 本来就是一个像素都画不出来 ⇒ CPU 侧同样整颗跳过（不是"丢掉一颗星"）。
                if vlen > 1e-6 {
                    // eyeDirection = localPosition − mul(vec4(g_EyePosition,1), g_ModelMatrixInverse)
                    // （单位阵）—— 与 `gl_ctx::draw_batch` 里设的 `g_EyePosition` **同一个值**。
                    let ed = [pos[0], pos[1], pos[2] - eye];
                    let r = cross3(ed, vel);
                    let rl = len3(r);
                    if rl > 1e-9 {
                        let right = [r[0] / rl, r[1] / rl, r[2] / rl];
                        // up = 速度单位向量 × max(minlength, min(|v|×length, maxlength))
                        // （照 shader 逐字：`max(g_RenderVar0.z, min(trailLength*g_RenderVar0.x, g_RenderVar0.y))`
                        // 用 `max/min` 而不是 `clamp`：`maxlength < minlength` 时 clamp 会 panic，
                        // 而 shader 的写法只是取 minlength）
                        let l = tmin.max((vlen * tlen).min(tmax));
                        let up = [
                            vel[0] / vlen * l,
                            vel[1] / vlen * l,
                            vel[2] / vlen * l,
                        ];
                        for q in corners.iter() {
                            let (du, dv) = (q[0] - 0.5, q[1] - 0.5);
                            // position = P + size·right·(u−.5) − size·up·(v−.5)·ratio
                            let ox = size * (du * right[0] - self.tex_ratio * dv * up[0]);
                            let oy = size * (du * right[1] - self.tex_ratio * dv * up[1]);
                            let oz = size * (du * right[2] - self.tex_ratio * dv * up[2]);
                            out.push([
                                pos[0] + sx * ox,
                                pos[1] + sy * oy,
                                pos[2] + oz,
                                q[0],
                                q[1],
                                p.rot[2],
                                0.0, // size：已由 CPU 展开
                                p.rot[0],
                                p.rot[1],
                                p.vel[0],
                                p.vel[1],
                                p.vel[2],
                                frame_life,
                                c0[0],
                                c0[1],
                                c0[2],
                                c0[3],
                            ]);
                        }
                        continue;
                    }
                }
                continue;
            }
            // 新语义：CPU 侧把「对象缩放 × 粒子自转」展开成**场景空间的真实四角**，
            // 顶点里的 size 写 0 ⇒ 顶点 shader 的 `ComputeParticlePosition` 不再撑开
            // （`positionAndSize.w = 0` ⇒ 只返回 `a_Position`）。依据见 `quad_scale` 字段。
            if let Some([sx, sy]) = self.quad_scale {
                // 顶点 shader 的 `ComputeParticleTangents`：把它的 `mRotation` **逐字**在 CPU 侧
                // 重算（`g_OrientationRight/Up/Forward` = 单位阵；`mul(a,b)` 在我们的前导块里
                // 定义成 `(b)*(a)`；GLSL 的 `mat3(...)` 是**列主序填充** ⇒ 下面每个矩阵按行写出）：
                // mRotation = mul(mul(A_z, B_x), C_y) = C_y · B_x · A_z
                // right = mRotation·(1,0,0) = 第 0 列 ；up = mRotation·(0,1,0) = 第 1 列
                let (sxr, cxr) = p.rot[0].sin_cos();
                let (syr, cyr) = p.rot[1].sin_cos();
                let (szr, czr) = p.rot[2].sin_cos();
                let a = [[czr, szr, 0.0], [-szr, czr, 0.0], [0.0, 0.0, 1.0]];
                let b = [[1.0, 0.0, 0.0], [0.0, cxr, sxr], [0.0, -sxr, cxr]];
                let c = [[cyr, 0.0, -syr], [0.0, 1.0, 0.0], [syr, 0.0, cyr]];
                let mul3 = |m: [[f32; 3]; 3], n: [[f32; 3]; 3]| -> [[f32; 3]; 3] {
                    let mut o = [[0.0f32; 3]; 3];
                    for (i, row) in o.iter_mut().enumerate() {
                        for (j, cell) in row.iter_mut().enumerate() {
                            *cell = (0..3).map(|k| m[i][k] * n[k][j]).sum();
                        }
                    }
                    o
                };
                let m3 = mul3(c, mul3(b, a));
                // 右向量 / 上向量（列 0 / 列 1）
                let right = [m3[0][0], m3[1][0], m3[2][0]];
                let up = [m3[0][1], m3[1][1], m3[2][1]];
                for q in corners.iter() {
                    let (du, dv) = (q[0] - 0.5, q[1] - 0.5);
                    // position = p + size·right·(u−.5) − size·up·(v−.5)·ratio
                    let ox = size * (du * right[0] - self.tex_ratio * dv * up[0]);
                    let oy = size * (du * right[1] - self.tex_ratio * dv * up[1]);
                    out.push([
                        pos[0] + sx * ox,
                        pos[1] + sy * oy,
                        pos[2],
                        q[0],
                        q[1],
                        p.rot[2],
                        0.0, // size：已由 CPU 展开，shader 不得再乘一次
                        p.rot[0],
                        p.rot[1],
                        p.vel[0],
                        p.vel[1],
                        p.vel[2],
                        frame_life,
                        c0[0],
                        c0[1],
                        c0[2],
                        c0[3],
                    ]);
                }
                continue;
            }
            for q in corners.iter() {
                out.push([
                    pos[0],
                    pos[1],
                    pos[2],
                    q[0],
                    q[1],
                    p.rot[2],   // 旋转 z（a_TexCoordVec4.z）
                    size,       // 尺寸
                    p.rot[0],   // 旋转 x（a_TexCoordC2.x）
                    p.rot[1],   // 旋转 y（a_TexCoordC2.y）
                    p.vel[0],
                    p.vel[1],
                    p.vel[2],
                    frame_life, // a_TexCoordVec4C1.w：精灵表按它选帧
                    c0[0],
                    c0[1],
                    c0[2],
                    c0[3],
                ]);
            }
        }
        if frame_dbg && !frame_dbg_vals.is_empty() {
            let n = frame_dbg_vals.len() as f32;
            let (mut mn, mut mx, mut sum) = (f32::MAX, f32::MIN, 0.0f32);
            for v in &frame_dbg_vals {
                mn = mn.min(*v);
                mx = mx.max(*v);
                sum += *v;
            }
            let frames = self.seq_frames.max(1) as f32;
            let amin = frame_dbg_ages.iter().map(|(a, _)| *a).fold(f32::MAX, f32::min);
            let amax = frame_dbg_ages.iter().map(|(a, _)| *a).fold(f32::MIN, f32::max);
            let lmin = frame_dbg_ages.iter().map(|(_, l)| *l).fold(f32::MAX, f32::min);
            let lmax = frame_dbg_ages.iter().map(|(_, l)| *l).fold(f32::MIN, f32::max);
            eprintln!(
                "[粒子帧] n={} w min={mn:.4} mean={:.4} max={mx:.4} ⇒ 帧 {:.1}..{:.1}（共 {}，randomframe={}）age={amin:.2}..{amax:.2}s life={lmin:.2}..{lmax:.2}s",
                frame_dbg_vals.len(),
                sum / n,
                (mn * frames).floor(),
                (mx * frames).floor().min(frames - 1.0),
                self.seq_frames,
                self.random_frame
            );
        }
    }

    /// 绳索粒子的最终渲染属性 `(位置, 尺寸, 颜色+alpha)`。与 `build` 的 sprite 路径
    /// 同一套 alpha/size/color 算子；绳索路径**不跳过 alpha≈0 的粒子**（它们仍是
    /// 绳子的中间节点，跳过会把带子断开 —— 早期实现也保留全部存活粒子）。
    fn rope_appearance(
        &self,
        p: &Particle,
        aforce: Option<f32>,
        norm_fade: bool,
    ) -> ([f32; 3], f32, [f32; 4]) {
        let t = p.age / p.life;
        let mut a = p.alpha0;
        for op in &self.alpha_ops {
            let factor = match *op {
                AlphaOp::Fade { fadein, fadeout } => {
                    if norm_fade {
                        let age01 = t.clamp(0.0, 1.0);
                        if fadein > 0.0 && age01 <= fadein {
                            (age01 / fadein).clamp(0.0, 1.0)
                        } else if fadeout < 1.0 - 1e-6 && age01 > fadeout {
                            ((1.0 - age01) / (1.0 - fadeout)).clamp(0.0, 1.0)
                        } else {
                            1.0
                        }
                    } else {
                        let mut f = 1.0;
                        if fadein > 0.0 {
                            f *= (p.age / fadein).clamp(0.0, 1.0);
                        }
                        if fadeout > 0.0 {
                            f *= ((p.life - p.age) / fadeout).clamp(0.0, 1.0);
                        }
                        f
                    }
                }
                AlphaOp::Change { st, en, sv, ev } => {
                    if en > st {
                        sv + (ev - sv) * ((t - st) / (en - st)).clamp(0.0, 1.0)
                    } else if t >= en {
                        ev
                    } else {
                        sv
                    }
                }
            };
            a = p.alpha0 * factor;
        }
        a *= self.alpha;
        if let Some([_, _, smin, smax, _, _]) = self.osc_alpha {
            let cos01 = ((p.alpha_freq * p.age + p.alpha_phase).cos() + 1.0) * 0.5;
            let m = smin + (smax - smin) * cos01;
            a *= match self.blend_osc_alpha {
                Some(b) => blend_mul(b.weight(t), m),
                None => m,
            };
        }
        if let Some(x) = aforce {
            a = x;
        }
        let mut size = p.size;
        for (st, en, sv, ev) in &self.size_ops {
            let f = if en > st {
                ((t - st) / (en - st)).clamp(0.0, 1.0)
            } else if t >= *en {
                1.0
            } else {
                0.0
            };
            size = p.size * (sv + (ev - sv) * f);
        }
        if let Some([_, _, smin, smax, _, _]) = self.osc_size {
            let cos01 = ((p.size_freq * p.age + p.size_phase).cos() + 1.0) * 0.5;
            let m = smin + (smax - smin) * cos01;
            size *= match self.blend_osc_size {
                Some(b) => blend_mul(b.weight(t), m),
                None => m,
            };
        }
        let mut col = p.color;
        if color_mode() != ColorMode::StrictMaterial {
            for (st, en, sv, ev) in &self.color_ops {
                let f = if en > st {
                    ((t - st) / (en - st)).clamp(0.0, 1.0)
                } else if t >= *en {
                    1.0
                } else {
                    0.0
                };
                col = [
                    p.color[0] * (sv[0] + (ev[0] - sv[0]) * f),
                    p.color[1] * (sv[1] + (ev[1] - sv[1]) * f),
                    p.color[2] * (sv[2] + (ev[2] - sv[2]) * f),
                ];
            }
        }
        let (ra, rs, rc) = self.apply_remap_render(p, a, size, col, t);
        a = ra;
        size = rs;
        col = rc;
        let mut pos = self.rope_xform_pos(p.pos);
        if let Some((_, _, mask, smin, smax)) = self.osc {
            let amp0 = smin + (smax - smin) * 0.5;
            let amp = match self.blend_osc {
                Some(b) => blend_add(b.weight(t), amp0),
                None => amp0,
            };
            let s = (self.time * p.freq * std::f32::consts::TAU
                + p.phase * std::f32::consts::TAU)
                .sin();
            pos[0] += mask[0] * s * amp;
            pos[1] += mask[1] * s * amp;
            pos[2] += mask[2] * s * amp;
        }
        if std::env::var("WE_DEBUG_PARTICLES_BIG").is_ok() {
            (pos, size * 20.0, [1.0, 0.0, 0.0, 1.0])
        } else {
            (pos, size, [col[0], col[1], col[2], a])
        }
    }

    /// 绳索路径的「局部 → 场景」变换（与 `build` 的 `dir_m3` 分支同一件事；历史点
    /// 在模拟空间里，出顶点时也要过它）。
    fn rope_xform_pos(&self, pos: [f32; 3]) -> [f32; 3] {
        match self.dir_m3 {
            None => pos,
            Some(m) => {
                let o = self.origin;
                let rel = [pos[0] - o[0], pos[1] - o[1], pos[2] - o[2]];
                [
                    o[0] + m[0] * rel[0] + m[1] * rel[1] + m[2] * rel[2],
                    o[1] + m[3] * rel[0] + m[4] * rel[1] + m[5] * rel[2],
                    o[2] + m[6] * rel[0] + m[7] * rel[1] + m[8] * rel[2],
                ]
            }
        }
    }

    /// 一个绳段的 6 个顶点（两三角形）。几何逐行照 WE 官方
    /// `genericropeparticle.vert` 的 `#else`（无几何 shader）分支：
    ///
    /// `text
    /// trailRight = normalize(cross(eyeDirection, 切线)) * size
    /// position   = mix(start, end, v) + mix(rightStart, rightEnd, v) * (u*2 - 1)
    /// uv         = (u, mix(uvMin, uvMin+uvDelta, v))
    /// `
    ///
    /// `c1` / `c2` 是上/下下个点的位置（顶点里存的 "spline control point"：
    /// 非几何路径里 `CPStart = start − c1`、`CPEnd = end − c2`）。非 thick 时
    /// 两端用同一份 size/color（WE 的 `#if THICKFORMAT` 才会在两端写不同值）。
    ///
    /// ⚠ 官方 shader 的 `position += right * uvs.x * 2.0 - 1.0` 里那个 `- 1.0`
    /// 会给 **xyz 三个分量都减 1**（HLSL 标量广播；场景单位下不到 1 像素），本实现
    /// 不复刻这个笔误 —— 只保留 `±right`。
    #[allow(clippy::too_many_arguments)]
    fn push_rope_quad(
        &self,
        out: &mut Vec<[f32; 17]>,
        start: [f32; 3],
        end: [f32; 3],
        c1: [f32; 3],
        c2: [f32; 3],
        size_start: f32,
        size_end: f32,
        color_start: [f32; 4],
        color_end: [f32; 4],
        trail_len: f32,
        trail_pos: f32,
        is_trail: bool,
        seg_max: f32,
        time_off: f32,
    ) {
        // 非 thick：两端同色同宽（早期实现 `GenRopeParticleData` 的 non-THICKFORMAT 分支）。
        let (size_end, color_end) = if is_trail {
            (size_end, color_end)
        } else {
            (size_start, color_start)
        };
        // eyeDirection = g_OrientationForward × g_ModelMatrixInverse = (0,0,1)
        // ⇒ cross((0,0,1), v) = (-v.y, v.x, 0)。
        let d = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
        let cp_s = [start[0] - c1[0], start[1] - c1[1], start[2] - c1[2]];
        let cp_e = [end[0] - c2[0], end[1] - c2[1], end[2] - c2[2]];
        let tan_s = [d[0] + cp_s[0], d[1] + cp_s[1], d[2] + cp_s[2]];
        let tan_e = [d[0] - cp_e[0], d[1] - cp_e[1], d[2] - cp_e[2]];
        let mut rs = [-tan_s[1], tan_s[0], 0.0];
        let mut re = [-tan_e[1], tan_e[0], 0.0];
        let rl = len3(rs);
        rs = if rl > 1e-9 {
            [rs[0] / rl, rs[1] / rl, rs[2] / rl]
        } else {
            [0.0; 3]
        };
        let rl = len3(re);
        re = if rl > 1e-9 {
            [re[0] / rl, re[1] / rl, re[2] / rl]
        } else {
            [0.0; 3]
        };
        // 对象缩放（WE 的模型矩阵；本渲染器已在 CPU 侧展开，故在这里乘）。
        let (sx, sy) = self.quad_scale.map(|s| (s[0], s[1])).unwrap_or((1.0, 1.0));
        rs = [rs[0] * size_start * sx, rs[1] * size_start * sy, rs[2] * size_start];
        re = [re[0] * size_end * sx, re[1] * size_end * sy, re[2] * size_end];
        // UV（WE `genericropeparticle.vert` 的 `#elif TRAILRENDERER` / `#else` 两条分支）
        let (uv_min, uv_delta) = if is_trail {
            let mut usable = trail_len - 1.0;
            if trail_len < seg_max {
                usable += time_off;
            }
            if usable.abs() < 1e-4 {
                (0.0, 0.0)
            } else {
                let mut m = (trail_pos - (1.0 - time_off)) / usable;
                let mut dl = 1.0 / usable;
                if trail_pos < 0.5 {
                    m = 0.0;
                    dl = time_off / usable;
                }
                (m, dl)
            }
        } else {
            let usable = trail_len - 1.0;
            if usable <= 1e-4 {
                (0.0, 0.0)
            } else {
                (1.0 - trail_pos / usable, -1.0 / usable)
            }
        };
        // 四角顺序与 早期实现相同（三角 (0,1,3)(1,2,3)）。
        const CORNERS: [[f32; 2]; 4] = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
        const ORDER: [usize; 6] = [0, 1, 3, 1, 2, 3];
        for &ci in &ORDER {
            let u = CORNERS[ci][0];
            let v = CORNERS[ci][1];
            let px = start[0]
                + (end[0] - start[0]) * v
                + (rs[0] + (re[0] - rs[0]) * v) * (u * 2.0 - 1.0);
            let py = start[1]
                + (end[1] - start[1]) * v
                + (rs[1] + (re[1] - rs[1]) * v) * (u * 2.0 - 1.0);
            let pz = start[2]
                + (end[2] - start[2]) * v
                + (rs[2] + (re[2] - rs[2]) * v) * (u * 2.0 - 1.0);
            let col = [
                color_start[0] + (color_end[0] - color_start[0]) * v,
                color_start[1] + (color_end[1] - color_start[1]) * v,
                color_start[2] + (color_end[2] - color_start[2]) * v,
                color_start[3] + (color_end[3] - color_start[3]) * v,
            ];
            out.push([
                px,
                py,
                pz,
                u,
                uv_min + uv_delta * v,
                0.0,
                0.0, // size=0：已由 CPU 展开（与 quad_scale 路径同一判据）
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                col[0],
                col[1],
                col[2],
                col[3],
            ]);
        }
    }

    /// `rope` / `ropetrail` 的顶点生成（见 [`Self::push_rope_quad`] 的依据）。
    fn build_rope(&self, out: &mut Vec<[f32; 17]>) {
        let cfg = match self.rope {
            Some(c) => c,
            None => return,
        };
        let aforce: Option<f32> = std::env::var("WE_PARTICLE_ALPHA_FORCE")
            .ok()
            .and_then(|v| v.parse::<f32>().ok());
        let norm_fade = std::env::var("WE_PARTICLE_ALPHA_NORM").ok().as_deref() != Some("0");
        let app: Vec<([f32; 3], f32, [f32; 4])> = self
            .particles
            .iter()
            .map(|p| self.rope_appearance(p, aforce, norm_fade))
            .collect();
        match cfg.kind {
            RopeKind::Rope => {
                // 按出生序分组：`seq / count`（早期实现）。
                // 没有 `mapsequencebetweencontrolpoints` ⇒ 全部存活粒子一组。
                let count = cfg.sequence_count.filter(|c| *c >= 2);
                let mut begin = 0usize;
                while begin < self.particles.len() {
                    let gid = match count {
                        Some(c) => self.particles[begin].seq / c as u64,
                        None => 0,
                    };
                    let mut end = begin + 1;
                    while end < self.particles.len() {
                        let g = match count {
                            Some(c) => self.particles[end].seq / c as u64,
                            None => 0,
                        };
                        if g != gid {
                            break;
                        }
                        end += 1;
                    }
                    let n = end - begin;
                    if n >= 2 {
                        // `sequence_offset`：最新那颗在"发射周期"里的相位（早期实现同段代码）。
                        let newest_age = self.particles[end - 1].age;
                        let before_age = self.particles[end - 2].age;
                        let period = before_age - newest_age;
                        let seq_off = if period > 1e-6 {
                            -(newest_age / period).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        let trail_len = (n - 1) as f32;
                        for i in begin..end - 1 {
                            let prev = if i == begin { begin } else { i - 1 };
                            let after = (i + 2).min(end - 1);
                            let (sp, sz, sc) = app[i];
                            let (ep, esz, ec) = app[i + 1];
                            self.push_rope_quad(
                                out,
                                sp,
                                ep,
                                app[prev].0,
                                app[after].0,
                                sz,
                                esz,
                                sc,
                                ec,
                                trail_len,
                                (i - begin) as f32 + seq_off,
                                false,
                                0.0,
                                0.0,
                            );
                        }
                    }
                    begin = end;
                }
            }
            RopeKind::RopeTrail => {
                let cap = cfg.segments as usize;
                let seg_max = cap as f32;
                let time_off = self.trail_time_offset;
                for (p, a) in self.particles.iter().zip(app.iter()) {
                    let (_, sz, col) = *a;
                    // 历史缺失（理论上 update 已建）⇒ 退化成"所有采样点都在当前位置"。
                    let fallback;
                    let hist = match self.trail_hist.get(&p.id) {
                        Some(h) => h,
                        None => {
                            fallback = TrailHist::new(cap, p.pos);
                            &fallback
                        }
                    };
                    let point = |k: usize| -> [f32; 3] {
                        if k == 0 {
                            a.0
                        } else {
                            self.rope_xform_pos(hist.at(hist.len.saturating_sub(k)))
                        }
                    };
                    let trail_len = hist.sample_count as f32;
                    for sample in 0..hist.len {
                        let previous = point(sample);
                        let current = point(sample + 1);
                        let start_control = point(sample.saturating_sub(1));
                        let end_control = point((sample + 2).min(hist.len));
                        self.push_rope_quad(
                            out,
                            previous,
                            current,
                            start_control,
                            end_control,
                            sz,
                            sz,
                            col,
                            col,
                            trail_len,
                            sample as f32,
                            true,
                            seg_max,
                            time_off,
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bubbles() -> ParticlePreset {
        serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","origin":"0 0 0","directions":"1 1 0","distancemin":0,"distancemax":16,"rate":5}],
            "initializer":[
                {"name":"lifetimerandom","min":2,"max":5},
                {"name":"sizerandom","min":90,"max":250},
                {"name":"colorrandom","min":"255 255 255","max":"255 255 255"}
            ],
            "operator":[{"name":"movement","gravity":"0 100 0","drag":0.2},{"name":"alphafade","fadeintime":0.5}],
            "renderer":[{"name":"sprite"}],
            "material":"materials/presets/bubbles2.json",
            "maxcount":32
        }"#,
        )
        .unwrap()
    }

    #[test]
    fn parses_preset_and_spawns_at_rate() {
        let mut ps = ParticleSystem::new(bubbles(), [2000.0, 1368.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
        // rate=5/s ⇒ 1 秒大约 5 个
        for _ in 0..30 {
            ps.update(1.0 / 30.0);
        }
        let n = ps.count();
        assert!((3..=7).contains(&n), "1 秒内应发射约 5 个，实际 {n}");
    }

    #[test]
    fn maxcount_caps_particles() {
        let mut ps = ParticleSystem::new(bubbles(), [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
        for _ in 0..600 {
            ps.update(1.0 / 30.0); // 20 秒
        }
        assert!(ps.count() <= 32, "maxcount=32 必须封顶，实际 {}", ps.count());
    }

    /// `instanceoverride.count` 是**粒子数量倍率**：既缩 maxcount，也乘发射率
    /// （早期实现 `LoadEmitter` 的 `newEm.rate *= modifiers.Count()`、WSR `newEm.rate *= count`）。
    /// 旧行为（只缩 maxcount）可用 `WE_PARTICLE_COUNT_RATE=0` 复现。
    #[test]
    fn instance_override_count_scales_emission_rate() {
        let preset = || {
            serde_json::from_str::<ParticlePreset>(
                r#"{
                "emitter":[{"name":"sphererandom","directions":"1 1 0",
                            "distancemin":0,"distancemax":1,"rate":120}],
                "initializer":[{"name":"lifetimerandom","min":9,"max":9},
                               {"name":"sizerandom","min":10,"max":10}],
                "renderer":[{"name":"sprite"}],
                "maxcount":100
            }"#,
            )
            .unwrap()
        };
        let ov: InstanceOverride = serde_json::from_str(r#"{"count":0.5}"#).unwrap();
        let mut ps = ParticleSystem::new(preset(), [0.0; 3], [1.0, 1.0], &ov, 1);
        ps.update(1.0 / 30.0);
        assert_eq!(ps.particles.len(), 2, "120/s × 0.5 = 60/s ⇒ 1/30 s 内 2 颗");

        // A/B：关掉 count→rate 后应回到 4 颗（120/s × 1/30）。
        let mut old = ParticleSystem::new(preset(), [0.0; 3], [1.0, 1.0], &ov, 1);
        old.count_rate = false;
        old.update(1.0 / 30.0);
        assert_eq!(old.particles.len(), 4, "旧口径：count 只缩 maxcount");
    }

    #[test]
    fn instance_override_scales_rate_and_size() {        let ov: InstanceOverride =
            serde_json::from_str(r#"{"alpha":0.8,"rate":0.21,"size":0.5,"colorn":"0.5 0.5 0.5"}"#)
                .unwrap();
        let mut ps = ParticleSystem::new(
            bubbles(),
            [0.0, 0.0, 0.0],
            [1.0, 1.0],
            &ov,
            1,
        );
        for _ in 0..60 {
            ps.update(1.0 / 30.0);
        }
        // rate 5 * 0.21 ≈ 1.05/s ⇒ 2 秒约 2 个
        let n = ps.count();
        assert!((1..=4).contains(&n), "override 后速率应明显变慢，实际 {n}");
        let mut verts = Vec::new();
        ps.build(&mut verts);
        if !verts.is_empty() {
            // colorrandom 是白的（0..255 归一化后 = 1.0），实例覆盖 colorn 0.5 灰色
            // ⇒ 出生色应为 0.5（颜色在 17 浮点布局的下标 13..16）。
            assert!((verts[0][13] - 0.5).abs() < 0.02, "实例颜色覆盖没生效：{:?}", verts[0]);
        }
    }

    /// `instanceoverride.colorn`/`color` 是**替换**，不是乘子：暖色 colorrandom 必须被
    /// 场景覆盖色盖掉。依据 早期实现 `ApplyColorOverride`（`InitColor` 直接写值）与
    /// wallpaper-scene-renderer；Ice 的光束 colorrandom 是暖黄、场景 colorn 0.753 灰，
    /// Windows 里是中性白 —— 旧“乘子”口径会渲染成黄色（用户报的窗口黄光）。
    #[test]
    fn instance_override_color_replaces_colorrandom() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","origin":"0 0 0","directions":"1 1 0","distancemin":0,"distancemax":1,"rate":600}],
            "initializer":[{"name":"lifetimerandom","min":8,"max":8},
                           {"name":"sizerandom","min":10,"max":10},
                           {"name":"colorrandom","min":"255 128 0","max":"255 128 0"}],
            "renderer":[{"name":"sprite"}],"maxcount":4
        }"#,
        )
        .unwrap();
        let mk = |json: &str| {
            let ov: InstanceOverride = serde_json::from_str(json).unwrap();
            let mut ps = ParticleSystem::new(preset.clone(), [0.0, 0.0, 0.0], [1.0, 1.0], &ov, 1);
            ps.update(1.0 / 30.0);
            let mut v = Vec::new();
            ps.build(&mut v);
            [v[0][13], v[0][14], v[0][15]]
        };
        let c = mk(r#"{"colorn":"0.753 0.753 0.753"}"#);
        assert!((c[0] - 0.753).abs() < 1e-3 && (c[1] - 0.753).abs() < 1e-3, "colorn 必须是替换值，实际 {c:?}");
        // `color` 是 0..255 写法，且优先于 `colorn`（早期实现 if/else）。
        let c255 = mk(r#"{"color":"64 128 255","colorn":"0.1 0.2 0.3"}"#);
        assert!((c255[0] - 64.0 / 255.0).abs() < 1e-3, "color 应 ÷255 且优先，实际 {c255:?}");
        assert!((c255[2] - 1.0).abs() < 1e-3, "color 蓝通道应为 1.0，实际 {c255:?}");
        // 无覆盖 ⇒ 保留 colorrandom 的暖色。
        let raw = mk("{}");
        assert!((raw[0] - 1.0).abs() < 1e-3 && (raw[1] - 128.0 / 255.0).abs() < 1e-3, "无覆盖应保留 colorrandom，实际 {raw:?}");
    }

    /// `instanceoverride.colorn` 必须盖过 `colorchange`：SteamLogoShattered 的 Torch
    /// 作者写了橙→红 `colorchange`，对象又覆盖 `colorn 0.753` 灰；官方引擎参考渲染中是白的。
    /// 旧顺序（覆盖只在出生时应用）会得到红色火焰。
    #[test]
    fn instance_color_override_wins_over_colorchange() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","origin":"0 0 0","directions":"1 1 0","distancemin":0,"distancemax":1,"rate":600}],
            "initializer":[{"name":"lifetimerandom","min":8,"max":8},
                           {"name":"sizerandom","min":10,"max":10}],
            "operator":[{"name":"colorchange","starttime":0,"endtime":1,
                         "startvalue":"1 0.749 0","endvalue":"1 0 0"}],
            "renderer":[{"name":"sprite"}],"maxcount":4
        }"#,
        )
        .unwrap();
        let ov: InstanceOverride = serde_json::from_str(r#"{"colorn":"0.753 0.753 0.753"}"#).unwrap();
        let mut ps = ParticleSystem::new(preset, [0.0, 0.0, 0.0], [1.0, 1.0], &ov, 1);
        ps.update(1.0 / 30.0);
        let mut v = Vec::new();
        ps.build(&mut v);
        assert!(!v.is_empty());
        let c = [v[0][13], v[0][14], v[0][15]];
        assert!(
            (c[0] - 0.753).abs() < 1e-3
                && (c[1] - 0.753).abs() < 1e-3
                && (c[2] - 0.753).abs() < 1e-3,
            "colorn 应最终覆盖 colorchange，实际 {c:?}"
        );
    }

    /// Gaze（1195626192）的回归：Ember/Glow 的颜色只写在 `colorrandom` 里，
    /// 对象/preset/材质都没写 color。默认 Chain 必须保留 colorrandom，不能回落成白；
    /// 只有上层显式写了 tint 时才乘上去。
    #[test]
    fn colorrandom_survives_default_chain_and_is_tinted() {
        let mk = || -> ParticlePreset {
            serde_json::from_str(
                r#"{
                "emitter":[{"name":"sphererandom","origin":"0 0 0","directions":"1 1 0","distancemin":0,"distancemax":16,"rate":100}],
                "initializer":[
                    {"name":"lifetimerandom","min":2,"max":5},
                    {"name":"sizerandom","min":10,"max":10},
                    {"name":"colorrandom","min":"251 124 23","max":"251 124 23"}
                ],
                "operator":[{"name":"movement"}],
                "renderer":[{"name":"sprite"}],
                "material":"materials/presets/ember_small.json",
                "maxcount":8
            }"#,
            )
            .unwrap()
        };
        let mut ps = ParticleSystem::new(
            mk(),
            [0.0, 0.0, 0.0],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        );
        for _ in 0..10 {
            ps.update(1.0 / 30.0);
        }
        let mut verts = Vec::new();
        ps.build(&mut verts);
        assert!(!verts.is_empty(), "应至少发射一个粒子");
        // 顶点布局颜色在 13..16；colorrandom 251/255 ≈ 0.984
        assert!(
            (verts[0][13] - 251.0 / 255.0).abs() < 0.02,
            "默认 Chain 把 colorrandom 丢了：{:?}",
            verts[0]
        );
        assert!(
            (verts[0][14] - 124.0 / 255.0).abs() < 0.02,
            "绿色分量也不对：{:?}",
            verts[0]
        );

        // 显式 tint（0.5,0.5,0.5）⇒ 新建系统（只含新粒子）在 colorrandom 上乘 0.5
        let mut ps = ParticleSystem::new(
            mk(),
            [0.0, 0.0, 0.0],
            [1.0, 1.0],
            &InstanceOverride::default(),
            2,
        );
        ps.set_base_color([0.5, 0.5, 0.5], true);
        for _ in 0..10 {
            ps.update(1.0 / 30.0);
        }
        let mut verts = Vec::new();
        ps.build(&mut verts);
        assert!(!verts.is_empty());
        assert!(
            (verts[0][13] - 251.0 / 255.0 * 0.5).abs() < 0.02,
            "显式 tint 没有乘上：{:?}",
            verts[0]
        );
    }

    #[test]
    fn build_emits_six_vertices_per_particle_with_uv_in_unit_range() {
        let mut ps = ParticleSystem::new(bubbles(), [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 8);
        for _ in 0..90 {
            ps.update(1.0 / 30.0);
        }
        let mut verts = Vec::new();
        ps.build(&mut verts);
        assert_eq!(verts.len() % 6, 0);
        assert!(verts.len() > 0);
        for v in &verts {
            assert_eq!(v.len(), 17, "顶点必须是 17 个 f32");
            assert!(v[3] >= 0.0 && v[3] <= 1.0, "角 x 越界 {:?}", v);
            assert!(v[4] >= 0.0 && v[4] <= 1.0, "角 y 越界 {:?}", v);
            assert!(v[6] > 0.0, "尺寸必须为正（shader 用它撑开四边形）{:?}", v);
            assert!(v[12] >= 0.0 && v[12] <= 1.0, "寿命进度要在 0..1 {:?}", v);
        }
    }

    #[test]
    fn gravity_pulls_particles_down() {
        let mut ps = ParticleSystem::new(bubbles(), [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
        // rate=5/s ⇒ 得先跑够时间才有粒子
        for _ in 0..15 {
            ps.update(1.0 / 30.0);
        }
        assert!(!ps.particles.is_empty(), "半秒后应该有粒子了");
        let y0 = ps.particles[0].pos[1];
        for _ in 0..30 {
            ps.update(1.0 / 30.0);
        }
        let p = &ps.particles[0];
        // 初速为 0（无 velocityrandom）⇒ 只受重力，y 应该往下（场景 y 向下为正）
        let dy = p.pos[1] - y0;
        assert!(dy > 0.0, "重力 100 应该把粒子往下拉，实际 dy={dy}");
    }

    /// 用 **min=max** 去掉随机性来钉住量纲：`sizerandom` 的值喂 shader 前要 ÷2（参照实现语义），
    /// override 是**乘数**。预设 sizerandom=100、override size=2 ⇒ 屏幕全宽 = 100×2÷2 = 100。
    #[test]
    fn sizerandom_is_halved_and_override_is_multiplier() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","origin":"0 0 0","directions":"1 1 0","distancemin":0,"distancemax":1,"rate":100}],
            "initializer":[{"name":"lifetimerandom","min":5,"max":5},{"name":"sizerandom","min":100,"max":100}],
            "renderer":[{"name":"sprite"}],
            "maxcount":4
        }"#,
        )
        .unwrap();
        let ov: InstanceOverride = serde_json::from_str(r#"{"size":2.0}"#).unwrap();
        let mut ps = ParticleSystem::new(preset.clone(), [0.0, 0.0, 0.0], [1.0, 1.0], &ov, 1);
        for _ in 0..10 {
            ps.update(1.0 / 30.0);
        }
        let mut verts = Vec::new();
        ps.build(&mut verts);
        assert!(!verts.is_empty());
        // 顶点 idx 6 = shader 用的 size（屏幕全宽，场景单位）
        assert!((verts[0][6] - 100.0).abs() < 0.01, "全宽应=100（100×2÷2），实际 {}", verts[0][6]);
        // 旧语义（不 ÷2）回得到 200，A/B 开关必须真的起作用（要在出生前设，size 是出生时定的）
        let mut ps2 = ParticleSystem::new(preset, [0.0, 0.0, 0.0], [1.0, 1.0], &ov, 1);
        ps2.set_half_size(false);
        for _ in 0..10 {
            ps2.update(1.0 / 30.0);
        }
        let mut verts2 = Vec::new();
        ps2.build(&mut verts2);
        assert!((verts2[0][6] - 200.0).abs() < 0.01, "LEGACY 全宽应=200，实际 {}", verts2[0][6]);
    }

    /// 对象自带 `angles` 时，**发射点偏移**必须跟着旋转：给 M3 = Rz(90°)·I，emitter 局部偏移
    /// (100,0,0) 应旋到 y 方向 ⇒ 世界 pos.y = origin.y − 100（粒子空间 y 与图层相反，取负）。
    #[test]
    fn emitter_offset_follows_object_rotation() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","origin":"100 0 0","directions":"1 1 1","distancemin":0,"distancemax":0,"rate":100}],
            "initializer":[{"name":"lifetimerandom","min":5,"max":5},{"name":"sizerandom","min":10,"max":10}],
            "renderer":[{"name":"sprite"}],
            "maxcount":2
        }"#,
        )
        .unwrap();
        let origin = [1000.0f32, 500.0, 0.0];
        let mut ps = ParticleSystem::new(preset, origin, [1.0, 1.0], &InstanceOverride::default(), 1);
        // 列主序 M[r][c]：(c*4+r) → 行主序 [r*3+c]
        // Rz(90°) = [[0,-1,0],[1,0,0],[0,0,1]]
        ps.set_emit_xform([0.0, -1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
        for _ in 0..5 {
            ps.update(1.0 / 30.0);
        }
        assert!(!ps.particles.is_empty());
        let p = ps.particles[0];
        assert!((p.pos[0] - origin[0]).abs() < 0.01, "x 不该有偏移：{}", p.pos[0]);
        assert!((p.pos[1] - (origin[1] - 100.0)).abs() < 0.01, "y 应=origin.y−100（旋转生效），实际 {}", p.pos[1]);
        // 关掉 xform（旧行为）：偏移只乘 scale ⇒ y 偏移 = +100
        let preset2: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","origin":"100 0 0","directions":"1 1 1","distancemin":0,"distancemax":0,"rate":100}],
            "initializer":[{"name":"lifetimerandom","min":5,"max":5},{"name":"sizerandom","min":10,"max":10}],
            "renderer":[{"name":"sprite"}],
            "maxcount":2
        }"#,
        )
        .unwrap();
        let mut ps2 = ParticleSystem::new(preset2, origin, [1.0, 1.0], &InstanceOverride::default(), 1);
        for _ in 0..5 {
            ps2.update(1.0 / 30.0);
        }
        // 旧行为：偏移只乘 scale（不旋转）⇒ (100,0,0)*scale=(100,0,0) ⇒ x 偏 +100、y 不变
        assert!((ps2.particles[0].pos[0] - (origin[0] + 100.0)).abs() < 0.01, "旧行为 x 应 +100");
        assert!((ps2.particles[0].pos[1] - origin[1]).abs() < 0.01, "旧行为 y 不该动");
    }

    /// `instanceoverride` 里的**绑定对象**（`{"user":…,"value":…}`）不能把整条覆盖打掉。
    /// 出处：早期实现 `ParticleInstanceoverride` 对 alpha/count/lifetime/rate/speed/size/colorn
    /// **逐个**支持 `{"user":…}` 绑定（`ParticleObject.cppm:162-196`）。
    /// 实测背景：`2080534540` 的雨 `count` 写成 `{"user":"_6","value":0.95}`，旧实现因为这个
    /// 字段类型不对 ⇒ **整条 override 丢光** ⇒ 作者给的 `size 0.68 / speed 0.78` 全部失效
    /// （屏幕上量到尺寸正好是"没乘 0.68"的 p50 600 / p90 760，速度正好是"没乘 0.78"的 ~4200 单位/秒）。
    #[test]
    fn instance_override_survives_bound_object_fields() {
        let ov: InstanceOverride = serde_json::from_str(
            r#"{"count":{"user":"_6","value":0.95},"id":200,"lifetime":0.86,"rate":0.58,
                "size":0.68,"speed":0.78,
                "colorn":{"user":"schemecolor","value":"0.5 0.25 1"}}"#,
        )
        .unwrap();
        assert_eq!(ov.count, Some(0.95), "绑定对象里的 value 要取出来");
        assert_eq!(ov.lifetime, Some(0.86));
        assert_eq!(ov.rate, Some(0.58));
        assert_eq!(ov.size, Some(0.68));
        assert_eq!(ov.speed, Some(0.78));
        assert_eq!(ov.colorn.as_deref(), Some("0.5 0.25 1"), "colorn 也可能是绑定对象");
    }

    /// 绑定对象修好之后，`size`/`speed`/`count` 的**乘数**语义必须逐项成立
    /// （min=max 去掉随机性）：`sizerandom 1000 × 0.68 ÷ 2 = 340`、`velocity -1000 × 0.78`、
    /// `maxcount 4 × 0.95 = 3.8 → 3`。
    #[test]
    fn bound_override_still_multiplies_size_speed_and_count() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","origin":"0 0 0","directions":"1 1 0","distancemin":0,"distancemax":1,"rate":600}],
            "initializer":[{"name":"lifetimerandom","min":5,"max":5},{"name":"sizerandom","min":1000,"max":1000},
                           {"name":"velocityrandom","min":"0 -1000 0","max":"0 -1000 0"}],
            "renderer":[{"name":"sprite"}],
            "maxcount":4
        }"#,
        )
        .unwrap();
        let ov: InstanceOverride = serde_json::from_str(
            r#"{"count":{"user":"_6","value":0.95},"lifetime":0.86,"rate":0.58,"size":0.68,"speed":0.78}"#,
        )
        .unwrap();
        let mut ps = ParticleSystem::new(preset, [0.0, 0.0, 0.0], [1.0, 1.0], &ov, 1);
        for _ in 0..10 {
            ps.update(1.0 / 30.0);
        }
        assert!(!ps.particles.is_empty());
        let p = ps.particles[0];
        assert!((p.size - 340.0).abs() < 0.01, "尺寸应 = 1000×0.68÷2 = 340，实际 {}", p.size);
        assert!((p.vel[1] + 780.0).abs() < 0.01, "速度应 = −1000×0.78，实际 {}", p.vel[1]);
        assert_eq!(ps.capacity(), 3, "count override 0.95 应生效（4×0.95=3.8→3）");
    }

    /// `instanceoverride.speed` 是**整台粒子的速度倍率**：初速（上一测试）、
    /// **重力加速度**和**角速度初值**都要乘（linux-WE `CParticle.cpp:1040`
    /// `p.velocity += gravity * dt * speed`；`createAngularVelocityRandomInitializer`
    /// 同样乘 `speedOverride`）。旧实现只乘初速 ⇒ 有 speed override 的层
    /// （Ash=5、Torch=2.99）落灰/火星轨迹全错。
    #[test]
    fn instance_speed_scales_gravity_and_angular_velocity() {
        let mk = |speed: f32| {
            let preset: ParticlePreset = serde_json::from_str(
                r#"{
                "emitter":[{"name":"sphererandom","directions":"1 1 0","distancemax":0,"rate":600}],
                "initializer":[{"name":"lifetimerandom","min":10,"max":10},
                               {"name":"sizerandom","min":10,"max":10},
                               {"name":"angularvelocityrandom"}],
                "operator":[{"name":"movement","gravity":"0 100 0"}],
                "renderer":[{"name":"sprite"}],"maxcount":1
            }"#,
            )
            .unwrap();
            let ov: InstanceOverride =
                serde_json::from_str(&format!(r#"{{"speed":{speed}}}"#)).unwrap();
            let mut ps = ParticleSystem::new(preset, [0.0, 0.0, 0.0], [1.0, 1.0], &ov, 1);
            ps.update(1.0 / 30.0);
            assert_eq!(ps.particles.len(), 1);
            let p = &ps.particles[0];
            (p.vel[1], p.ang_vel[2])
        };
        let (v1, a1) = mk(1.0);
        let (v2, a2) = mk(2.0);
        assert!((v1 - 100.0 / 30.0).abs() < 1e-4, "基准重力速度 {v1}");
        assert!((v2 - 2.0 * v1).abs() < 1e-4, "重力应乘 speed 倍率：{v1} vs {v2}");
        assert!(a1.abs() > 1e-3, "要有非零角速度样本");
        assert!((a2 - 2.0 * a1).abs() < 1e-4, "角速度应乘 speed 倍率：{a1} vs {a2}");
    }

    /// `sphererandom` 的 2D 默认口径（linux-WE `CParticle.cpp:578-594`）：
    /// 均匀圆盘 × `directions` 逐轴掩膜。`"1 0.1 0"` ⇒ x 半径 64、y 半径 6.4 的椭圆。
    /// 旧实现归一化后把 0.1 的 y 轴放大回 ~1 ⇒ 火星/叶片的出生带变成整圆。
    #[test]
    fn sphere_emitter_2d_honors_axis_directions() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","directions":"1 0.1 0",
                        "distancemin":0,"distancemax":64,"rate":600}],
            "initializer":[{"name":"lifetimerandom","min":10,"max":10},
                           {"name":"sizerandom","min":10,"max":10}],
            "renderer":[{"name":"sprite"}],"maxcount":64
        }"#,
        )
        .unwrap();
        let mut ps = ParticleSystem::new(
            preset,
            [1000.0, 1000.0, 0.0],
            [1.0, 1.0],
            &InstanceOverride::default(),
            8,
        );
        for _ in 0..30 {
            ps.update(1.0 / 30.0);
        }
        assert!(ps.particles.len() > 20, "样本太少：{}", ps.particles.len());
        let (mut xmin, mut xmax, mut ymin, mut ymax) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        for p in &ps.particles {
            let (dx, dy) = (p.birth_pos[0] - 1000.0, p.birth_pos[1] - 1000.0);
            assert!(dx.abs() <= 64.01, "x 越界 {dx}");
            assert!(dy.abs() <= 6.401, "y 应被 directions 压到 ±6.4，实际 {dy}");
            xmin = xmin.min(dx);
            xmax = xmax.max(dx);
            ymin = ymin.min(dy);
            ymax = ymax.max(dy);
        }
        assert!(xmax - xmin > 40.0, "x 方向应铺开：{xmin}..{xmax}");
        assert!(ymax - ymin < 13.0, "y 方向应是窄带：{ymin}..{ymax}");
    }

    /// 只有 `"randomframe"` 是 RANDOMONE；`"sequence"`、`null`/缺失、以及任何未知
    /// 字符串都落进 SEQUENCE。这直接决定 `SPRITESHEETBLEND` 是否开启
    /// （fog1/bubbles2 的 `animationmode` 都是 null）。
    #[test]
    fn animation_mode_null_or_unknown_counts_as_sequence() {
        let mk = |anim: &str| {
            serde_json::from_str::<ParticlePreset>(&format!(
                r#"{{"emitter":[],"animationmode":{anim}}}"#
            ))
            .unwrap()
        };
        for p in [mk("null"), mk("\"sequence\""), mk("\"whatever\""), mk("\"SEQUENCE\"")] {
            assert!(p.sequence_frame(), "应视作 SEQUENCE：animationmode={:?}", p.animationmode);
            assert!(!p.random_frame());
        }
        let r = mk("\"randomframe\"");
        assert!(r.random_frame());
        assert!(!r.sequence_frame(), "randomframe 不是 SEQUENCE");
    }

    /// 精灵表选帧的两条语义（WE 官方顶点 shader `ComputeSpriteFrame` 用 `a_TexCoordVec4C1.w`）：
///
    /// * `animationmode:"randomframe"` ⇒ 每颗粒子**钉在一帧**（早期实现 `RANDOMONE` 分支写 `value.random`）；
///
    /// * 其余 ⇒ `frac(寿命比例 × sequencemultiplier)`（早期实现 `SEQUENCE` 分支 / linux-WE `animSpeed`）。
    #[test]
    fn sprite_frame_is_frozen_for_randomframe_and_scales_for_sequence() {
        let mk = |anim: &str, seq: &str| {
            serde_json::from_str::<ParticlePreset>(&format!(
                r#"{{
                "emitter":[{{"name":"sphererandom","origin":"0 0 0","directions":"1 1 0","distancemin":0,"distancemax":1,"rate":600}}],
                "initializer":[{{"name":"lifetimerandom","min":10,"max":10}},{{"name":"sizerandom","min":10,"max":10}}],
                "renderer":[{{"name":"sprite"}}],"maxcount":12,
                "animationmode":{anim},"sequencemultiplier":{seq}}}"#
            ))
            .unwrap()
        };
        // randomframe：帧值 == 该粒子出生时抽的固定随机数（与年龄无关）
        let mut ps = ParticleSystem::new(mk("\"randomframe\"", "null"), [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 4);
        for _ in 0..90 {
            ps.update(1.0 / 30.0);
        }
        assert!(ps.particles.len() >= 4, "要有足够粒子做统计");
        let mut bins = std::collections::BTreeSet::new();
        for p in ps.particles.clone() {
            assert!((ps.frame_value(&p) - p.rand).abs() < 1e-6, "randomframe 必须写每粒子的固定随机数");
            assert!((0.0..1.0).contains(&p.rand));
            bins.insert((p.rand * 4.0) as i32);
        }
        assert!(bins.len() >= 2, "4 帧精灵表上应当落在不同的帧上：{bins:?}");
        // sequence（未声明 animationmode）+ sequencemultiplier=2 ⇒ 帧值 = frac(age/life × 2)，随时间推进
        // （把 duration 设成寿命 ⇒ loop 的 period = life，与旧的寿命口径同值，专门验 mult）
        let mut qs = ParticleSystem::new(mk("null", "2"), [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 4);
        for _ in 0..3 {
            qs.update(1.0 / 30.0);
        }
        let life0 = qs.particles[0].life;
        qs.set_frame_duration(life0);
        // 这条验的是「duration = 寿命」时的 mult 语义 ⇒ 显式 1.0（默认档是 0.5）
        qs.set_frame_speed(1.0);
        let p0 = qs.particles[0];
        let want = (p0.age / p0.life * 2.0).fract();
        assert!((qs.frame_value(&p0) - want).abs() < 1e-6, "sequence 的帧值 = frac(age/life×mult)");
        for _ in 0..30 {
            qs.update(1.0 / 30.0);
        }
        let p1 = qs.particles[0];
        assert!(qs.frame_value(&p1) > qs.frame_value(&p0), "寿命内帧值必须前进");
    }

    /// ★ `WE_PARTICLE_FRAME_MODE`：默认 **legacy**（WE 官方 `SEQUENCE` 口径，按寿命比例）；
    /// `loop`（A/B）按**素材一圈的秒数**推进 `frac(age × seq_mult / duration)`，与寿命无关。
    #[test]
    fn frame_mode_loop_uses_duration_and_legacy_uses_lifetime() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","origin":"0 0 0","directions":"1 1 0","distancemin":0,"distancemax":1,"rate":600}],
            "initializer":[{"name":"lifetimerandom","min":10,"max":10},{"name":"sizerandom","min":10,"max":10}],
            "renderer":[{"name":"sprite"}],"maxcount":8
        }"#,
        )
        .unwrap();
        let mut ps = ParticleSystem::new(preset, [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 8);
        ps.frame_mode = FrameMode::Loop; // 本测试验 loop 口径（默认是 legacy）
        ps.set_frame_duration(2.0);
        ps.set_frame_speed(1.0); // 本测试验 `=1` 的上轮口径（1× duration）
        for _ in 0..90 {
            ps.update(1.0 / 30.0);
        }
        assert!(!ps.particles.is_empty());
        for p in &ps.particles {
            let want = (p.age * 1.0 / 2.0).fract();
            assert!(
                (ps.frame_value(p) - want).abs() < 1e-4,
                "loop ⇒ frame_value 应 = frac(age/duration)，age={} 实际 {} 期望 {}",
                p.age,
                ps.frame_value(p),
                want
            );
        }
        // legacy：同样的粒子，帧值回到 age/life
        ps.frame_mode = FrameMode::Legacy;
        for p in &ps.particles {
            let want = (p.age / p.life).fract();
            assert!(
                (ps.frame_value(p) - want).abs() < 1e-4,
                "legacy ⇒ frame_value 应 = frac(age/life)"
            );
        }
    }

    /// ★ `WE_PARTICLE_FRAME_SPEED`：默认 `1.0` ⇒ 一圈 = `duration` 的素材时长。
    /// fog1 的 64 帧 / duration 1 s 应 **1 s 走完一圈**（60 fps 下每帧 +1.07 帧）；
    /// `=0.25` 是上一轮的 4 s 慢放；`=0` 退回 `age/life`。
    /// 另验**没有 duration 的精灵表**按 `帧数 / 30` 兜底（不再拉长到粒子寿命）。
    #[test]
    fn frame_speed_default_is_material_duration_and_missing_duration_falls_back_to_30fps() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","origin":"0 0 0","directions":"1 1 0","distancemin":0,"distancemax":1,"rate":600}],
            "initializer":[{"name":"lifetimerandom","min":10,"max":10},{"name":"sizerandom","min":10,"max":10}],
            "renderer":[{"name":"sprite"}],"maxcount":4
        }"#,
        )
        .unwrap();
        let mut ps = ParticleSystem::new(preset, [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 64);
        ps.frame_mode = FrameMode::Loop; // 本测试验 loop 口径（默认是 legacy）
        ps.set_frame_duration(1.0);
        ps.set_frame_speed(1.0); // loop 口径的新默认档
        for _ in 0..10 {
            ps.update(1.0 / 30.0);
        }
        assert!(!ps.particles.is_empty());
        let p = ps.particles[0];
        let want = (p.age / 1.0).fract();
        assert!(
            (ps.frame_value(&p) - want).abs() < 1e-4,
            "speed=1 ⇒ period = duration = 1 s，实际 {} 期望 {}",
            ps.frame_value(&p),
            want
        );
        // 1/16 s 应前进 4 帧（64 帧一圈 / 1 s）
        let f0 = (ps.frame_value(&p) * 64.0).floor();
        let mut q = p;
        q.age = p.age + 1.0 / 16.0;
        let f1 = (ps.frame_value(&q) * 64.0).floor();
        assert_eq!((f1 - f0).rem_euclid(64.0), 4.0, "1/16 s 必须前进 4 帧");
        // 上一轮的 0.25 慢放仍可复现：0.25 s 也是 4 帧，但一圈 4 s
        ps.set_frame_speed(0.25);
        let want_slow = (p.age / 4.0).fract();
        assert!((ps.frame_value(&p) - want_slow).abs() < 1e-4, "speed=0.25 ⇒ 4 s 一圈");
        // `=0` ⇒ legacy（age/life），即使 frame_mode 仍是 loop
        ps.set_frame_speed(0.0);
        let want_legacy = (p.age / p.life).fract();
        assert!((ps.frame_value(&p) - want_legacy).abs() < 1e-4, "speed=0 必须退回 age/life");

        // duration 缺失 ⇒ 帧数/30 = 30 帧 1 s 一圈（不是 age/life）
        let mut ns = ParticleSystem::new(
            serde_json::from_str(
                r#"{
                "emitter":[{"name":"sphererandom","origin":"0 0 0","directions":"1 1 0","distancemin":0,"distancemax":1,"rate":600}],
                "initializer":[{"name":"lifetimerandom","min":10,"max":10},{"name":"sizerandom","min":10,"max":10}],
                "renderer":[{"name":"sprite"}],"maxcount":4
            }"#,
            )
            .unwrap(),
            [0.0, 0.0, 0.0],
            [1.0, 1.0],
            &InstanceOverride::default(),
            30,
        );
        ns.frame_mode = FrameMode::Loop;
        ns.set_frame_speed(1.0);
        for _ in 0..5 {
            ns.update(1.0 / 30.0);
        }
        let np = ns.particles[0];
        let want_fallback = (np.age / 1.0).fract(); // 30 帧 / 30 fps = 1 s
        assert!(
            (ns.frame_value(&np) - want_fallback).abs() < 1e-4,
            "无 duration ⇒ 30 帧按 1 s 一圈，实际 {} 期望 {}",
            ns.frame_value(&np),
            want_fallback
        );
    }

    /// loop 口径（A/B）的默认播放倍率：`WE_PARTICLE_FRAME_SPEED = 0.5` ⇒ 64 帧的
    /// fog1 一圈 **2 s = 32 帧/秒**；`legacy` 默认口径下这个倍率不参与。
    #[test]
    fn frame_speed_default_is_half_speed_two_second_loop() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","origin":"0 0 0","directions":"1 1 0","distancemin":0,"distancemax":1,"rate":600}],
            "initializer":[{"name":"lifetimerandom","min":10,"max":10},{"name":"sizerandom","min":10,"max":10}],
            "renderer":[{"name":"sprite"}],"maxcount":4
        }"#,
        )
        .unwrap();
        let mut ps = ParticleSystem::new(preset, [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 64);
        ps.frame_mode = FrameMode::Loop; // 本测试验 loop 口径（默认是 legacy）
        ps.set_frame_duration(1.0);
        // 不调 set_frame_speed ⇒ 用默认档
        for _ in 0..10 {
            ps.update(1.0 / 30.0);
        }
        assert_eq!(ps.frame_speed, 0.5, "默认必须是 0.5（2 s 一圈）");
        let p = ps.particles[0];
        let want = (p.age / 2.0).fract();
        assert!(
            (ps.frame_value(&p) - want).abs() < 1e-4,
            "默认 ⇒ period = 2 s，实际 {} 期望 {}",
            ps.frame_value(&p),
            want
        );
        let f0 = (ps.frame_value(&p) * 64.0).floor();
        let mut q = p;
        q.age = p.age + 1.0 / 16.0;
        let f1 = (ps.frame_value(&q) * 64.0).floor();
        assert_eq!((f1 - f0).rem_euclid(64.0), 2.0, "1/16 s 必须前进 2 帧");
        let per_frame: f32 = (64.0 * 0.5) / 60.0;
        assert!(
            (1.0 / per_frame).round() == 2.0,
            "60 fps 下同帧重复应约 2 次，实际 {:.3}",
            1.0 / per_frame
        );
    }

    /// ★ 方向空间：`set_dir_xform` 的矩阵要作用在**中心与速度**上（`world_pv`）；
    /// 默认 `world` 口径下 Rz(90°) 把"向下"的初速转成"向右"。
    #[test]
    fn dir_xform_rotates_velocity_and_keeps_the_emitter_anchor() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","origin":"0 0 0","directions":"1 1 0","distancemin":0,"distancemax":1,"rate":600}],
            "initializer":[{"name":"lifetimerandom","min":5,"max":5},
                           {"name":"sizerandom","min":10,"max":10},
                           {"name":"velocityrandom","min":"0 -100 0","max":"0 -100 0"}],
            "renderer":[{"name":"sprite"}],"maxcount":4
        }"#,
        )
        .unwrap();
        let mut ps = ParticleSystem::new(preset, [10.0, 20.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
        ps.set_dir_xform([0.0, -1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
        for _ in 0..3 {
            ps.update(1.0 / 30.0);
        }
        let p = &ps.particles[0];
        let (_, vel) = ps.world_pv(p);
        assert!(vel[0].abs() > 50.0, "Rz(90°) 后速度应转到 ±x，实际 {vel:?}");
        assert!(vel[1].abs() < 1e-3, "Rz(90°) 后不应再有 y 速度，实际 {vel:?}");
        // 出生点 (0,0) 在原点，旋转后仍贴原点：pos − origin 的 x 分量由 dx 贡献
        let (pos, _) = ps.world_pv(p);
        assert!(pos[0] >= 10.0 - 1e-3, "绕发射器原点旋转，x 只会向右增加");
    }

    /// `turbulence`：Perlin curl noise 只沿 `mask` 推速度，且不能出 NaN/Inf。
    /// 公式照 早期实现 `TurbulenceOperator`（`speed * speedOverride * normalize(curlNoise((pos+(phase+timescale*t))·scale·2)) · mask · dt`）。
    #[test]
    fn turbulence_pushes_velocity_only_along_the_mask() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","origin":"0 0 0","directions":"1 1 0","distancemin":0,"distancemax":50,"rate":600}],
            "initializer":[{"name":"lifetimerandom","min":10,"max":10},{"name":"sizerandom","min":10,"max":10}],
            "operator":[{"name":"movement","gravity":"0 0 0"},
                        {"name":"turbulence","mask":"1 0 0","scale":0.002,"speedmin":100,"speedmax":150,"phasemax":5}],
            "renderer":[{"name":"sprite"}],"maxcount":8
        }"#,
        )
        .unwrap();
        let mut ps = ParticleSystem::new(preset, [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
        for _ in 0..60 {
            ps.update(1.0 / 30.0);
        }
        assert!(ps.particles.iter().all(|p| p.vel[1] == 0.0 && p.vel[2] == 0.0), "mask=1 0 0 ⇒ y/z 速度必须原样保持 0");
        assert!(ps.particles.iter().any(|p| p.vel[0].abs() > 1.0), "湍流应当真的推动 x 速度");
        assert!(
            ps.particles.iter().all(|p| p.vel.iter().all(|v| v.is_finite())),
            "噪声必须有限（不能 NaN/Inf）"
        );
        // 噪声本身：Perlin 取值范围约 [-1,1]，curl 不得为 NaN
        for i in 0..50 {
            let v = perlin_noise(i as f32 * 0.37, i as f32 * 0.11, 0.5);
            assert!(v.is_finite() && v.abs() <= 1.5, "perlin_noise 越界：{v}");
        }
        assert!(curl_noise([1.5, -2.25, 0.75]).iter().all(|v| v.is_finite()));
    }

    /// `oscillatealpha`：乘在 alphafade 之后的 alpha 上（`multiplier = mix(scalemin, scalemax, (cos(freq·age+phase)+1)/2)`）。
    /// 用 `scalemin == scalemax == 0.5` 把振荡钉成常数 ⇒ 顶点 alpha 必须正好是出生 alpha 的一半。
    #[test]
    fn oscillatealpha_multiplies_alpha_and_stays_in_scale_range() {
        let mk = |smin: &str, smax: &str| {
            serde_json::from_str::<ParticlePreset>(&format!(
                r#"{{
                "emitter":[{{"name":"sphererandom","origin":"0 0 0","directions":"1 1 0","distancemin":0,"distancemax":1,"rate":600}}],
                "initializer":[{{"name":"lifetimerandom","min":10,"max":10}},{{"name":"sizerandom","min":10,"max":10}},
                               {{"name":"alpharandom","min":0.8,"max":0.8}}],
                "operator":[{{"name":"oscillatealpha","frequencymin":5,"frequencymax":5,"scalemin":{smin},"scalemax":{smax}}}],
                "renderer":[{{"name":"sprite"}}],"maxcount":6}}"#
            ))
            .unwrap()
        };
        let mut ps = ParticleSystem::new(mk("0.5", "0.5"), [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
        for _ in 0..30 {
            ps.update(1.0 / 30.0);
        }
        let mut v = Vec::new();
        ps.build(&mut v);
        assert!(!v.is_empty());
        assert!((v[0][16] - 0.4).abs() < 0.01, "alpha 应 = 0.8×0.5 = 0.4，实际 {}", v[0][16]);
        // scalemin != scalemax ⇒ 随时间摆动（同一颗粒子在两个时刻的 alpha 不同）
        let mut qs = ParticleSystem::new(mk("0.2", "1.0"), [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
        for _ in 0..3 {
            qs.update(1.0 / 30.0);
        }
        let mut a1 = Vec::new();
        qs.build(&mut a1);
        for _ in 0..3 {
            qs.update(1.0 / 30.0);
        }
        let mut a2 = Vec::new();
        qs.build(&mut a2);
        assert!(!a1.is_empty() && !a2.is_empty());
        assert!((a1[0][16] - a2[0][16]).abs() > 1e-3, "alpha 应当随时间摆动：{} vs {}", a1[0][16], a2[0][16]);
        for a in [a1[0][16], a2[0][16]] {
            assert!((0.16..=0.8 + 1e-3).contains(&a), "alpha 必须落在 [0.8×0.2, 0.8×1.0] 内：{a}");
        }
    }

    /// `rotationrandom` + `angularmovement`：角速度积分成旋转，写进顶点；**没被驱动的轴必须原样是 0**
    /// 。
    #[test]
    fn angular_movement_integrates_rotation_and_leaves_other_axes_alone() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","origin":"0 0 0","directions":"1 1 0","distancemin":0,"distancemax":1,"rate":600}],
            "initializer":[{"name":"lifetimerandom","min":10,"max":10},{"name":"sizerandom","min":10,"max":10},
                           {"name":"angularvelocityrandom","min":"0 0 2","max":"0 0 2"},
                           {"name":"rotationrandom","min":"0 0 0","max":"0 0 0"}],
            "operator":[{"name":"angularmovement","force":"0 0 0"}],
            "renderer":[{"name":"sprite"}],"maxcount":4
        }"#,
        )
        .unwrap();
        let mut ps = ParticleSystem::new(preset, [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
        // 每 3 帧更新一次、记下"第一颗粒子的 rot.z ≈ 2×age"
        let mut checked = 0;
        for _ in 0..30 {
            ps.update(1.0 / 30.0);
            if let Some(p) = ps.particles.first() {
                assert!((p.rot[2] - 2.0 * p.age).abs() < 1e-3, "rot.z 应 = ω·age = 2×{}，实际 {}", p.age, p.rot[2]);
                assert_eq!((p.rot[0], p.rot[1]), (0.0, 0.0), "没被驱动的轴必须保持 0");
                assert_eq!((p.ang_vel[0], p.ang_vel[1]), (0.0, 0.0));
                // 顶点里：idx5 = 旋转 z、idx7/idx8 = 旋转 x/y
                let mut v = Vec::new();
                ps.build(&mut v);
                assert!((v[0][5] - p.rot[2]).abs() < 1e-6);
                assert_eq!((v[0][7], v[0][8]), (0.0, 0.0));
                checked += 1;
            }
        }
        assert!(checked > 5, "应当检查到足够多帧");
    }

    /// `spritetrail` 的默认值照 linux-WE `ObjectParser::parseParticleRenderer`
    /// （length 0.05 / maxlength 10 / minlength 0）；`sprite` 不是拖尾 ⇒ None。
    #[test]
    fn spritetrail_defaults_match_the_reference() {
        let t = |json: &str| {
            serde_json::from_str::<ParticlePreset>(json)
                .unwrap()
                .trail()
        };
        assert_eq!(
            t(r#"{"renderer":[{"name":"spritetrail","length":0.007}],"maxcount":1}"#),
            Some([0.007, 10.0, 0.0]),
            "缺 maxlength 时用 WE 默认 10"
        );
        assert_eq!(
            t(r#"{"renderer":[{"name":"spritetrail"}],"maxcount":1}"#),
            Some([0.05, 10.0, 0.0]),
            "缺 length 时用 WE 默认 0.05"
        );
        assert_eq!(t(r#"{"renderer":[{"name":"sprite"}],"maxcount":1}"#), None);
        assert_eq!(
            t(r#"{"renderer":[{"name":"spritetrail","length":0.008,"maxlength":20,"minlength":0.5}],"maxcount":1}"#),
            Some([0.008, 20.0, 0.5])
        );
    }

    /// 预设级 `starttime` = **首帧前预模拟**（WE 语义）：壁纸刚出现时粒子已经
    /// 是稳态分布，不是“等 starttime 秒后才开始发射”。
    /// 依据：早期实现 `ParticleSubSystem::Warmup`（先跑 `start_time/kFrameTime` 帧）、
    /// wallpaper-scene-renderer `ParticleSystem::PreSimulate`（首帧前把整棵子系统
    /// 推进 `MaxStartTime()` 秒）。`Light shafts 0`（starttime 10）旧实现要等 10 秒
    /// 才亮，与 Windows 首帧就有白色光柱不符。
    #[test]
    fn starttime_pre_simulates_before_the_first_frame() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","origin":"0 0 0","directions":"1 1 0","distancemin":0,"distancemax":1,"rate":600}],
            "initializer":[{"name":"lifetimerandom","min":10,"max":10},{"name":"sizerandom","min":10,"max":10}],
            "renderer":[{"name":"sprite"}],"maxcount":16,"starttime":1
        }"#,
        )
        .unwrap();
        let mut ps = ParticleSystem::new(preset, [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
        // 第一次 update 就会先预模拟 1 秒（30 步），所以这里立刻有粒子。
        ps.update(1.0 / 30.0);
        assert!(ps.count() > 0, "starttime>0 必须在首帧前已经完成预模拟");
        let oldest = ps.particles.iter().map(|p| p.age).fold(0.0f32, f32::max);
        assert!((oldest - 1.0).abs() < 0.08, "首帧时最老粒子应已活约 1 秒，实际 {oldest}");
        // 预模拟只做一次：再跑一帧不会重复加 1 秒。
        let before = ps.particles[0].age;
        ps.update(1.0 / 30.0);
        assert!((ps.particles[0].age - before - 1.0 / 30.0).abs() < 1e-4, "预模拟不能重复执行");
    }

    // ══════════════════════════════════════════════════════════════════════════════
    // 本次新增算子/初始化器的单测（依据/默认值写在每条上面；`*Cfg` 里有完整出处）
    // ══════════════════════════════════════════════════════════════════════════════

    /// `oscillatesize`：`multiplier = mix(scalemin, scalemax, (cos(freq×age+phase)+1)/2)`
    /// （早期实现 `OscillateScalarOperator` Target::Size / linux-WE `createOscillateSizeOperator`）。
    /// `scalemin == scalemax == 0.5` ⇒ 顶点 size 必须正好是出生 size 的一半（出生 size = 100÷2 = 50）。
    #[test]
    fn oscillatesize_multiplies_size_and_stays_in_scale_range() {
        let mk = |smin: &str, smax: &str| {
            serde_json::from_str::<ParticlePreset>(&format!(
                r#"{{
                "emitter":[{{"name":"sphererandom","origin":"0 0 0","directions":"1 1 0","distancemin":0,"distancemax":1,"rate":600}}],
                "initializer":[{{"name":"lifetimerandom","min":10,"max":10}},{{"name":"sizerandom","min":100,"max":100}}],
                "operator":[{{"name":"oscillatesize","frequencymin":5,"frequencymax":5,"scalemin":{smin},"scalemax":{smax}}}],
                "renderer":[{{"name":"sprite"}}],"maxcount":6}}"#
            ))
            .unwrap()
        };
        let mut ps = ParticleSystem::new(mk("0.5", "0.5"), [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
        for _ in 0..30 {
            ps.update(1.0 / 30.0);
        }
        let mut v = Vec::new();
        ps.build(&mut v);
        assert!(!v.is_empty());
        assert!((v[0][6] - 25.0).abs() < 0.01, "size 应 = 50×0.5 = 25，实际 {}", v[0][6]);
        // scalemin != scalemax ⇒ 同一颗粒子在不同时刻的 size 不同，且始终落在 [50×0.2, 50×1.0]
        let mut qs = ParticleSystem::new(mk("0.2", "1.0"), [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
        for _ in 0..3 {
            qs.update(1.0 / 30.0);
        }
        let mut a1 = Vec::new();
        qs.build(&mut a1);
        let first = qs.particles[0].size_freq;
        for _ in 0..3 {
            qs.update(1.0 / 30.0);
        }
        let mut a2 = Vec::new();
        qs.build(&mut a2);
        assert!((a1[0][6] - a2[0][6]).abs() > 1e-3, "size 应当随时间摆动：{} vs {}", a1[0][6], a2[0][6]);
        for s in [a1[0][6], a2[0][6]] {
            assert!((10.0 - 1e-3..=50.0 + 1e-3).contains(&s), "size 必须落在 [50×0.2, 50×1.0] 内：{s}");
        }
        // 每粒子频率来自 [frequencymin, frequencymax]（这里两者都是 5）
        assert!((first - 5.0).abs() < 1e-6);
    }

    /// `vortex`：绕轴 `axis` 的**切向**力（linux-WE `CParticleViewer` 的 `tangent = cross(axis, radial)`）。
    /// 轴为 +z、粒子在 xy 平面半径 100 ⇒ 角动量 `cross(radial, vel)·z` 必须全为正且速度真的涨起来。
    #[test]
    fn vortex_pushes_tangentially_around_the_axis() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","origin":"0 0 0","directions":"1 1 0","distancemin":100,"distancemax":100,"rate":600}],
            "initializer":[{"name":"lifetimerandom","min":100,"max":100},{"name":"sizerandom","min":10,"max":10}],
            "operator":[{"name":"vortex","controlpoint":0,"axis":"0 0 1","distanceinner":0,"distanceouter":200,"speedinner":100,"speedouter":100}],
            "renderer":[{"name":"sprite"}],"maxcount":8
        }"#,
        )
        .unwrap();
        let mut ps = ParticleSystem::new(preset, [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
        for _ in 0..30 {
            ps.update(1.0 / 30.0);
        }
        assert!(ps.particles.len() >= 4, "要有足够粒子做统计");
        for p in &ps.particles {
            let ang = p.pos[0] * p.vel[1] - p.pos[1] * p.vel[0];
            assert!(ang > 0.0, "角动量必须与 cross(axis, radial) 同号（正）: {ang} pos={:?} vel={:?}", p.pos, p.vel);
            assert!(p.vel.iter().all(|v| v.is_finite()), "涡旋不能产生 NaN/Inf");
        }
        assert!(ps.particles.iter().any(|p| (p.vel[0] * p.vel[0] + p.vel[1] * p.vel[1]).sqrt() > 20.0), "切向速度应当真的涨起来");
    }

    /// `controlpointattract`（早期实现公式）：`scale > 0` 吸引、`scale < 0` 排斥；超出 `threshold` 不动。
    #[test]
    fn controlpointattract_pulls_inside_threshold_and_pushes_when_negative() {
        let mk = |scale: &str, threshold: &str| {
            serde_json::from_str::<ParticlePreset>(&format!(
                r#"{{
                "controlpoint":[{{"id":0,"offset":"0 0 0","flags":0}}],
                "emitter":[{{"name":"sphererandom","origin":"0 0 0","directions":"1 1 0","distancemin":200,"distancemax":200,"rate":600}}],
                "initializer":[{{"name":"lifetimerandom","min":100,"max":100}},{{"name":"sizerandom","min":10,"max":10}}],
                "operator":[{{"name":"controlpointattract","controlpoint":0,"origin":"0 0 0","scale":{scale},"threshold":{threshold}}}],
                "renderer":[{{"name":"sprite"}}],"maxcount":6}}"#
            ))
            .unwrap()
        };
        let radial_dot = |ps: &ParticleSystem| -> f32 {
            let p = &ps.particles[0];
            p.pos[0] * p.vel[0] + p.pos[1] * p.vel[1] + p.pos[2] * p.vel[2]
        };
        // scale = +500（吸引）：径向速度分量必须为负（朝控制点）
        let mut pull = ParticleSystem::new(mk("500", "512"), [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
        for _ in 0..30 {
            pull.update(1.0 / 30.0);
        }
        assert!(radial_dot(&pull) < 0.0, "吸引时径向速度应为负，实际 {}", radial_dot(&pull));
        // scale = −500（排斥）：径向速度分量为正（远离）
        let mut push = ParticleSystem::new(mk("-500", "512"), [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
        for _ in 0..30 {
            push.update(1.0 / 30.0);
        }
        assert!(radial_dot(&push) > 0.0, "排斥时径向速度应为正，实际 {}", radial_dot(&push));
        // 粒子在 threshold 之外（半径 200 > 64）⇒ 一颗都不受影响
        let mut far = ParticleSystem::new(mk("-500", "64"), [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
        for _ in 0..30 {
            far.update(1.0 / 30.0);
        }
        assert!(far.particles.iter().all(|p| p.vel == [0.0, 0.0, 0.0]), "threshold 之外不该给速度");
    }

    /// `boids` 的对齐项：因子>0 时速度必须**收敛到一致**（这是编辑器文案 "matches their velocity" 的核心）。
    #[test]
    fn boids_alignment_makes_velocities_converge() {
        let mk = |align: &str| {
            serde_json::from_str::<ParticlePreset>(&format!(
                r#"{{
                "emitter":[{{"name":"sphererandom","origin":"0 0 0","directions":"1 1 0","distancemin":0,"distancemax":20,"rate":600}}],
                "initializer":[{{"name":"lifetimerandom","min":100,"max":100}},{{"name":"sizerandom","min":10,"max":10}},
                               {{"name":"velocityrandom","min":"-100 -100 0","max":"100 100 0"}}],
                "operator":[{{"name":"boids","alignmentfactor":{align},"cohesionfactor":0,"separationfactor":0,"neighborthreshold":1000}}],
                "renderer":[{{"name":"sprite"}}],"maxcount":12}}"#
            ))
            .unwrap()
        };
        let spread = |ps: &ParticleSystem| -> f32 {
            let n = ps.particles.len() as f32;
            let (mx, my) = ps.particles.iter().fold((0.0f32, 0.0f32), |a, p| (a.0 + p.vel[0], a.1 + p.vel[1]));
            let (mx, my) = (mx / n, my / n);
            (ps.particles.iter().map(|p| (p.vel[0] - mx).powi(2) + (p.vel[1] - my).powi(2)).sum::<f32>() / n).sqrt()
        };
        let mut on = ParticleSystem::new(mk("10"), [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
        for _ in 0..5 {
            on.update(1.0 / 30.0);
        }
        for _ in 0..60 {
            on.update(1.0 / 30.0);
        }
        let s1 = spread(&on);
        // 参照：同一份预设、`alignmentfactor = 0`（= 空转）在同一时刻的分散度。
        // boids 不抽随机数 ⇒ 两套系统的粒子序列逐颗粒子同值 ⇒ 可以直接比。
        let mut off = ParticleSystem::new(mk("0"), [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
        for _ in 0..5 {
            off.update(1.0 / 30.0);
        }
        let o0 = spread(&off);
        for _ in 0..60 {
            off.update(1.0 / 30.0);
        }
        let o1 = spread(&off);
        assert!(o0 > 10.0, "初始速度得有分散度（否则这个测试没意义）：{o0}");
        assert!(s1 < o0 * 0.5, "对齐项必须让速度收敛：空转 {o0} → 对齐 {s1}");
        assert!((o1 - o0).abs() < 1e-3, "factor=0 时 boids 必须是空转（速度不该动）：{o0} → {o1}");
    }

    /// `boids` 的**三条力各自的判据**（N=24 颗粒子、初始聚在一起、邻域半径大到互相能看见）。
    /// 这是本次"合成最小场景"在单测里的等价物：
    /// ① 三个系数全 0 ⇒ **逐位空转**（位置/速度一个字节都不动）；
    /// ② 只有**聚集**（初速 0）⇒ 相对质心的均方根半径**单调收缩**；
    /// ③ 只有**分离**（初速 0、初始间距远小于分离阈值）⇒ 最近邻距离被推大、分离窗口内配对数归零；
    /// 对齐项由 `boids_alignment_makes_velocities_converge` 覆盖（同向度 → 1、速度散布 → 0）。
    /// 三条力都是**加在速度上**（`v += …×dt`），位置由同一帧末尾 `pos += v·dt` 积分。
    mod boids_forces {
        use super::*;

        /// 24 颗粒子：rate 极大 ⇒ 第 1 帧全放出来；初速 0（除非显式给）；
        /// `distancemax` 决定初始有多聚；`neighborthreshold` 200、`separationthreshold` 30。
        fn mk(distmax: f32, vspread: f32, a: f32, c: f32, s: f32) -> ParticlePreset {
            serde_json::from_str::<ParticlePreset>(&format!(
                r#"{{
                "emitter":[{{"name":"sphererandom","origin":"0 0 0","directions":"1 1 0","distancemin":0,"distancemax":{distmax},"rate":100000}}],
                "initializer":[{{"name":"lifetimerandom","min":1000,"max":1000}},{{"name":"sizerandom","min":10,"max":10}},
                               {{"name":"velocityrandom","min":"-{vspread} -{vspread} 0","max":"{vspread} {vspread} 0"}}],
                "operator":[{{"name":"movement"}},
                            {{"name":"boids","alignmentfactor":{a},"cohesionfactor":{c},"separationfactor":{s},
                              "neighborthreshold":200,"separationthreshold":30}}],
                "renderer":[{{"name":"sprite"}}],"maxcount":24}}"#
            ))
            .unwrap()
        }
        fn sys(p: ParticlePreset) -> ParticleSystem {
            ParticleSystem::new(p, [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1)
        }
        /// 相对质心的均方根半径（"集群有多大"的单一数字）。
        fn rms(ps: &ParticleSystem) -> f32 {
            let n = ps.particles.len() as f32;
            let (mut cx, mut cy) = (0.0f32, 0.0f32);
            for p in &ps.particles {
                cx += p.pos[0];
                cy += p.pos[1];
            }
            (cx, cy) = (cx / n, cy / n);
            (ps.particles
                .iter()
                .map(|p| (p.pos[0] - cx).powi(2) + (p.pos[1] - cy).powi(2))
                .sum::<f32>()
                / n)
                .sqrt()
        }
        /// 分离窗口（30 单位）内的**无序配对数** —— 分离项作用的对数。
        fn close_pairs(ps: &ParticleSystem) -> usize {
            let mut n = 0;
            for i in 0..ps.particles.len() {
                for j in (i + 1)..ps.particles.len() {
                    let (a, b) = (&ps.particles[i], &ps.particles[j]);
                    let dx = b.pos[0] - a.pos[0];
                    let dy = b.pos[1] - a.pos[1];
                    if (dx * dx + dy * dy).sqrt() < 30.0 {
                        n += 1;
                    }
                }
            }
            n
        }

        /// ① 三个系数全 0 ⇒ **空转**：位置与速度逐位不变（"没有依据就不猜力"这条约束的可测形式）。
        #[test]
        fn boids_all_zero_is_bit_exact_no_op() {
            let mut ps = sys(mk(20.0, 0.0, 0.0, 0.0, 0.0));
            ps.update(1.0 / 30.0);
            let before: Vec<_> = ps.particles.iter().map(|p| (p.pos, p.vel)).collect();
            assert_eq!(before.len(), 24, "第 1 帧应把 24 颗全放出来");
            for _ in 0..120 {
                ps.update(1.0 / 30.0);
            }
            let after: Vec<_> = ps.particles.iter().map(|p| (p.pos, p.vel)).collect();
            assert_eq!(before, after, "三个系数全 0 时 boids 必须逐位空转");
        }

        /// ② 只有**聚集**：初速 0 ⇒ 相对质心的半径**收缩到近 0**（过冲是弹簧的正常行为，
        /// 所以判据取"全程最小半径"+"绝不超过初始半径"，而不是逐帧单调）。
        #[test]
        fn boids_cohesion_contracts_the_cluster() {
            let mut on = sys(mk(20.0, 0.0, 0.0, 4.0, 0.0));
            let mut off = sys(mk(20.0, 0.0, 0.0, 0.0, 0.0));
            on.update(1.0 / 30.0);
            off.update(1.0 / 30.0);
            let (r0, r_off) = (rms(&on), rms(&off));
            assert!(r0 > 5.0, "初始得有半径（不然测不出收缩）：{r0}");
            let mut r_min = r0;
            for i in 0..60 {
                on.update(1.0 / 30.0);
                off.update(1.0 / 30.0);
                let r = rms(&on);
                assert!(
                    r <= r0 * 1.05,
                    "聚集项下半径不该明显超过初始值（第 {i} 帧 {r0} → {r}）"
                );
                r_min = r_min.min(r);
            }
            assert!(
                r_min < r0 * 0.1,
                "聚集项必须把集群收到质心附近：初始 {r0} → 全程最小 {r_min}"
            );
            assert!(
                rms(&off) > r_off * 0.999,
                "系数 0 时半径必须一动不动：{r_off} → {}",
                rms(&off)
            );
        }

        /// ③ 只有**分离**：初始大量配对比 `separationthreshold`(30) 近 ⇒ 全部被推到窗口外，
        /// 且最近邻距离**变大**。
        #[test]
        fn boids_separation_clears_the_separation_window() {
            let mut on = sys(mk(8.0, 0.0, 0.0, 0.0, 30.0));
            let mut off = sys(mk(8.0, 0.0, 0.0, 0.0, 0.0));
            on.update(1.0 / 30.0);
            off.update(1.0 / 30.0);
            let p0 = close_pairs(&on);
            assert!(p0 > 20, "初态得有一堆近配对（不然分离项没事做）：{p0}");
            let nn = |ps: &ParticleSystem| -> f32 {
                let mut best = f32::MAX;
                for i in 0..ps.particles.len() {
                    for j in (i + 1)..ps.particles.len() {
                        let (a, b) = (&ps.particles[i], &ps.particles[j]);
                        let d = ((b.pos[0] - a.pos[0]).powi(2) + (b.pos[1] - a.pos[1]).powi(2)).sqrt();
                        best = best.min(d);
                    }
                }
                best
            };
            let nn0 = nn(&on);
            for _ in 0..300 {
                on.update(1.0 / 30.0);
                off.update(1.0 / 30.0);
            }
            assert_eq!(close_pairs(&on), 0, "分离项必须把分离窗口内的配对数清 0");
            assert!(nn(&on) > nn0 * 3.0, "最近邻距离必须被推大：{nn0} → {}", nn(&on));
            assert_eq!(close_pairs(&off), p0, "系数 0 时近配对数必须不变（空转）");
        }
    }

    /// `collisionquad`：有限矩形、**单面**。往下落的粒子必须停在矩形上表面（`slide` ⇒ 法向速度归零），
    /// 而从背面来的粒子必须**穿过**（单面语义）。
    #[test]
    fn collisionquad_lands_particles_on_one_side_only() {
        let mk = |origin: &str| {
            serde_json::from_str::<ParticlePreset>(&format!(
                r#"{{
                "emitter":[{{"name":"sphererandom","origin":"0 0 0","directions":"1 1 1","distancemin":0,"distancemax":0,"rate":600}}],
                "initializer":[{{"name":"lifetimerandom","min":100,"max":100}},{{"name":"sizerandom","min":10,"max":10}}],
                "operator":[{{"name":"movement","gravity":"0 -100 0","drag":0}},
                            {{"name":"collisionquad","origin":{origin},"size":"100 100","collisionbehavior":"slide"}}],
                "renderer":[{{"name":"sprite"}}],"maxcount":4}}"#
            ))
            .unwrap()
        };
        // 矩形在 y = −100，尺寸 100×100 ⇒ 上表面 y = −100（粒子从 y=0 往下掉）
        let mut ps = ParticleSystem::new(mk("\"0 -100 0\""), [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
        for _ in 0..90 {
            ps.update(1.0 / 30.0);
        }
        assert!(!ps.particles.is_empty(), "要有粒子");
        for p in &ps.particles {
            assert!(p.vel[1] >= -1e-3, "slide 之后法向速度必须归零/向上：{}", p.vel[1]);
            assert!(p.pos[1] >= -100.0 - 1e-2, "不能被压到矩形里面去：y={}", p.pos[1]);
            assert!(p.pos[1] <= -100.0 + 1.0, "应当贴在矩形上表面：y={}", p.pos[1]);
        }
        // 背面：矩形放到粒子**上方**（y=+100）⇒ 往下掉的粒子从 −y 侧接近 ⇒ 单面语义下必须穿过
        let mut back = ParticleSystem::new(mk("\"0 100 0\""), [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
        for _ in 0..90 {
            back.update(1.0 / 30.0);
        }
        assert!(back.particles.iter().any(|p| p.pos[1] < -50.0), "背面必须穿过（单面）");
    }

    /// `mapsequencearoundcontrolpoint`（早期实现 `MapSequenceAroundControlPointProgram`）：
    /// 4 颗粒子按序号均匀分布在控制点周围**同一半径**的环上；半径保持不变（早期实现保留 Δ 的径向分量）。
    #[test]
    fn mapsequence_spreads_particles_evenly_around_the_control_point() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "controlpoint":[{"id":0,"offset":"0 0 0","flags":0}],
            "emitter":[{"name":"sphererandom","origin":"0 0 0","directions":"1 1 0","distancemin":50,"distancemax":50,"rate":600}],
            "initializer":[{"name":"lifetimerandom","min":100,"max":100},{"name":"sizerandom","min":10,"max":10},
                           {"name":"mapsequencearoundcontrolpoint","controlpoint":0,"count":4,"bounds":"0 1","axis":"0 0 1"}],
            "renderer":[{"name":"sprite"}],"maxcount":4
        }"#,
        )
        .unwrap();
        let mut ps = ParticleSystem::new(preset, [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
        ps.update(1.0 / 30.0); // rate 600/30 = 20 次请求，被 maxcount=4 截断 ⇒ 一次拿满 4 颗
        assert_eq!(ps.particles.len(), 4, "该拿满 4 颗");
        for p in &ps.particles {
            let r = (p.pos[0] * p.pos[0] + p.pos[1] * p.pos[1] + p.pos[2] * p.pos[2]).sqrt();
            assert!((r - 50.0).abs() < 1e-2, "半径必须保持 50（早期实现保留径向分量），实际 {r}");
        }
        let mut min_d = f32::MAX;
        for i in 0..4 {
            for j in (i + 1)..4 {
                let (a, b) = (&ps.particles[i], &ps.particles[j]);
                let d = ((a.pos[0] - b.pos[0]).powi(2) + (a.pos[1] - b.pos[1]).powi(2) + (a.pos[2] - b.pos[2]).powi(2)).sqrt();
                min_d = min_d.min(d);
            }
        }
        assert!(min_d > 50.0, "4 个槽位应当分散在环上（最小间距 > 50），实际 {min_d}");
    }

    /// 音频响应：**没有频谱时恒等**（早期实现 `AudioResponseScale` 在 `audio.is_empty` 时返回 1.0）。
    /// `WE_AUDIO_BANDS` / `WE_PARTICLE_AUDIO` 只是离线探针；默认全 0 ⇒ 本机所有场景逐字节不变。
    #[test]
    fn audio_response_is_identity_without_a_spectrum() {
        let _g = crate::audio::test_lock();
        let cfg = AudioCfg {
            enable: true,
            amount: 1.0,
            exponent: 5.0,
            freq: [0.0, 15.0],
            bounds: [0.8, 1.0],
        };
        let none = crate::audio::Spectrum::default();
        assert_eq!(cfg.scale(&none), 1.0, "没有频谱 ⇒ 必须正好是 1.0（不是接近 1）");
        // 有频谱时按 bounds 归一化（段均值 0.9 → level 0.5）+ exponent（5）⇒ 1 + 0.5^5 × 1
        let uniform = crate::audio::Spectrum {
            bands: [0.9; crate::audio::BANDS],
            level: 0.9,
            generation: 1,
        };
        assert!(
            (cfg.scale(&uniform) - (1.0 + 0.5f32.powi(5))).abs() < 1e-6,
            "实际 {}",
            cfg.scale(&uniform)
        );
        // 关掉的响应即使有频谱也是恒等
        let off = AudioCfg { enable: false, ..cfg };
        assert_eq!(off.scale(&uniform), 1.0);
        // 系统级：emitter 声明了 audioprocessingmode 但没喂频谱 ⇒ 发射个数与完全不声明时相同
        let mk = |extra: &str| {
            serde_json::from_str::<ParticlePreset>(&format!(
                r#"{{
                "emitter":[{{"name":"sphererandom","origin":"0 0 0","directions":"1 1 0","distancemin":0,"distancemax":1,"rate":6{extra}}}],
                "initializer":[{{"name":"lifetimerandom","min":100,"max":100}},{{"name":"sizerandom","min":10,"max":10}}],
                "renderer":[{{"name":"sprite"}}],"maxcount":32}}"#
            ))
            .unwrap()
        };
        let run = |p: ParticlePreset| {
            let mut ps = ParticleSystem::new(p, [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
            for _ in 0..60 {
                ps.update(1.0 / 30.0);
            }
            ps.count()
        };
        let plain = run(mk(""));
        let with_audio = run(mk(r#","audioprocessingmode":3,"audioamount":1.0,"audioexponent":1.0,"audiobounds":"0.0 1.0""#));
        assert_eq!(plain, with_audio, "没有频谱时音频响应必须恒等");
    }

    /// 发射率音频响应：**真频谱喂进来时发射个数必须真的上去**，并且
    /// `audioamount`/`audioexponent` **没写在 JSON 里时按 WE 的默认 1.0** 处理
    /// （早期实现）。这条是"音频响应真正生效"的回归测试：
    /// 修复前 `audioamount` 走 serde 的 0.0 ⇒ `1 + level×0 = 1` ⇒ 一个粒子都不多
    /// （实测就是 `2997301801` 的 emitter 曾经完全不动的根因）。
    #[test]
    fn emitter_audio_response_boosts_the_rate_when_a_spectrum_arrives() {
        let _g = crate::audio::test_lock();
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","origin":"0 0 0","directions":"1 1 0","distancemin":0,"distancemax":1,"rate":30,
                        "audioprocessingmode":3,"audioprocessingbounds":"0.5 1"}],
            "initializer":[{"name":"lifetimerandom","min":100,"max":100},{"name":"sizerandom","min":10,"max":10}],
            "renderer":[{"name":"sprite"}],"maxcount":4096}"#,
        )
        .unwrap();
        let run = |preset: ParticlePreset| {
            let mut ps = ParticleSystem::new(preset, [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
            let mut peak = 0usize;
            for _ in 0..60 {
                ps.update(1.0 / 30.0);
                peak = peak.max(ps.count());
            }
            peak
        };
        // ① 没有频谱（默认）⇒ 与不声明音频响应一致
        crate::audio::set_static_bands([0.0; crate::audio::BANDS]);
        let quiet = run(preset.clone());
        // ② 真频谱：段均值 0.9 ∈ bounds(0.5,1) ⇒ level 0.8 ⇒ 倍率 1.8
        let scale_expected: f32 = 1.0 + ((0.9f32 - 0.5) / (1.0 - 0.5)) * 1.0;
        assert!((scale_expected - 1.8).abs() < 1e-6);
        crate::audio::set_static_bands([0.9; crate::audio::BANDS]);
        let loud = run(preset);
        // 复位（别影响别的测试）
        crate::audio::set_static_bands([0.0; crate::audio::BANDS]);
        assert!(
            loud as f32 > quiet as f32 * 1.2,
            "有频谱时必须明显多发射（quiet={quiet} loud={loud}，期望倍数 {scale_expected}）"
        );
    }

    /// **回归护栏**：WE 的粒子字段类型很松，本次新增的键不能因为"类型不对"就把**整份预设**打掉。
    /// 实测反例（本次真踩到过）：`initializer[].offset` 是**浮点**（`ember_small.json` 的
    /// `-0.5`、`leaves5.json` 的 `3`）、控制点 `offset` 出现 **`null`**。声明成 `String`
    /// 会让 serde 硬错 ⇒ 整个 `Ember small` 家族在 17 条里 12 条静默消失。
    #[test]
    fn presets_with_loose_types_still_parse() {
        // ① turbulentvelocityrandom 的 offset 是浮点；② controlpoint 的 offset 是 null；
        // ③ boids/vortex/collisionquad/mapsequence 的真实字段形状（来自本机场景与官方预览）
        let j = r#"{
            "controlpoint":[{"id":0,"offset":"0 0 0","flags":0},{"id":1,"offset":null,"flags":16}],
            "emitter":[{"name":"sphererandom","origin":"0 0 0","directions":"1 1 1","distancemin":0,"distancemax":5,"rate":6,
                        "audioprocessingmode":3,"audioamount":1,"audioexponent":1,"audiobounds":"0.8 1","audiofrequency":15}],
            "initializer":[{"name":"lifetimerandom","min":1,"max":2},
                           {"name":"turbulentvelocityrandom","offset":-0.5,"scale":0.1,
                            "audioprocessingmode":3,"audioprocessingbounds":"0.8 1","audioprocessingexponent":5,"audioprocessingfrequencyend":15},
                           {"name":"mapsequencearoundcontrolpoint","controlpoint":0,"count":3.02,"bounds":"0 1","axis":"0 0 1",
                            "speedmin":"0 10 0","speedmax":"0 100 0"}],
            "operator":[{"name":"movement","gravity":"0 -500 0","drag":0.5},
                        {"name":"turbulence","mask":"1 1 0","scale":0.01,"speedmin":30,"speedmax":50,
                         "audioprocessingmode":2,"audioprocessingbounds":"0.9 1","audioprocessingexponent":3,"audioprocessingfrequencyend":15},
                        {"name":"vortex","id":9,"speedinner":100,"audioprocessingmode":0},
                        {"name":"controlpointattract","controlpoint":1,"scale":-500,"threshold":64},
                        {"name":"boids","alignmentfactor":5,"cohesionfactor":5,"separationfactor":0,"neighborthreshold":150,"flags":0},
                        {"name":"collisionquad","origin":"0 -100 0","size":"100 100","collisionbehavior":"slide"},
                        {"name":"oscillatesize","frequencymin":5,"scalemax":1.1,"scalemin":0.9}],
            "material":"materials/particle/halo_1.json","maxcount":250
        }"#;
        let preset: ParticlePreset = serde_json::from_str(j).expect("宽松类型必须能解析");
        assert_eq!(preset.controlpoint.len(), 2);
        assert_eq!(preset.initializer[1].offset, -0.5, "浮点 offset 要原样取到");
        assert_eq!(preset.initializer[2].count, Some(3.02));
        // 建起来之后：新算子都该被认出来（不是静默跳过）
        let ps = ParticleSystem::new(preset, [10.0, 20.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
        assert!(ps.vortex.is_some() && ps.attract.is_some() && ps.boids.is_some());
        assert!(ps.collide.is_some() && ps.osc_size.is_some() && ps.mapseq.is_some());
        assert!(ps.emit_audio.enable && ps.init_audio.enable && ps.turb_audio.enable);
        // 控制点位置 = 对象原点 + offset（id 1 的 offset 是 null ⇒ 空串 ⇒ 偏移 0）
        assert_eq!(ps.cp[0], [10.0, 20.0, 0.0]);
        assert_eq!(ps.cp[1], [10.0, 20.0, 0.0]);
    }

    /// `boxrandom` 的盒子是**逐轴**的：`directions "1 0.1 0"` + `distancemax "512 256 0"`
    /// ⇒ 场景区间 `x ∈ origin ± 512`、`y ∈ origin ± 25.6`。
    /// 旧实现（"归一化随机向量 × 一个标量距离"）在某一轴幅度小时会把**小轴放大**，
    /// y 展开能到 ±490 —— 这就是 `2961776805` 的 Ember「整层在画布外」的第二个真因。
    #[test]
    fn box_random_stays_within_each_axis_range() {
        let p: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"boxrandom","directions":"1 0.1 0","distancemax":"512 256 0","rate":600}],
            "initializer":[{"name":"lifetimerandom","min":9,"max":10}],
            "renderer":[{"name":"sprite"}],
            "maxcount":600
        }"#,
        )
        .unwrap();
        let mut ps =
            ParticleSystem::new(p, [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
        for _ in 0..90 {
            ps.update(1.0 / 30.0);
        }
        assert!(ps.count() > 100, "应有大量粒子，实际 {}", ps.count());
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for q in &ps.particles {
            x0 = x0.min(q.pos[0]);
            x1 = x1.max(q.pos[0]);
            y0 = y0.min(q.pos[1]);
            y1 = y1.max(q.pos[1]);
        }
        assert!(
            y0 >= -25.7 && y1 <= 25.7,
            "y 半宽必须是 distancemax.y × directions.y = 25.6，实际 [{y0:.1},{y1:.1}]"
        );
        assert!(
            x0 >= -512.1 && x1 <= 512.1,
            "x 半宽必须是 512，实际 [{x0:.1},{x1:.1}]"
        );
        // 两条轴都要真的用满（别只是"没超界"）
        assert!(y1 - y0 > 30.0, "y 展开太小，实际 {:.1}", y1 - y0);
        assert!(x1 - x0 > 600.0, "x 展开太小，实际 {:.1}", x1 - x0);
    }

    /// `emitter_origin_debug`：诊断用的发射器**局部原点**必须与预设原文逐值一致
    /// （`WE_PARTICLE_GEOM=1` 的 `[粒子落点]` 行靠它；**键缺失** ⇒ (0,0,0)）。
    #[test]
    fn emitter_origin_debug_reports_the_preset_value() {
        let mk = |origin_field: &str| {
            format!(
                r#"{{"emitter":[{{"name":"sphererandom"{origin_field},"directions":"1 0.1 1",
                                "distancemax":750,"rate":20}}],
                    "initializer":[],"renderer":[{{"name":"sprite"}}],"maxcount":10}}"#
            )
        };
        let p: ParticlePreset = serde_json::from_str(&mk(r#","origin":"350 750 0""#)).unwrap();
        let ps =
            ParticleSystem::new(p, [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
        assert_eq!(ps.emitter_origin_debug(), [350.0, 750.0, 0.0]);
        // 键缺失（WE 编辑器不写 origin 时）⇒ 全 0，不是 NaN/崩
        let p2: ParticlePreset = serde_json::from_str(&mk("")).unwrap();
        let ps2 =
            ParticleSystem::new(p2, [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
        assert_eq!(ps2.emitter_origin_debug(), [0.0, 0.0, 0.0]);
    }

    /// `children` 的解析必须宽容：WE 的预设普遍写 `"children": null`（`fog1.json`、
    /// `emberglow_small.json`），用普通 `Vec` 会在 null 上硬错 ⇒ 整条预设解析失败
    /// （实测把 Gaze 的 `Fog 1` 整层弄没了）。同时 `type` 缺省 = `static`。
    #[test]
    fn children_null_is_empty_and_type_defaults_to_static() {
        let base = r#"{"emitter":[],"initializer":[],"renderer":[],"maxcount":10"#;
        let p: ParticlePreset =
            serde_json::from_str(&format!("{base},\"children\":null}}")).unwrap();
        assert!(p.children.is_empty(), "children:null ⇒ 空表");
        let p2: ParticlePreset = serde_json::from_str(&format!("{base}}}")).unwrap();
        assert!(p2.children.is_empty(), "缺键 ⇒ 空表");
        let p3: ParticlePreset = serde_json::from_str(&format!(
            "{base},\"children\":[{{\"id\":12,\"name\":\"p/emberglow_small.json\"}}]}}"
        ))
        .unwrap();
        assert_eq!(p3.children.len(), 1);
        assert!(p3.children[0].is_static(), "type 缺省 ⇒ static");
        assert_eq!(p3.children[0].name, "p/emberglow_small.json");
        let p4: ParticlePreset = serde_json::from_str(&format!(
            "{base},\"children\":[{{\"id\":12,\"name\":\"p/trail.json\",\"type\":\"eventfollow\"}}]}}"
        ))
        .unwrap();
        assert!(!p4.children[0].is_static(), "event* 型本轮不实现");
    }

    /// 发射器自带初速：`velocity = normalize(局部偏移) × random(speedmin, speedmax)`
    /// （早期实现与 linux-WE `CParticle.cpp:632-640`）。
    /// 官方 `spritetrail` 预览场景只有这一个速度来源 —— 少了它，粒子一动不动、
    /// 拖尾的 `up` 退化 ⇒ 一个像素都不画。
    #[test]
    fn emitter_speed_sets_the_radial_initial_velocity() {
        let p: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","directions":"1 1 0","distancemin":100,"distancemax":100,
                        "speedmin":200,"speedmax":200,"rate":600}],
            "initializer":[{"name":"lifetimerandom","min":9,"max":10}],
            "renderer":[{"name":"sprite"}],
            "maxcount":600
        }"#,
        )
        .unwrap();
        let mut ps =
            ParticleSystem::new(p, [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
        for _ in 0..90 {
            ps.update(1.0 / 30.0);
        }
        assert!(ps.count() > 100);
        for q in &ps.particles {
            // 出生位置已沿速度走了几帧，用"位置 - 速度×年龄"把出生点还原出来
            let spawn = [
                q.pos[0] - q.vel[0] * q.age,
                q.pos[1] - q.vel[1] * q.age,
                q.pos[2] - q.vel[2] * q.age,
            ];
            let n = len3(spawn);
            assert!((n - 100.0).abs() < 1.0, "半径应 ≈100，实际 {n:.1}");
            let v = len3(q.vel);
            assert!((v - 200.0).abs() < 1.0, "初速应 ≈200，实际 {v:.1}");
            // 方向 = 局部偏移方向（径向向外）
            let d = (q.vel[0] * spawn[0] + q.vel[1] * spawn[1]) / (v * n);
            assert!(d > 0.999, "速度必须沿局部偏移方向，cos={d:.4}");
        }
    }

    /// `spritetrail` 的四边同样要过**对象缩放**（与 sprite 的 `quad_scale` 同一份依据）：
    /// 同一份预设，缩放 (2,2) 的四边长/宽必须是 (1,1) 的 2 倍。
    #[test]
    fn spritetrail_quad_is_scaled_by_the_object() {
        fn preset() -> ParticlePreset {
            serde_json::from_str(
                r#"{
                "emitter":[{"name":"sphererandom","directions":"1 1 0","distancemin":50,"distancemax":50,"rate":600}],
                "initializer":[{"name":"lifetimerandom","min":9,"max":10},
                               {"name":"velocityrandom","min":"100 0 0","max":"100 0 0"}],
                "renderer":[{"name":"spritetrail","length":0.05,"maxlength":10}],
                "maxcount":600
            }"#,
            )
            .unwrap()
        }
        let spans = |s: f32| -> (f32, f32) {
            let mut ps =
                ParticleSystem::new(preset(), [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
            for _ in 0..30 {
                ps.update(1.0 / 30.0);
            }
            ps.set_trail_scale([s, s], 1.0);
            let mut v: Vec<[f32; 17]> = Vec::new();
            ps.build(&mut v);
            assert!(v.len() >= 6);
            let w = ((v[1][0] - v[0][0]).powi(2) + (v[1][1] - v[0][1]).powi(2)).sqrt();
            let l = ((v[5][0] - v[0][0]).powi(2) + (v[5][1] - v[0][1]).powi(2)).sqrt();
            (w, l)
        };
        let (w1, l1) = spans(1.0);
        let (w2, l2) = spans(2.0);
        assert!(w1 > 1.0 && l1 > 1.0, "四边不能退化：宽{w1:.2} 长{l1:.2}");
        assert!((w2 / w1 - 2.0).abs() < 1e-3, "宽度应随缩放 ×2，实际 {:.4}", w2 / w1);
        assert!((l2 / l1 - 2.0).abs() < 1e-3, "长度应随缩放 ×2，实际 {:.4}", l2 / l1);
    }

    /// ★ **运动缩放**（`motion_scale`）：世界位移 = 局部速度 × |对象 scale|。
    ///
    /// 判据：同一份预设、只改对象 scale，逐帧位移必须**严格成比例**（Doge 叶子 2.3→9.9 px/帧
    /// 的离线复现就是这条）。负 scale 取 `abs` —— 镜像只该翻转展布，不该把速度方向也翻过来。
    #[test]
    fn motion_scale_scales_world_displacement_by_abs_object_scale() {
        fn preset() -> ParticlePreset {
            serde_json::from_str(
                r#"{
                "emitter":[{"name":"sphererandom","directions":"1 1 0","distancemax":0,"rate":60}],
                "initializer":[{"name":"lifetimerandom","min":9,"max":10},
                               {"name":"velocityrandom","min":"10 20 0","max":"10 20 0"}],
                "operator":[{"name":"movement","gravity":"0 0 0","drag":0}],
                "renderer":[{"name":"sprite"}],
                "maxcount":1
            }"#,
            )
            .unwrap()
        }
        // 一帧的世界位移（局部速度 =(10,20,0) 恒定；maxcount=1 ⇒ 第二帧不会再生成）
        fn drift(scale: [f32; 2]) -> (f32, f32) {
            let mut ps = ParticleSystem::new(
                preset(),
                [0.0, 0.0, 0.0],
                [1.0, 1.0],
                &InstanceOverride::default(),
                1,
            );
            ps.set_quad_scale(scale, 1.0);
            ps.update(1.0 / 30.0);
            assert_eq!(ps.particles.len(), 1, "第一帧应生成且只生成 1 颗");
            let p0 = ps.particles[0].pos;
            ps.update(1.0 / 30.0);
            let p1 = ps.particles[0].pos;
            (p1[0] - p0[0], p1[1] - p0[1])
        }
        let (dx1, dy1) = drift([1.0, 1.0]);
        assert!(dx1 > 0.0 && dy1 > 0.0, "基准位移必须非零：({dx1},{dy1})");
        // (10,20) 单位/s × 1/30 s = (0.333, 0.667)
        assert!((dx1 - 10.0 / 30.0).abs() < 1e-5, "scale=1 时 x 位移应=vel×dt，实际 {dx1}");
        assert!((dy1 - 20.0 / 30.0).abs() < 1e-5, "scale=1 时 y 位移应=vel×dt，实际 {dy1}");
        // 乘 scale：x×2、y×3（逐轴，不是取平均）
        let (dx2, dy2) = drift([2.0, 3.0]);
        assert!((dx2 / dx1 - 2.0).abs() < 1e-4, "x 位移应 ×2，实际 {:.6}", dx2 / dx1);
        assert!((dy2 / dy1 - 3.0).abs() < 1e-4, "y 位移应 ×3，实际 {:.6}", dy2 / dy1);
        // 负 scale ⇒ abs（方向不翻）
        let (dx_neg, dy_neg) = drift([-2.0, -3.0]);
        assert!((dx_neg / dx1 - 2.0).abs() < 1e-4, "负 scale 的 x 位移应 ×2，实际 {:.6}", dx_neg / dx1);
        assert!((dy_neg / dy1 - 3.0).abs() < 1e-4, "负 scale 的 y 位移应 ×3，实际 {:.6}", dy_neg / dy1);
        // 显式覆盖回旧行为（`WE_PARTICLE_MOTION_SCALE=0` 走这条）
        let mut ps = ParticleSystem::new(
            preset(),
            [0.0, 0.0, 0.0],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        );
        ps.set_quad_scale([4.0, 4.0], 1.0);
        ps.set_motion_scale([1.0, 1.0]);
        ps.update(1.0 / 30.0);
        let p0 = ps.particles[0].pos;
        ps.update(1.0 / 30.0);
        let dx = ps.particles[0].pos[0] - p0[0];
        assert!((dx - dx1).abs() < 1e-5, "覆盖为 [1,1] 后应回到未缩放位移，实际 {dx}");
    }

    // ══════════════════════════════════════════════════════════════════════════
    // 本次（遗留三件）新增单测 —— 判据统一为「对象实际位置/形状 == 配置推出的位置/形状」
    // ══════════════════════════════════════════════════════════════════════════
    // ── 遗留 3-a：发射器缺省 `rate` = 10（WE；linux-WE `ObjectParser.cpp:601`）────────
    #[test]
    fn emitter_rate_absent_defaults_to_we_ten_but_explicit_zero_stays_zero() {
        let p: ParticlePreset = serde_json::from_str(
            r#"{"emitter":[{"name":"sphererandom","distancemax":32},{"name":"boxrandom","rate":0}],"maxcount":100}"#,
        )
        .unwrap();
        // serde 缺省函数读进程环境（未设 ⇒ 开）⇒ 缺 rate 的那条 = 10
        assert_eq!(
            p.emitter[0].rate, 10.0,
            "rate 缺失应取 WE 缺省 10，实际 {}",
            p.emitter[0].rate
        );
        assert_eq!(p.emitter[1].rate, 0.0, "显式 rate=0 必须保持 0（= 不按速率发射）");
        // 纯函数：开关两态
        assert_eq!(default_emitter_rate_with(true), 10.0);
        assert_eq!(default_emitter_rate_with(false), 0.0);
    }

    /// 缺省 `rate` 的**行为**：1 秒内应真的发射出 ~10 颗（旧缺省 0 ⇒ 一颗都没有）。
    #[test]
    fn emitter_without_rate_emits_particles_at_the_we_default() {
        let p: ParticlePreset = serde_json::from_str(
            r#"{"emitter":[{"name":"sphererandom","directions":"1 1 0","distancemin":0,"distancemax":32}],
                "initializer":[{"name":"lifetimerandom","min":5,"max":5},{"name":"sizerandom","min":10,"max":10}],
                "renderer":[{"name":"sprite"}],"maxcount":64}"#,
        )
        .unwrap();
        let mut ps = ParticleSystem::new(p, [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
        for _ in 0..30 {
            ps.update(1.0 / 30.0);
        }
        assert!(
            (7..=13).contains(&ps.count()),
            "缺省 10/s ⇒ 1 秒约 10 颗，实际 {}",
            ps.count()
        );
    }

    // ── 遗留 3-b：发射器缺省 `distancemax` = 256（早期实现）────────
    #[test]
    fn emitter_distancemax_defaults_to_we_256() {
        let absent: Emitter = serde_json::from_str(r#"{"name":"boxrandom"}"#).unwrap();
        let explicit_zero: Emitter =
            serde_json::from_str(r#"{"name":"boxrandom","distancemax":0}"#).unwrap();
        let explicit_vec: Emitter =
            serde_json::from_str(r#"{"name":"boxrandom","distancemax":"1024 512 0"}"#).unwrap();
        assert_eq!(emitter_distancemax_with(&absent, true), [256.0, 256.0, 256.0]);
        assert_eq!(
            emitter_distancemax_with(&absent, false),
            [0.0, 0.0, 0.0],
            "开关关 ⇒ 旧行为（点）"
        );
        assert_eq!(
            emitter_distancemax_with(&explicit_zero, true),
            [0.0, 0.0, 0.0],
            "显式 0 保持 0"
        );
        assert_eq!(emitter_distancemax_with(&explicit_vec, true), [1024.0, 512.0, 0.0]);
        // 进程默认（未设环境变量）也应是 WE 缺省
        assert_eq!(emitter_distancemax(&absent), [256.0, 256.0, 256.0]);
    }

    /// 缺省 `distancemax` 的**形状**：盒的 x 展开 ≈ 配置推出的 ±256（旧实现退化成一点）。
    #[test]
    fn box_emitter_without_distancemax_spans_the_we_default_box_not_a_point() {
        let mk = |extra: &str| {
            serde_json::from_str::<ParticlePreset>(&format!(
                r#"{{"emitter":[{{"name":"boxrandom","directions":"1 1 0","rate":4000{extra}}}],
                    "initializer":[{{"name":"lifetimerandom","min":100,"max":100}},{{"name":"sizerandom","min":4,"max":4}}],
                    "renderer":[{{"name":"sprite"}}],"maxcount":200}}"#
            ))
            .unwrap()
        };
        let spread = |mut ps: ParticleSystem| -> (f32, f32) {
            for _ in 0..60 {
                ps.update(1.0 / 30.0);
            }
            let (mut lo, mut hi) = (f32::MAX, f32::MIN);
            for p in &ps.particles {
                lo = lo.min(p.pos[0]);
                hi = hi.max(p.pos[0]);
            }
            (lo, hi)
        };
        let (lo, hi) = spread(ParticleSystem::new(
            mk(""),
            [0.0, 0.0, 0.0],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        ));
        assert!(hi - lo > 200.0, "缺省盒应铺开 ~±256，不是一点：{lo}..{hi}");
        assert!(lo >= -260.0 && hi <= 260.0, "缺省盒不应超过 256：{lo}..{hi}");
    }

    // ── 遗留 1：对象级 `controlpointN` 覆盖 ────────────────────────────────────────
    #[test]
    fn de_vec3_opt_lenient_accepts_string_array_number_and_null() {
        let ov: InstanceOverride =
            serde_json::from_str(r#"{"controlpoint1":"300 200 7","controlpoint2":[1,2,3],"controlpoint3":5,"controlpoint4":null}"#)
                .unwrap();
        assert_eq!(ov.controlpoint1, Some([300.0, 200.0, 7.0]));
        assert_eq!(ov.controlpoint2, Some([1.0, 2.0, 3.0]));
        assert_eq!(ov.controlpoint3, Some([5.0, 5.0, 5.0]));
        assert_eq!(ov.controlpoint4, None, "null ⇒ 无覆盖");
        assert_eq!(ov.controlpoint0, None, "缺失 ⇒ 无覆盖");
        assert!(ov.has_cp_override());
    }

    /// 语义（早期实现的 `UpdateControlpoints`，唯一实现它的参照）：
    /// · 非 `worldspace`（预设 flags 位 1 = 0）：`offset = base_offset + 覆盖值`（局部，乘 scale 加 origin）
    /// · `worldspace`（flags 位 1 = 2）：覆盖值 = **绝对世界/场景坐标**（与对象位置无关）
    #[test]
    fn object_controlpoint_override_replaces_the_preset_position() {
        let preset = || {
            serde_json::from_str::<ParticlePreset>(
                r#"{"controlpoint":[{"id":1,"offset":"0 0 0","flags":0},{"id":2,"offset":"10 -5 0","flags":2}],
                    "emitter":[{"name":"sphererandom","distancemin":0,"distancemax":1,"rate":1}],
                    "initializer":[{"name":"lifetimerandom","min":1,"max":1}],
                    "operator":[{"name":"controlpointattract","controlpoint":1,"scale":1,"threshold":10000}],
                    "renderer":[{"name":"sprite"}],"maxcount":4}"#,
            )
            .unwrap()
        };
        let origin = [1000.0f32, 500.0, 0.0];
        let scale = [2.0f32, 3.0];
        // 无覆盖：cp[1] = origin（预设 offset 0）、cp[2] = origin + (10,−5,0)×scale
        let base = ParticleSystem::new(preset(), origin, scale, &InstanceOverride::default(), 1);
        assert_eq!(base.cp[1], [1000.0, 500.0, 0.0]);
        assert_eq!(base.cp[2], [1000.0 + 10.0 * 2.0, 500.0 - 5.0 * 3.0, 0.0]);
        // 覆盖槽 1（非 worldspace）⇒ origin + (0 + 覆盖) × scale
        let ov: InstanceOverride =
            serde_json::from_str(r#"{"controlpoint1":"300 200 7"}"#).unwrap();
        let got = ParticleSystem::new(preset(), origin, scale, &ov, 1);
        assert_eq!(
            got.cp[1],
            [1000.0 + 300.0 * 2.0, 500.0 + 200.0 * 3.0, 7.0],
            "非 worldspace 覆盖 = origin + (base+覆盖)×scale"
        );
        // 覆盖槽 2（worldspace）⇒ 覆盖值就是绝对场景坐标
        let ov2: InstanceOverride =
            serde_json::from_str(r#"{"controlpoint2":"-42 88 0"}"#).unwrap();
        let got2 = ParticleSystem::new(preset(), origin, scale, &ov2, 1);
        assert_eq!(got2.cp[2], [-42.0, 88.0, 0.0], "worldspace 覆盖 = 绝对坐标");
        // 未覆盖的槽位不受影响
        assert_eq!(got2.cp[1], [1000.0, 500.0, 0.0]);
        // 未覆盖的槽位不受别的槽的覆盖影响（槽 2 被覆盖，故与基线不同）
        for i in [0usize, 1, 3, 4, 5, 6, 7] {
            assert_eq!(base.cp[i], got2.cp[i], "槽 {i} 不该被别的槽的覆盖影响");
        }
        assert_ne!(base.cp[2], got2.cp[2], "槽 2 被覆盖 ⇒ 必须与基线不同");
    }

    /// 覆盖**真的**把 `controlpointattract` 的吸引中心挪到配置推出的位置：粒子群被拉向覆盖点。
    /// （精确定位已由 `object_controlpoint_override_replaces_the_preset_position` 逐值断言；
    /// 这里验的是**行为**真的接通了 —— 无阻尼吸引子会来回摆，所以判「明显朝配置推出的方向移动
    /// 且更靠近配置推出的控制点」。）
    #[test]
    fn controlpointattract_pulls_toward_the_object_override_position() {
        let preset = || {
            serde_json::from_str::<ParticlePreset>(
                r#"{"controlpoint":[{"id":1,"offset":"0 0 0","flags":0}],
                    "emitter":[{"name":"sphererandom","origin":"0 0 0","directions":"1 1 0","distancemin":800,"distancemax":800,"rate":2000}],
                    "initializer":[{"name":"lifetimerandom","min":60,"max":60},{"name":"sizerandom","min":4,"max":4}],
                    "operator":[{"name":"controlpointattract","controlpoint":1,"origin":"0 0 0","scale":2000,"threshold":10000}],
                    "renderer":[{"name":"sprite"}],"maxcount":40}"#,
            )
            .unwrap()
        };
        let centroid = |ov: InstanceOverride| -> [f32; 3] {
            let mut ps = ParticleSystem::new(preset(), [0.0, 0.0, 0.0], [1.0, 1.0], &ov, 1);
            for _ in 0..90 {
                ps.update(1.0 / 30.0);
            }
            let n = ps.particles.len().max(1) as f32;
            let mut c = [0.0f32; 3];
            for p in &ps.particles {
                c[0] += p.pos[0] / n;
                c[1] += p.pos[1] / n;
                c[2] += p.pos[2] / n;
            }
            c
        };
        // 无覆盖 ⇒ 控制点在原点 (0,0)
        let c0 = centroid(InstanceOverride::default());
        // 覆盖 controlpoint1 = (1000, 600, 0)（非 worldspace；origin=0、scale=1 ⇒ 场景坐标 (1000,600)）
        let ov: InstanceOverride =
            serde_json::from_str(r#"{"controlpoint1":"1000 600 0"}"#).unwrap();
        let c1 = centroid(ov);
        let dist = |c: [f32; 3], cp: [f32; 2]| -> f32 {
            ((c[0] - cp[0]).powi(2) + (c[1] - cp[1]).powi(2)).sqrt()
        };
        assert!(
            dist(c1, [1000.0, 600.0]) < dist(c0, [1000.0, 600.0]),
            "覆盖后粒子群应更靠近配置推出的 (1000,600)：无覆盖 {c0:?} vs 覆盖 {c1:?}"
        );
        assert!(
            c1[0] - c0[0] > 500.0 && c1[1] - c0[1] > 300.0,
            "覆盖必须把粒子群往 +x/+y 明显拉开：{c0:?} → {c1:?}"
        );
        // 反证：把覆盖设到反侧 ⇒ 粒子群必须往反方向走
        let ov2: InstanceOverride =
            serde_json::from_str(r#"{"controlpoint1":"-1000 -600 0"}"#).unwrap();
        let c2 = centroid(ov2);
        assert!(
            c2[0] < -500.0 && c2[1] < -300.0,
            "反侧覆盖应把粒子群拉向 (−1000,−600)：实际 {c2:?}"
        );
    }

    // ── 遗留 2：算子 blend-in/out ─────────────────────────────────────────────────
    /// WE 官方文档的例子：Blend-in 0.2/0.4、Blend-out 0.6/0.8。
    #[test]
    fn blend_weight_ramps_in_then_out_over_the_lifetime() {
        let b = Blend {
            bin_s: 0.2,
            bin_e: 0.4,
            bout_s: 0.6,
            bout_e: 0.8,
        };
        assert_eq!(b.weight(0.0), 0.0);
        assert_eq!(b.weight(0.19), 0.0);
        assert!((b.weight(0.3) - 0.5).abs() < 1e-6, "淡入中点应 0.5，实际 {}", b.weight(0.3));
        assert_eq!(b.weight(0.5), 1.0, "窗口内满强度");
        assert!((b.weight(0.7) - 0.5).abs() < 1e-6, "淡出中点应 0.5，实际 {}", b.weight(0.7));
        assert_eq!(b.weight(0.9), 0.0);
    }

    /// 缺省 / 退化窗口 ⇒ 权重恒 1（= 旧行为，且 `blend_mul/add` 在 w≥1 时**逐位直通**）。
    #[test]
    fn blend_defaults_and_degenerate_windows_are_the_identity() {
        // 本机唯一命中：`2887537617` 的 `fireflies` oscillatealpha `{blendoutstart:1, blendoutend:1}`
        let op: Operator =
            serde_json::from_str(r#"{"name":"oscillatealpha","blendoutstart":1,"blendoutend":1}"#)
                .unwrap();
        let b = Blend::from_op(&op).expect("声明了 blend 字段 ⇒ 应有 Blend");
        for t in [0.0f32, 0.25, 0.5, 0.999] {
            assert_eq!(b.weight(t), 1.0, "s==e==1 在整个寿命内满强度（t={t}）");
        }
        let x = 0.1234567f32;
        assert_eq!(blend_mul(1.0, x).to_bits(), x.to_bits(), "w=1 必须逐位直通");
        assert_eq!(blend_add(1.0, x).to_bits(), x.to_bits(), "w=1 必须逐位直通");
        // 没有任何 blend 字段 ⇒ None（完全不碰）
        let none: Operator = serde_json::from_str(r#"{"name":"turbulence"}"#).unwrap();
        assert!(Blend::from_op(&none).is_none());
    }

    /// blend 真的改行为：带 blend-in 的 `oscillatealpha` 在寿命前段**不改变 alpha**。
    #[test]
    fn oscillatealpha_blend_in_keeps_alpha_at_base_early_in_life() {
        let preset = |extra: &str| {
            serde_json::from_str::<ParticlePreset>(&format!(
                r#"{{"emitter":[{{"name":"sphererandom","distancemin":0,"distancemax":1,"rate":600}}],
                    "initializer":[{{"name":"lifetimerandom","min":10,"max":10}},{{"name":"sizerandom","min":4,"max":4}}],
                    "operator":[{{"name":"oscillatealpha","frequencymax":0,"scalemin":0.1,"scalemax":0.1{extra}}}],
                    "renderer":[{{"name":"sprite"}}],"maxcount":8}}"#
            ))
            .unwrap()
        };
        // 顶点布局（见 `build` 的 push）：下标 16 = alpha
        let alpha_after_1s = |p: ParticlePreset| -> f32 {
            let mut ps = ParticleSystem::new(p, [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
            for _ in 0..30 {
                ps.update(1.0 / 30.0);
            }
            let mut v: Vec<[f32; 17]> = Vec::new();
            ps.build(&mut v);
            v.first().map(|r| r[16]).unwrap_or(-1.0)
        };
        let without = alpha_after_1s(preset(""));
        let with_blend = alpha_after_1s(preset(r#","blendinstart":0.1,"blendinend":0.9"#));
        assert!((without - 0.1).abs() < 0.02, "无 blend 时 alpha 应≈0.1，实际 {without}");
        assert!(with_blend > 0.9, "blend-in 尚未开始 ⇒ alpha 应≈1.0，实际 {with_blend}");
    }

    // ══════════════════════════════════════════════════════════════════════════════
    // `turbulentvelocityrandom`（本次真根因）：速度区间缺省 100/250 + `scale` 是**锥角**不是速度
    // ══════════════════════════════════════════════════════════════════════════════
    /// ⚠ `WE_PARTICLE_TVR` 是**进程级**环境变量，而 cargo test 是多线程的 ⇒ 凡是要动它
    /// 或读它的测试都要拿这把锁，否则会互相串味（legacy 测试会把别的测试也变成 legacy）。
    /// 用 `into_inner` 恢复中毒锁：某个 tvr 测试断言失败时，不该把其余测试一起带崩。
    static TVR_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    fn tvr_lock() -> std::sync::MutexGuard<'static, ()> {
        TVR_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 只有 `turbulentvelocityrandom` 一个初始化器的预设；`extra` 是它的附加字段。
    fn tvr_preset(extra: &str) -> ParticlePreset {
        serde_json::from_str(&format!(
            r#"{{
            "flags":0,
            "emitter":[{{"name":"boxrandom","directions":"1 1 0","distancemin":"-512 -256 0","distancemax":"512 256 0","rate":3000}}],
            "initializer":[{{"name":"turbulentvelocityrandom"{extra}}}],
            "operator":[{{"name":"movement"}}],
            "renderer":[{{"name":"sprite"}}],
            "material":"m.json","maxcount":256
        }}"#
        ))
        .unwrap()
    }

    /// 跑一帧、取第一颗粒子的速度（`rate` 很高 ⇒ 一定有线粒子）。
    fn tvr_first_velocity(p: ParticlePreset) -> [f32; 3] {
        let mut ps = ParticleSystem::new(p, [0.0, 0.0, 0.0], [1.0, 1.0], &InstanceOverride::default(), 1);
        ps.update(1.0 / 30.0);
        assert!(!ps.particles.is_empty(), "发射器没发射");
        ps.particles[0].vel
    }

    /// 缺省 `speedmin/speedmax` = **100 / 250**（两份参照逐值一致）。旧实现缺省 0 ⇒ 初速恒 0。
    #[test]
    fn turbulentvelocityrandom_defaults_to_100_250_speed() {
        let _g = tvr_lock();
        let vel = tvr_first_velocity(tvr_preset(r#","offset":-0.5,"scale":0.1"#));
        let sp = len3(vel);
        assert!((100.0..=250.0).contains(&sp), "缺省速度区间应是 100..250，实际 {sp}");
    }

    /// 显式 `speedmin/speedmax = 0` 与"键缺失"**语义不同**：显式 0 就是没有初速。
    #[test]
    fn turbulentvelocityrandom_honours_explicit_zero_speed() {
        let _g = tvr_lock();
        let vel = tvr_first_velocity(tvr_preset(r#","speedmin":0,"speedmax":0,"scale":0.1"#));
        assert!(len3(vel) < 1e-6, "显式 speedmin/max=0 必须保持 0，实际 {vel:?}");
    }

    /// `scale` **不是速度倍率**，而是方向锥角系数 ⇒ 改 `scale` 不改变速度大小。
    #[test]
    fn turbulentvelocityrandom_scale_is_not_a_speed_multiplier() {
        let _g = tvr_lock();
        for sc in ["0.1", "1.0"] {
            let sp = len3(tvr_first_velocity(tvr_preset(&format!(r#","scale":{sc}"#))));
            assert!(
                (100.0..=250.0).contains(&sp),
                "scale={sc} 时速度应仍落在缺省区间 100..250，实际 {sp}"
            );
        }
    }

    /// ★ `alphafade` 的 `fadeouttime` 是**归一化寿命位置**（三份参照一致：早期实现
    /// `AlphaFadeOperator`、linux-WE `createAlphaFadeOperator`、
    /// wallpaper-scene-renderer `alphafade` 一节），缺省 0.5 = 从半程开始淡出。
    /// 判据：寿命 3 s、age=2.75 ⇒ age01 = 11/12；缺省 fadeout 0.5 ⇒
    /// `(1−11/12)/(1−0.5) = 1/6`；显式 `fadeouttime:1` ⇒ **不淡出**（Gaze 的 ember
    /// 就是 1）；显式 `fadeouttime:0` ⇒ 从出生淡到死亡 ⇒ `1/12`。
    #[test]
    fn alphafade_thresholds_are_normalised_lifetime_positions() {
        let preset = |extra: &str| -> ParticlePreset {
            serde_json::from_str(&format!(
                r#"{{
                "emitter":[{{"name":"sphererandom","distancemax":0,"rate":60}}],
                "initializer":[{{"name":"lifetimerandom","min":3,"max":3}}],
                "operator":[{{"name":"alphafade","fadeintime":0.3{extra}}}],
                "renderer":[{{"name":"sprite"}}],
                "maxcount":1
            }}"#
            ))
            .unwrap()
        };
        let alpha_at = |extra: &str| -> f32 {
            let mut ps = ParticleSystem::new(
                preset(extra),
                [0.0, 0.0, 0.0],
                [1.0, 1.0],
                &InstanceOverride::default(),
                1,
            );
            ps.update(1.0 / 30.0);
            assert_eq!(ps.particles.len(), 1);
            ps.particles[0].age = 2.75;
            ps.particles[0].life = 3.0;
            let mut v = Vec::new();
            ps.build(&mut v);
            v[0][16]
        };
        let dflt = alpha_at("");
        assert!((dflt - 1.0 / 6.0).abs() < 1e-3, "缺省 fadeout=0.5 ⇒ alpha 应≈1/6，实际 {dflt}");
        let one = alpha_at(r#","fadeouttime":1"#);
        assert!((one - 1.0).abs() < 1e-3, "fadeouttime=1 ⇒ alpha 应=1（不淡出），实际 {one}");
        let zero = alpha_at(r#","fadeouttime":0"#);
        assert!((zero - 1.0 / 12.0).abs() < 1e-3, "fadeouttime=0 ⇒ alpha 应≈1/12，实际 {zero}");
    }

    /// `alphachange`：WE 2.8.42 与 sizechange 共用同一套缺省
    /// （startvalue=1 / endvalue=0 / starttime=0 / endtime=1），并在寿命比例上线性插值后
    /// **替换**出生 alpha（linux-WE `createAlphaChangeOperator` 同：`p.initial.alpha × multiplier`）。
    #[test]
    fn alphachange_uses_start_end_values_and_defaults() {
        let preset = |extra: &str| -> ParticlePreset {
            serde_json::from_str(&format!(
                r#"{{
                "emitter":[{{"name":"sphererandom","distancemax":0,"rate":60}}],
                "initializer":[{{"name":"lifetimerandom","min":4,"max":4}}],
                "operator":[{{"name":"alphachange"{extra}}}],
                "renderer":[{{"name":"sprite"}}],
                "maxcount":1
            }}"#
            ))
            .unwrap()
        };
        let alpha_at = |extra: &str, age: f32| -> f32 {
            let mut ps = ParticleSystem::new(
                preset(extra),
                [0.0, 0.0, 0.0],
                [1.0, 1.0],
                &InstanceOverride::default(),
                1,
            );
            ps.update(1.0 / 30.0);
            assert_eq!(ps.particles.len(), 1);
            ps.particles[0].age = age;
            ps.particles[0].life = 4.0;
            let mut v = Vec::new();
            ps.build(&mut v);
            v[0][16]
        };
        // 缺省 1 → 0，整个寿命线性。终点 alpha=0 会被 build 的 `a <= 0.001` 跳过，
        // 所以在 97.5% 寿命处验证（=0.025）。
        assert!((alpha_at("", 0.0) - 1.0).abs() < 1e-3);
        assert!((alpha_at("", 2.0) - 0.5).abs() < 1e-3);
        assert!((alpha_at("", 3.9) - 0.025).abs() < 1e-3);
        // 显式窗口 [0.1, 0.3] 里 t=0.2 ⇒ 0.2..0.8 的中点 0.5。
        let a = alpha_at(
            r#","starttime":0.1,"endtime":0.3,"startvalue":0.2,"endvalue":0.8"#,
            0.8,
        );
        assert!((a - 0.5).abs() < 1e-3, "t=0.2 ⇒ 0.5，实际 {a}");
    }

    /// WE 2.8.42 的 random initializer 缺省区间（对照实际行为）：
    /// lifetimerandom 0..1、alpharandom 0.05..1、sizerandom 2D 0.001..1（exponent 都是 1）。
    #[test]
    fn random_initializer_defaults_match_we() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","distancemax":0,"rate":60}],
            "initializer":[{"name":"lifetimerandom"},{"name":"alpharandom"},{"name":"sizerandom"}],
            "renderer":[{"name":"sprite"}],
            "maxcount":1
        }"#,
        )
        .unwrap();
        let mut ps = ParticleSystem::new(
            preset,
            [0.0, 0.0, 0.0],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        );
        ps.update(1.0 / 30.0);
        let p = &ps.particles[0];
        assert!(
            (0.0..=1.0).contains(&p.life),
            "lifetimerandom 缺省 0..1，实际 {}",
            p.life
        );
        assert!(
            (0.05..=1.0).contains(&p.alpha0),
            "alpharandom 缺省 0.05..1，实际 {}",
            p.alpha0
        );
        assert!(
            p.size <= 0.5,
            "sizerandom 缺省 0.001..1（÷2），实际 {}",
            p.size
        );
    }

    /// `velocityrandom` 在缺 min/max
    /// 时写入标量 **0.1 / 0.2**（旧默认 0/0 是错的）。只写 `velocityrandom` 名、
    /// 不写范围时，三轴初速都应落在 0.1..0.2。
    #[test]
    fn velocityrandom_defaults_match_windows() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","distancemax":0,"rate":60}],
            "initializer":[{"name":"lifetimerandom","min":10,"max":10},
                           {"name":"velocityrandom"}],
            "renderer":[{"name":"sprite"}],
            "maxcount":1
        }"#,
        )
        .unwrap();
        let mut ps = ParticleSystem::new(
            preset,
            [0.0, 0.0, 0.0],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        );
        ps.update(1.0 / 30.0);
        let p = &ps.particles[0];
        for i in 0..3 {
            assert!(
                (0.1..=0.2).contains(&p.vel[i]),
                "velocityrandom 缺省 0.1..0.2，第 {i} 轴 = {}",
                p.vel[i]
            );
        }
    }

    /// `mapsequencebetweencontrolpoints`：粒子按序号均匀摆在 CP0→CP1 之间，速度清零。
    #[test]
    fn mapsequencebetween_places_particles_along_the_line() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","distancemax":0,"rate":30}],
            "initializer":[{"name":"lifetimerandom","min":10,"max":10},
                           {"name":"velocityrandom","min":"0 10 0","max":"0 10 0"},
                           {"name":"mapsequencebetweencontrolpoints","count":8,
                            "controlpointstart":0,"controlpointend":1}],
            "controlpoint":[{"id":0,"offset":"0 0 0"},{"id":1,"offset":"210 0 0"}],
            "renderer":[{"name":"sprite"}],
            "maxcount":8
        }"#,
        )
        .unwrap();
        let mut ps = ParticleSystem::new(
            preset,
            [0.0, 0.0, 0.0],
            [1.0, 1.0],
            &InstanceOverride::default(),
            8,
        );
        for i in 0..8 {
            ps.update(1.0 / 30.0);
            assert_eq!(ps.particles.len(), i + 1);
        }
        for (i, p) in ps.particles.iter().enumerate() {
            let want = i as f32 * 30.0;
            assert!((p.pos[0] - want).abs() < 1e-3, "第 {i} 颗应在 x={want}，实际 {}", p.pos[0]);
            assert_eq!(p.vel, [0.0, 0.0, 0.0], "mapsequence 后速度应清零");
        }
    }

    /// `collisionbox`：逐轴压回盒体并反射该轴速度（其它轴不受影响）。
    #[test]
    fn collisionbox_bounces_per_axis() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","distancemax":0,"rate":60}],
            "initializer":[{"name":"lifetimerandom","min":10,"max":10}],
            "operator":[{"name":"collisionbox","halfsize":"100 100 100","restitution":1}],
            "renderer":[{"name":"sprite"}],
            "maxcount":1
        }"#,
        )
        .unwrap();
        let mut ps = ParticleSystem::new(
            preset,
            [0.0, 0.0, 0.0],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        );
        ps.update(1.0 / 30.0);
        ps.particles[0].pos = [150.0, 50.0, 0.0];
        ps.particles[0].vel = [10.0, 0.0, 0.0];
        ps.update(1.0 / 30.0);
        let p = &ps.particles[0];
        assert!((p.pos[0] - 100.0).abs() < 1e-3, "x 应压到 100，实际 {}", p.pos[0]);
        assert!((p.pos[1] - 50.0).abs() < 1e-3, "y 不应受影响，实际 {}", p.pos[1]);
        assert!((p.vel[0] + 10.0).abs() < 1e-3, "x 速度应反射为 -10，实际 {}", p.vel[0]);
    }

    /// `collisionsphere`：推出球面并按 slide 去掉法向速度。
    #[test]
    fn collisionsphere_pushes_out_and_slides() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","distancemax":0,"rate":60}],
            "initializer":[{"name":"lifetimerandom","min":10,"max":10}],
            "operator":[{"name":"collisionsphere","origin":"0 0 0","collisionbehavior":"slide"}],
            "renderer":[{"name":"sprite"}],
            "maxcount":1
        }"#,
        )
        .unwrap();
        let mut ps = ParticleSystem::new(
            preset,
            [0.0, 0.0, 0.0],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        );
        ps.update(1.0 / 30.0);
        ps.particles[0].pos = [50.0, 0.0, 0.0];
        ps.particles[0].vel = [-10.0, 0.0, 0.0];
        ps.update(1.0 / 30.0);
        let p = &ps.particles[0];
        assert!((p.pos[0] - 100.0).abs() < 1e-3, "应推到半径 100，实际 {}", p.pos[0]);
        assert!(p.vel[0].abs() < 1e-3, "slide 应去掉法向速度，实际 {:?}", p.vel);
    }

    /// `collisionplane`：压回平面并按 bouncefactor 反射。
    #[test]
    fn collisionplane_reflects_with_bouncefactor() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","distancemax":0,"rate":60}],
            "initializer":[{"name":"lifetimerandom","min":10,"max":10}],
            "operator":[{"name":"collisionplane","plane":"0 1 0 0","distance":-200,"bouncefactor":0.7}],
            "renderer":[{"name":"sprite"}],
            "maxcount":1
        }"#,
        )
        .unwrap();
        let mut ps = ParticleSystem::new(
            preset,
            [0.0, 0.0, 0.0],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        );
        ps.update(1.0 / 30.0);
        ps.particles[0].pos = [0.0, -300.0, 0.0];
        ps.particles[0].vel = [0.0, -10.0, 0.0];
        ps.update(1.0 / 30.0);
        let p = &ps.particles[0];
        assert!((p.pos[1] + 200.0).abs() < 1e-3, "应压到 y=-200，实际 {}", p.pos[1]);
        assert!((p.vel[1] - 7.0).abs() < 1e-3, "bounce 0.7 ⇒ +7，实际 {}", p.vel[1]);
    }

    /// `remapinitialvalue`：按到控制点的距离把初始颜色/大小映射到输出区间。
    #[test]
    fn remapinitialvalue_maps_distance_to_color() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","distancemax":0,"rate":60}],
            "initializer":[{"name":"lifetimerandom","min":10,"max":10},
                           {"name":"remapinitialvalue","input":"distancetocontrolpoint",
                            "inputcontrolpoint0":1,"inputrangemax":300,"operation":"remap",
                            "output":"color","outputrangemin":"0 0 1","outputrangemax":"1 0 0"}],
            "controlpoint":[{"id":0,"offset":"0 0 0"},{"id":1,"offset":"200 0 0"}],
            "renderer":[{"name":"sprite"}],
            "maxcount":1
        }"#,
        )
        .unwrap();
        let mut ps = ParticleSystem::new(
            preset,
            [0.0, 0.0, 0.0],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        );
        ps.update(1.0 / 30.0);
        let c = ps.particles[0].color;
        // dist=200 / 300 ⇒ t=2/3 ⇒ (2/3, 0, 1/3)。
        assert!((c[0] - 2.0 / 3.0).abs() < 1e-3, "red 应≈2/3，实际 {c:?}");
        assert!(c[1].abs() < 1e-6);
        assert!((c[2] - 1.0 / 3.0).abs() < 1e-3, "blue 应≈1/3，实际 {c:?}");
    }

    /// `colorlist`：从 `colors` 调色板里取色，0..255 写法自动归一化。
    #[test]
    fn colorlist_picks_from_palette() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","distancemax":0,"rate":60}],
            "initializer":[{"name":"lifetimerandom","min":10,"max":10},
                           {"name":"colorlist","colors":["0 0 1"]}],
            "renderer":[{"name":"sprite"}],
            "maxcount":1
        }"#,
        )
        .unwrap();
        let mut ps = ParticleSystem::new(
            preset,
            [0.0, 0.0, 0.0],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        );
        ps.update(1.0 / 30.0);
        let c = ps.particles[0].color;
        assert!(c[0].abs() < 1e-6 && c[1].abs() < 1e-6 && (c[2] - 1.0).abs() < 1e-6, "应为蓝色，实际 {c:?}");
    }

    /// `hsvcolorrandom`：色相按归一化 0..1 处理，HSV→RGB 结果写进出生色。
    #[test]
    fn hsvcolorrandom_converts_normalised_hue() {
        assert_eq!(hsv_to_rgb(0.0, 1.0, 1.0), [1.0, 0.0, 0.0]);
        let [r, g, b] = hsv_to_rgb(1.0 / 3.0, 1.0, 1.0);
        assert!(r.abs() < 1e-6 && (g - 1.0).abs() < 1e-6 && b.abs() < 1e-6);
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","distancemax":0,"rate":60}],
            "initializer":[{"name":"lifetimerandom","min":10,"max":10},
                           {"name":"hsvcolorrandom","huemin":0,"huemax":0,"huesteps":0,
                            "saturationmin":1,"saturationmax":1,"valuemin":1,"valuemax":1}],
            "renderer":[{"name":"sprite"}],
            "maxcount":1
        }"#,
        )
        .unwrap();
        let mut ps = ParticleSystem::new(
            preset,
            [0.0, 0.0, 0.0],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        );
        ps.update(1.0 / 30.0);
        let c = ps.particles[0].color;
        assert!(
            (c[0] - 1.0).abs() < 1e-4 && c[1].abs() < 1e-4 && c[2].abs() < 1e-4,
            "hue=0/sat=1/val=1 应为红色，实际 {c:?}"
        );
    }

    /// `positionoffsetrandom`：抖动上限 `distance×0.02`，且沿 CP0→CP1 的分量被投影掉。
    #[test]
    fn positionoffsetrandom_is_perpendicular_to_control_point_line() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","distancemax":0,"rate":60}],
            "initializer":[{"name":"lifetimerandom","min":10,"max":10},
                           {"name":"positionoffsetrandom","distance":100,"scale":0,"timescale":10}],
            "controlpoint":[{"id":0,"offset":"0 0 0"},{"id":1,"offset":"200 0 0"}],
            "renderer":[{"name":"sprite"}],
            "maxcount":1
        }"#,
        )
        .unwrap();
        let mut ps = ParticleSystem::new(
            preset,
            [0.0, 0.0, 0.0],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        );
        ps.update(1.0 / 30.0);
        let p = &ps.particles[0];
        assert!(p.pos[0].abs() < 1e-3, "沿 CP 线方向的分量应被投影掉，实际 {}", p.pos[0]);
        let r = (p.pos[1] * p.pos[1] + p.pos[2] * p.pos[2]).sqrt();
        assert!(r <= 2.0001, "抖动上限 distance×0.02=2，实际 {r}");
    }

    /// `maintaindistancebetweencontrolpoints`：把沿 CP0→CP1 的投影夹在线段内。
    #[test]
    fn maintaindistancebetweencontrolpoints_clamps_only_along_line() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","distancemax":0,"rate":60}],
            "initializer":[{"name":"lifetimerandom","min":10,"max":10}],
            "operator":[{"name":"maintaindistancebetweencontrolpoints"}],
            "controlpoint":[{"id":0,"offset":"0 0 0"},{"id":1,"offset":"200 0 0"}],
            "renderer":[{"name":"sprite"}],
            "maxcount":1
        }"#,
        )
        .unwrap();
        let mut ps = ParticleSystem::new(
            preset,
            [0.0, 0.0, 0.0],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        );
        ps.update(1.0 / 30.0);
        ps.particles[0].pos = [300.0, 50.0, 0.0];
        ps.particles[0].vel = [0.0, 0.0, 0.0];
        ps.update(1.0 / 30.0);
        let p = &ps.particles[0];
        assert!((p.pos[0] - 200.0).abs() < 1e-3, "沿线段应夹到 x=200，实际 {}", p.pos[0]);
        assert!((p.pos[1] - 50.0).abs() < 1e-3, "垂直偏移必须保留，实际 {}", p.pos[1]);
    }

    /// `maintaindistancetocontrolpoint`：variablestrength=0 时硬贴到球面。
    #[test]
    fn maintaindistancetocontrolpoint_snaps_to_sphere() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","distancemax":0,"rate":60}],
            "initializer":[{"name":"lifetimerandom","min":10,"max":10}],
            "operator":[{"name":"maintaindistancetocontrolpoint","controlpoint":0,
                         "distance":100,"variablestrength":0}],
            "renderer":[{"name":"sprite"}],
            "maxcount":1
        }"#,
        )
        .unwrap();
        let mut ps = ParticleSystem::new(
            preset,
            [0.0, 0.0, 0.0],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        );
        ps.update(1.0 / 30.0);
        ps.particles[0].pos = [50.0, 0.0, 0.0];
        ps.particles[0].vel = [0.0, 0.0, 0.0];
        ps.update(1.0 / 30.0);
        let p = &ps.particles[0];
        assert!((p.pos[0] - 100.0).abs() < 1e-3, "x 应贴到 100，实际 {}", p.pos[0]);
        assert!(p.pos[1].abs() < 1e-3 && p.pos[2].abs() < 1e-3);
    }

    /// `reducemovementnearcontrolpoint`：控制点附近按 `1/(1+reduction·dt)` 降速。
    #[test]
    fn reducemovementnearcontrolpoint_slows_particles() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","distancemax":0,"rate":60}],
            "initializer":[{"name":"lifetimerandom","min":10,"max":10}],
            "operator":[{"name":"reducemovementnearcontrolpoint","controlpoint":0,
                         "distanceinner":0,"distanceouter":100,"reductioninner":10}],
            "renderer":[{"name":"sprite"}],
            "maxcount":1
        }"#,
        )
        .unwrap();
        let mut ps = ParticleSystem::new(
            preset,
            [0.0, 0.0, 0.0],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        );
        ps.update(1.0 / 30.0);
        ps.particles[0].pos = [0.0, 0.0, 0.0];
        ps.particles[0].vel = [100.0, 0.0, 0.0];
        ps.update(1.0 / 30.0);
        let sp = len3(ps.particles[0].vel);
        let want = 100.0 / (1.0 + 10.0 / 30.0);
        assert!((sp - want).abs() < 1e-2, "应≈{want}，实际 {sp}");
    }

    /// `capvelocity`：速度模钳到 `maxspeed`；blend 窗口外不生效。
    #[test]
    fn capvelocity_clamps_speed() {
        let preset = |blend: &str| -> ParticlePreset {
            serde_json::from_str(&format!(
                r#"{{
                "emitter":[{{"name":"sphererandom","distancemax":0,"rate":60}}],
                "initializer":[{{"name":"lifetimerandom","min":10,"max":10}}],
                "operator":[{{"name":"capvelocity","maxspeed":50{blend}}}],
                "renderer":[{{"name":"sprite"}}],
                "maxcount":1
            }}"#
            ))
            .unwrap()
        };
        let mut ps = ParticleSystem::new(
            preset(""),
            [0.0, 0.0, 0.0],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        );
        ps.update(1.0 / 30.0);
        assert_eq!(ps.particles.len(), 1);
        ps.particles[0].vel = [1000.0, 0.0, 0.0];
        ps.update(1.0 / 30.0);
        let sp = len3(ps.particles[0].vel);
        assert!((sp - 50.0).abs() < 1e-3, "速度应钳到 50，实际 {sp}");
        // blend-in 结束前（t < 0.5）钳制不生效。
        let mut ps = ParticleSystem::new(
            preset(r#","blendinstart":0.5,"blendinend":0.5"#),
            [0.0, 0.0, 0.0],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        );
        ps.update(1.0 / 30.0);
        ps.particles[0].vel = [1000.0, 0.0, 0.0];
        ps.update(1.0 / 30.0);
        let sp = len3(ps.particles[0].vel);
        assert!(sp > 900.0, "blend 窗口外不应钳制，实际 {sp}");
    }

    /// `exponent` 必须真正参与单值随机：`t = rand^exponent` 再 lerp。
    /// 旧实现把该字段解析了却从不使用 ⇒ Gaze emberglow 的 exponent 2 失效。
    #[test]
    fn single_random_applies_exponent_before_lerp() {
        let mut a = Rng(12345);
        let t = a.f();
        let mut b = Rng(12345);
        let got = rand_exp(&mut b, 0.1, 0.2, 2.0);
        let want = 0.1 + 0.1 * t * t;
        assert!((got - want).abs() < 1e-6, "exponent=2 ⇒ 应 {want}，实际 {got}");
        // 缺失/非正 exponent ⇒ 1（逐位等同旧的 range）。
        let mut c = Rng(12345);
        let mut d = Rng(12345);
        assert_eq!(rand_exp(&mut c, -3.0, 7.0, 0.0), d.range(-3.0, 7.0));
    }

    /// 方向：`angle*scale*0.5 + offset` 绕 `right` 轴偏转；`scale=0.1` ⇒ 只在 `forward` 附近 ±0.05π。
    #[test]
    fn turbulentvelocityrandom_direction_stays_inside_the_scale_cone() {
        let _g = tvr_lock();
        let u = unit3(tvr_first_velocity(tvr_preset(r#","scale":0.1"#)), [0.0, 0.0, 1.0]);
        let cos = dot3(u, [0.0, 1.0, 0.0]);
        assert!(cos > 0.9, "缺省 forward=(0,1,0) ⇒ 方向应基本朝上，实际 {u:?}");
        assert!(
            cos >= (0.05 * std::f32::consts::PI).cos() - 1e-3,
            "方向跑出 scale 锥角：cos={cos}"
        );
    }

    /// `offset` 是绕 `right` 轴的偏转角（早期实现 `AngleAxis(angle*scale*0.5 + offset, normal)`）。
    #[test]
    fn turbulentvelocityrandom_offset_rotates_about_the_right_axis() {
        let _g = tvr_lock();
        // offset=-π/2、forward=(0,1,0)、normal=(0,0,1) ⇒ 方向转到 +x
        // （Rodrigues `v' = v cosθ + (n×v) sinθ + n(n·v)(1-cosθ)`，θ=-π/2、n×v=(-1,0,0) ⇒ (+1,0,0)；
        // 与 Eigen 的 `AngleAxisf(θ, n) * v` 同号）。
        let u = unit3(
            tvr_first_velocity(tvr_preset(&format!(
                r#","offset":{}"#,
                -std::f32::consts::FRAC_PI_2
            ))),
            [0.0, 0.0, 1.0],
        );
        assert!(u[0] > 0.9, "应转到 +x 方向，实际 {u:?}");
    }

    /// `right` 与 `forward` **平行**时旋转轴退化 ⇒ 方向仍是 `forward`（`2481886649` 的 ember.json
    /// 就写了 `right "0 1 0"`，与缺省 forward 平行）。
    #[test]
    fn turbulentvelocityrandom_parallel_right_keeps_the_forward_direction() {
        let _g = tvr_lock();
        let u = unit3(
            tvr_first_velocity(tvr_preset(r#","offset":-0.5,"scale":0.1,"right":"0 1 0""#)),
            [0.0, 0.0, 1.0],
        );
        assert!(u[1] > 0.99, "right∥forward ⇒ 方向应保持 forward=(0,1,0)，实际 {u:?}");
    }

    /// `WE_PARTICLE_TVR=legacy` 逐项回旧语义（缺省 0 ⇒ 无初速）——A/B 自证。
    #[test]
    fn turbulentvelocityrandom_legacy_switch_restores_the_zero_speed_behaviour() {
        let _g = tvr_lock();
        std::env::set_var("WE_PARTICLE_TVR", "legacy");
        let vel = tvr_first_velocity(tvr_preset(r#","offset":-0.5,"scale":0.1"#));
        std::env::remove_var("WE_PARTICLE_TVR");
        assert!(len3(vel) < 1e-6, "legacy 口径下应无初速，实际 {vel:?}");
    }

    /// 端到端：`ember.json` 的形状（发射盒在画布下方）+ 初速 ⇒ 10 秒内粒子必须升进画布。
    /// 这一条同时是"整层在画布外"这个现象的单测化：`legacy` 口径下仍然出不来。
    #[test]
    fn ember_like_preset_drifts_upward_into_the_canvas() {
        let _g = tvr_lock();
        let ember_like = || -> ParticlePreset {
            serde_json::from_str(
                r#"{
                "flags":0,
                "emitter":[{"name":"boxrandom","directions":"1 0.1 0","distancemax":"512 256 0","rate":10}],
                "initializer":[
                    {"name":"lifetimerandom","min":3,"max":5},
                    {"name":"sizerandom","min":50,"max":200},
                    {"name":"colorrandom","min":"255 143 102","max":"255 218 108"},
                    {"name":"turbulentvelocityrandom","offset":-0.5,"scale":0.1}
                ],
                "operator":[{"name":"movement","gravity":"0 0 0"},
                            {"name":"alphafade","fadeintime":0.1,"fadeouttime":1}],
                "renderer":[{"name":"spritetrail","length":0.007}],
                "material":"m.json","maxcount":40,"starttime":0
            }"#,
            )
            .unwrap()
        };
        // 发射原点 y=-124（`2961776805` 的 Ember 实测原点是 -124.16 / -52.55），画布 y∈[0,1620]
        let top = |legacy: bool| -> f32 {
            if legacy {
                std::env::set_var("WE_PARTICLE_TVR", "legacy");
            }
            let mut ps = ParticleSystem::new(
                ember_like(),
                [1025.0, -124.0, 0.0],
                [0.955, 0.955],
                &InstanceOverride::default(),
                1,
            );
            for _ in 0..300 {
                ps.update(1.0 / 30.0);
            }
            if legacy {
                std::env::remove_var("WE_PARTICLE_TVR");
            }
            ps.particles.iter().map(|p| p.pos[1]).fold(f32::MIN, f32::max)
        };
        let hi = top(false);
        let hi_legacy = top(true);
        assert!(hi > 0.0, "修复后 10 秒内粒子最高点应进入画布 (y>0)，实际 {hi}");
        assert!(hi_legacy < 0.0, "legacy 口径应仍停在画布下方，实际 {hi_legacy}");
    }

    /// `rot_about` 的代数性质：0 角是恒等、绕 z 转 90° 把 +y 送到 -x。
    #[test]
    fn rot_about_matches_rodrigues_for_identity_and_right_angle() {
        let v = [0.0f32, 1.0, 0.0];
        let k = [0.0f32, 0.0, 1.0];
        let same = rot_about(v, k, 0.0);
        assert!((same[1] - 1.0).abs() < 1e-6 && same[0].abs() < 1e-6, "{same:?}");
        let q = rot_about(v, k, std::f32::consts::FRAC_PI_2);
        assert!((q[0].abs() - 1.0).abs() < 1e-6 && q[1].abs() < 1e-6, "{q:?}");
    }

    /// `unit3` 对零向量退回 fallback（参照实现都这么兜底）。
    #[test]
    fn unit3_falls_back_for_a_zero_vector() {
        assert_eq!(unit3([0.0, 0.0, 0.0], [0.0, 1.0, 0.0]), [0.0, 1.0, 0.0]);
        assert!((unit3([3.0, 4.0, 0.0], [0.0; 3])[1] - 0.8).abs() < 1e-6);
    }

    /// 慢帧（内核转储时实测每圈 222.5 ms）**不许丢物理时间**。
    /// 以前 `update` 把 `dt` 再夹到 0.1 s，24 × 0.25 s 的慢帧序列只把
    /// 粒子推到 2.4 s（40%）；现在照单全收（与主循环同一只钟），
    /// 结果要与等时长的 1/60 序列在位置/岁数上一致（判据 ≤5%）。
    #[test]
    fn slow_frame_keeps_particle_time_and_matches_60fps() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"boxrandom","origin":"0 0 0","directions":"1 1 0","distancemin":0,"distancemax":1,"rate":60}],
            "initializer":[{"name":"lifetimerandom","min":5,"max":5},{"name":"sizerandom","min":100,"max":100},
                           {"name":"velocityrandom","min":"300 0 0","max":"300 0 0"}],
            "operator":[{"name":"movement","gravity":"0 -200 0","drag":0}],
            "renderer":[{"name":"sprite"}],
            "maxcount":200
        }"#,
        )
        .unwrap();
        let mk = || {
            ParticleSystem::new(
                preset.clone(),
                [0.0, 0.0, 0.0],
                [1.0, 1.0],
                &InstanceOverride::default(),
                7,
            )
        };
        let (mut slow, mut fast) = (mk(), mk());
        // 4 圈 × 0.25 s = 1.0 s（= 实测的慢帧量级）
        for _ in 0..4 {
            slow.update(0.25);
        }
        for _ in 0..60 {
            fast.update(1.0 / 60.0);
        }
        assert!((slow.time - 1.0).abs() < 1e-4, "慢帧必须走满 1.0 s，实际 {}", slow.time);
        assert!((fast.time - 1.0).abs() < 1e-4);
        assert!(slow.particles.len() > 20, "要够多粒子做统计，实际 {}", slow.particles.len());
        let mean = |ps: &ParticleSystem| {
            let n = ps.particles.len() as f32;
            let (mut px, mut py, mut age) = (0.0f32, 0.0f32, 0.0f32);
            for p in &ps.particles {
                px += p.pos[0];
                py += p.pos[1];
                age += p.age;
            }
            (px / n, py / n, age / n)
        };
        let (sx, sy, sa) = mean(&slow);
        let (fx, fy, fa) = mean(&fast);
        let scale = fx.abs().max(1.0);
        let dx = (sx - fx).abs() / scale;
        let dy = (sy - fy).abs() / fy.abs().max(1.0);
        let da = (sa - fa).abs() / fa.max(1e-3);
        assert!(dx < 0.05, "x 位置偏差 {:.3}% 超 5%", dx * 100.0);
        assert!(dy < 0.05, "y 位置偏差 {:.3}% 超 5%", dy * 100.0);
        assert!(da < 0.05, "平均岁数偏差 {:.3}% 超 5%", da * 100.0);
    }

    /// 参考口径（1/30 s 一步）**必须还是"一步"**：慢帧子步改造不许改变默认像素。
    /// 判据是**逐位**相等：`update(1/30)` 与 `step(1/30)` 的状态（时间/粒子数/首粒子/末粒子）
    /// 完全相同。
    #[test]
    fn single_step_path_is_bit_identical_to_step() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","origin":"0 0 0","directions":"1 1 0","distancemin":0,"distancemax":5,"rate":90}],
            "initializer":[{"name":"lifetimerandom","min":3,"max":3},{"name":"sizerandom","min":50,"max":50},
                           {"name":"velocityrandom","min":"100 20 0","max":"100 20 0"}],
            "operator":[{"name":"movement","gravity":"0 -300 0","drag":0.1}],
            "renderer":[{"name":"sprite"}],
            "maxcount":64
        }"#,
        )
        .unwrap();
        let mk = || {
            ParticleSystem::new(
                preset.clone(),
                [10.0, 20.0, 0.0],
                [1.0, 1.0],
                &InstanceOverride::default(),
                11,
            )
        };
        let (mut a, mut b) = (mk(), mk());
        for _ in 0..20 {
            a.update(1.0 / 30.0);
            b.step(1.0 / 30.0);
        }
        assert_eq!(a.time.to_bits(), b.time.to_bits(), "时间必须逐位相同");
        assert_eq!(a.particles.len(), b.particles.len());
        for (pa, pb) in a.particles.iter().zip(b.particles.iter()) {
            assert_eq!(pa.pos[0].to_bits(), pb.pos[0].to_bits());
            assert_eq!(pa.pos[1].to_bits(), pb.pos[1].to_bits());
            assert_eq!(pa.vel[1].to_bits(), pb.vel[1].to_bits());
            assert_eq!(pa.age.to_bits(), pb.age.to_bits());
        }
    }

    /// 上限仍与主循环一致：单圈再长也只吃 0.25 s（不能让"卡 10 秒"变成一步跳完）。
    #[test]
    fn update_still_clamps_a_huge_frame() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","origin":"0 0 0","directions":"1 1 0","distancemin":0,"distancemax":1,"rate":30}],
            "initializer":[{"name":"lifetimerandom","min":9,"max":9},{"name":"sizerandom","min":10,"max":10}],
            "renderer":[{"name":"sprite"}],
            "maxcount":32
        }"#,
        )
        .unwrap();
        let mut ps = ParticleSystem::new(
            preset,
            [0.0, 0.0, 0.0],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        );
        ps.update(10.0);
        assert!((ps.time - 0.25).abs() < 1e-6, "10 s 的一圈必须夹到 0.25 s，实际 {}", ps.time);
        ps.update(-1.0);
        assert!((ps.time - 0.25).abs() < 1e-6, "负 dt 不许倒退");
    }

    // ── rope / ropetrail（WE 官方 `genericropeparticle` 的非几何-shader 路径）──

    fn rope_preset(renderer: &str) -> ParticlePreset {
        serde_json::from_str(&format!(
            r#"{{
            "emitter":[{{"name":"sphererandom","origin":"0 0 0","directions":"1 1 0","distancemin":0,"distancemax":1,"rate":120}}],
            "initializer":[{{"name":"lifetimerandom","min":9,"max":9}},{{"name":"sizerandom","min":10,"max":10}}],
            "renderer":[{renderer}],
            "maxcount":32
        }}"#
        ))
        .unwrap()
    }

    fn mk_rope_particle(seq: u64, pos: [f32; 3], size: f32) -> Particle {
        Particle {
            pos,
            vel: [0.0; 3],
            birth_vel: [0.0; 3],
            birth_pos: pos,
            age: 0.5,
            life: 1.0,
            size,
            color: [1.0, 0.8, 0.6],
            alpha0: 1.0,
            phase: 0.0,
            freq: 0.0,
            rot: [0.0; 3],
            ang_vel: [0.0; 3],
            alpha_freq: 0.0,
            alpha_phase: 0.0,
            rand: 0.5,
            size_freq: 0.0,
            size_phase: 0.0,
            seq,
            id: seq,
            event_parent: 0,
        }
    }

    /// 渲染器解析：`rope` subdivision 缺省 3；`ropetrail` subdivision 强制 1、
    /// segments 缺省 4、采样间隔 = length/segments（早期实现）。
    #[test]
    fn rope_renderer_defaults_match_owe() {
        let p = rope_preset(r#"{"name":"rope"}"#);
        let r = p.rope().expect("rope 渲染器");
        assert_eq!(r.kind, RopeKind::Rope);
        assert_eq!(r.subdivision, 3);

        let p = rope_preset(r#"{"name":"rope","subdivision":0}"#);
        assert_eq!(p.rope().unwrap().subdivision, 0);

        let p = rope_preset(r#"{"name":"ropetrail","length":0.2}"#);
        let r = p.rope().expect("ropetrail 渲染器");
        assert_eq!(r.kind, RopeKind::RopeTrail);
        assert_eq!(r.segments, 4, "segments 缺省 4");
        assert!((r.interval - 0.05).abs() < 1e-6, "interval = 0.2/4");
        assert_eq!(r.subdivision, 1, "ropetrail 的 subdivision 强制 1");

        let p = rope_preset(r#"{"name":"ropetrail","length":0.5,"segments":6}"#);
        let r = p.rope().unwrap();
        assert_eq!(r.segments, 6);
        assert!((r.interval - 0.5 / 6.0).abs() < 1e-6);
        assert!(p.trail().is_none(), "ropetrail 不是 spritetrail");
    }

    /// `rope`：同一条序列的粒子按出生序连成 `n-1` 个绳段（每段 6 顶点）；
    /// 有 `sequence_count` 时按 `seq / count` 分组，组间不连（早期实现同款）。
    #[test]
    fn rope_builds_one_quad_per_segment_and_honors_sequence_groups() {
        let mut ps = ParticleSystem::new(
            rope_preset(r#"{"name":"rope"}"#),
            [0.0; 3],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        );
        ps.set_quad_scale([1.0, 1.0], 1.0);
        ps.particles = (0..4)
            .map(|i| mk_rope_particle(i, [i as f32 * 10.0, 0.0, 0.0], 10.0))
            .collect();

        let mut out = Vec::new();
        ps.build(&mut out);
        assert_eq!(out.len(), 3 * 6, "4 颗粒子 = 3 段 = 18 顶点");
        assert!(out.iter().flatten().all(|v| v.is_finite()), "顶点必须全部有限");

        // 两两分组：{0,1}、{2,3} ⇒ 每段 1 个四边形。
        ps.rope.as_mut().unwrap().sequence_count = Some(2);
        out.clear();
        ps.build(&mut out);
        assert_eq!(out.len(), 2 * 6, "分组后组间不连：2 段");

        // 单颗粒子：没有绳段。
        ps.particles.truncate(1);
        out.clear();
        ps.build(&mut out);
        assert!(out.is_empty(), "不足两颗粒子不产生绳段");
    }

    /// `TrailHist` 的环形索引：0 = 最老、len-1 = 最新（早期实现 `TrailHistoryAttribute::At`）。
    #[test]
    fn trail_history_ring_orders_samples_old_to_new() {
        let mut h = TrailHist::new(3, [0.0, 0.0, 0.0]);
        h.push([1.0, 0.0, 0.0]);
        h.push([2.0, 0.0, 0.0]);
        h.push([3.0, 0.0, 0.0]);
        assert_eq!(h.at(0), [1.0, 0.0, 0.0], "逻辑 0 = 最老");
        assert_eq!(h.at(1), [2.0, 0.0, 0.0]);
        assert_eq!(h.at(2), [3.0, 0.0, 0.0], "逻辑 len-1 = 最新");
        h.push([4.0, 0.0, 0.0]);
        assert_eq!(h.at(0), [2.0, 0.0, 0.0], "环形覆盖最老样本");
    }

    /// `ropetrail`：每颗粒子的历史产生 `segments` 个绳段（早期实现 `GenRopeTrailSegments`）。
    #[test]
    fn ropetrail_builds_segments_from_history() {
        let mut ps = ParticleSystem::new(
            rope_preset(r#"{"name":"ropetrail","length":0.2,"segments":4}"#),
            [0.0; 3],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        );
        ps.set_quad_scale([1.0, 1.0], 1.0);
        ps.particles = vec![mk_rope_particle(0, [40.0, 0.0, 0.0], 10.0)];
        let mut h = TrailHist::new(4, [0.0, 0.0, 0.0]);
        h.push([10.0, 0.0, 0.0]);
        h.push([20.0, 0.0, 0.0]);
        h.push([30.0, 0.0, 0.0]);
        ps.trail_hist.insert(0, h);
        ps.trail_time_offset = 0.5;

        let mut out = Vec::new();
        ps.build(&mut out);
        assert_eq!(out.len(), 4 * 6, "4 个采样段");
        assert!(out.iter().flatten().all(|v| v.is_finite()));
        // 拖尾沿 x 轴展开（历史点都在 x 轴上）⇒ 四边形宽度应主要落在 y 方向。
        let q = &out[0..6];
        let dy = q.iter().map(|v| v[1]).fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(dy > 1.0, "绳带应有可见宽度，实际 |y|max = {dy}");

        assert_eq!(ps.render_var0()[3], 4.0, "segmentMaxCount = segments");
        assert_eq!(ps.vertex_capacity(), 32 * 4, "容量按 segments 放大");
    }

    /// `ropetrail` 采样：跨过一个采样间隔后历史增长，`g_RenderVar0.z` 落在 0..1。
    #[test]
    fn ropetrail_samples_history_over_time() {
        let mut ps = ParticleSystem::new(
            rope_preset(r#"{"name":"ropetrail","length":0.1,"segments":4}"#),
            [0.0; 3],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        );
        // 间隔 0.025 s；1/30 s 的一步跨过 1 个采样点。
        ps.update(1.0 / 30.0);
        ps.update(1.0 / 30.0);
        assert!(!ps.trail_hist.is_empty(), "首步之后每颗存活粒子都要有历史");
        assert!(
            ps.trail_hist.values().any(|h| h.sample_count >= 2),
            "跨过采样间隔后 sample_count 必须增长"
        );
        let rv = ps.render_var0();
        assert_eq!(rv[3], 4.0);
        assert!((0.0..=1.0).contains(&rv[2]), "timeOffset 必须在 0..1，实际 {}", rv[2]);
    }

    /// `mapsequencebetweencontrolpoints` 的 count 缺省 = 发射器 `maxtoemitperperiod`
    /// （早期实现；官方 thunderbolt 就靠它成串）。
    #[test]
    fn mapsequencebetween_uses_emitter_period_as_implicit_count() {        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"sphererandom","directions":"1 1 0","rate":100,"maxtoemitperperiod":32}],
            "initializer":[{"name":"lifetimerandom","min":1,"max":1},
                           {"name":"mapsequencebetweencontrolpoints"}],
            "renderer":[{"name":"rope"}],
            "maxcount":64
        }"#,
        )
        .unwrap();
        let ps = ParticleSystem::new(
            preset,
            [0.0; 3],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        );
        assert_eq!(
            ps.mapseq_between.map(|m| m.count),
            Some(32),
            "隐式 count = maxtoemitperperiod"
        );
        assert_eq!(
            ps.mapseq_between.map(|m| m.cp_end),
            Some(1),
            "controlpointend 缺省 1（早期实现）"
        );
        assert_eq!(
            ps.rope.and_then(|r| r.sequence_count),
            Some(32),
            "rope 分组大小与 mapsequence 的 count 同源"
        );
    }

    // ── remapvalue（WE 2.8.42 的词汇表/缺省）──

    fn remap_preset(operator: &str) -> ParticlePreset {
        serde_json::from_str(&format!(
            r#"{{
            "emitter":[{{"name":"sphererandom","directions":"1 1 0","distancemin":0,"distancemax":1,"rate":0}}],
            "initializer":[{{"name":"lifetimerandom","min":9,"max":9}},{{"name":"sizerandom","min":10,"max":10}}],
            "operator":[{operator}],
            "renderer":[{{"name":"sprite"}}],
            "maxcount":4
        }}"#
        ))
        .unwrap()
    }

    fn mk_remap_particle(age: f32, life: f32) -> Particle {
        let mut p = mk_rope_particle(0, [0.0, 0.0, 0.0], 10.0);
        p.age = age;
        p.life = life;
        p
    }

    /// WE 2.8.42 的缺省：operation=multiply、input=lifetimefraction、
    /// output=size、transform=none、scale=2、octaves=3、range 0..1，另补 flags=1。
    #[test]
    fn remapvalue_defaults_match_we() {
        let ps = ParticleSystem::new(
            remap_preset(r#"{"name":"remapvalue"}"#),
            [0.0; 3],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        );
        let r = ps.remap_ops.first().expect("remapvalue 算子");
        assert_eq!(r.op, 1, "operation 缺省 multiply");
        assert_eq!(r.input, 0, "input 缺省 lifetimefraction");
        assert_eq!(r.output, 2, "output 缺省 size");
        assert_eq!(r.transform, 0, "transformfunction 缺省 none");
        assert!((r.input_scale - 2.0).abs() < 1e-6);
        assert_eq!(r.octaves, 3);
        assert_eq!(r.flags, 1);
        assert_eq!(r.in_min, [0.0; 3]);
        assert_eq!(r.in_max, [1.0; 3]);
        assert_eq!(r.out_min, [0.0; 3]);
        assert_eq!(r.out_max, [1.0; 3]);
        assert_eq!((r.in_cp0, r.in_cp1), (0, 1));
        assert_eq!((r.out_cp0, r.out_cp1), (0, 1));
    }

    /// 词汇表/枚举：与 WE 的 20 项输入表和分量/操作/变换表逐项对照。
    #[test]
    fn remapvalue_vocabulary_matches_we() {
        assert_eq!(remap_io_enum("lifetimefraction"), 0);
        assert_eq!(remap_io_enum("particlesystemtime"), 11);
        assert_eq!(remap_io_enum("layertime"), 12);
        assert_eq!(remap_io_enum("positionbetweentwocontrolpoints"), 8);
        assert_eq!(remap_io_enum("directiontocontrolpoint"), 18);
        assert_eq!(remap_io_enum("layerorigin"), 19);
        assert_eq!(remap_io_enum("nonsense"), 21);
        assert_eq!(remap_component_enum("all"), 0);
        assert_eq!(remap_component_enum("z"), 3);
        assert_eq!(remap_component_enum("average"), 5);
        assert_eq!(remap_component_enum("norm"), 9, "Windows 没有 norm");
        assert_eq!(remap_operation_enum("remap"), 0);
        assert_eq!(remap_operation_enum("multiply"), 1);
        assert_eq!(remap_operation_enum("subtract"), 3);
        assert_eq!(remap_transform_enum("none"), 0);
        assert_eq!(remap_transform_enum("sine"), 1);
        assert_eq!(remap_transform_enum("fbmnoise"), 6);
        assert_eq!(remap_transform_enum("cosine"), 7, "Windows 没有 cosine");
    }

    fn remap_cfg(input: u8, output: u8, transform: u8) -> RemapValueCfg {
        RemapValueCfg {
            op: 0,
            input,
            output,
            in_comp: 0,
            out_comp: 0,
            transform,
            in_min: [0.0; 3],
            in_max: [1.0; 3],
            out_min: [0.0; 3],
            out_max: [100.0; 3],
            in_scalar: true,
            out_scalar: true,
            in_cp0: 0,
            in_cp1: 1,
            out_cp0: 0,
            out_cp1: 1,
            input_scale: 1.0,
            octaves: 3,
            flags: 1,
            blend: None,
        }
    }

    /// 变换函数（7 项）与操作的数值语义。
    #[test]
    fn remapvalue_transforms_and_operations_follow_we() {
        // t=0.25（lifetimefraction 0.25、inputrange 0..1）⇒ 各变换在 xs=0.25 的值。
        let mut r = remap_cfg(0, 2, 0);
        assert!((remap_value(&r, [0.25, 0.25, 0.25], true)[0] - 25.0).abs() < 1e-4);
        r.transform = 1; // sine：sin(π/2)=1 ⇒ 100
        assert!((remap_value(&r, [0.25, 0.25, 0.25], true)[0] - 100.0).abs() < 1e-3);
        r.transform = 2; // square：sin(π/2)=1 >= 0 ⇒ 100
        assert!((remap_value(&r, [0.25, 0.25, 0.25], true)[0] - 100.0).abs() < 1e-4);
        r.transform = 3; // saw：frac(0.25)=0.25 ⇒ 25
        assert!((remap_value(&r, [0.25, 0.25, 0.25], true)[0] - 25.0).abs() < 1e-4);
        r.transform = 4; // triangle：|2*0.25-1|=0.5 ⇒ 50
        assert!((remap_value(&r, [0.25, 0.25, 0.25], true)[0] - 50.0).abs() < 1e-4);

        // 操作：remap=替换、multiply=乘、add/subtract=加减。
        assert!((remap_apply(0, 2.0, 5.0, 1.0) - 5.0).abs() < 1e-6);
        assert!((remap_apply(1, 2.0, 5.0, 1.0) - 10.0).abs() < 1e-6);
        assert!((remap_apply(2, 2.0, 5.0, 1.0) - 7.0).abs() < 1e-6);
        assert!((remap_apply(3, 2.0, 5.0, 1.0) + 3.0).abs() < 1e-6);
        // blend=0.5：multiply 从 1 到 5 的一半 ⇒ 2*(1+(5-1)*0.5)=6。
        assert!((remap_apply(1, 2.0, 5.0, 0.5) - 6.0).abs() < 1e-6);
    }

    /// 端到端：`remapvalue` 缺省（lifetimefraction→size，none×2，multiply）在
    /// 半寿命时把 size 变成 2×（t=0.5 ⇒ xs=1 ⇒ mapped=1 ⇒ size*=1）——
    /// 用 `remap` 输出更容易断言：直接用 out range 10..20 ⇒ size=20。
    #[test]
    fn remapvalue_writes_render_attributes_in_build() {
        let ps0 = ParticleSystem::new(
            remap_preset(
                r#"{"name":"remapvalue","operation":"remap","input":"lifetimefraction",
                    "output":"size","outputrangemin":10,"outputrangemax":20}"#,
            ),
            [0.0; 3],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        );
        let mut ps = ps0;
        ps.particles = vec![mk_remap_particle(0.5, 1.0)];
        let mut out = Vec::new();
        ps.build(&mut out);
        assert_eq!(out.len(), 6);
        // t=0.5、scale=2（Windows 缺省）⇒ xs=1 ⇒ mapped=20。
        assert!((out[0][6] - 20.0).abs() < 1e-4, "size 应被 remap 成 20，实际 {}", out[0][6]);

        // 颜色输出：out range 红→蓝、inputcomponent=x（默认 all 会写三分量；
        // 这里显式 x 只改红通道）。
        let mut ps2 = ParticleSystem::new(
            remap_preset(
                r#"{"name":"remapvalue","operation":"remap","input":"lifetimefraction",
                    "output":"color","outputcomponent":"x",
                    "outputrangemin":"1 0 0","outputrangemax":"0 0 1"}"#,
            ),
            [0.0; 3],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        );
        ps2.particles = vec![mk_remap_particle(0.5, 1.0)];
        let mut out2 = Vec::new();
        ps2.build(&mut out2);
        // 颜色在顶点 [13..16]；原色 (1,0.8,0.6) ⇒ t=0.5, xs=1, mapped=outmax=0 ⇒ r=0。
        assert!(out2[0][13].abs() < 1e-4, "红通道应被 remap 成 0，实际 {}", out2[0][13]);
        assert!((out2[0][14] - 0.8).abs() < 1e-4, "绿通道不受 outputcomponent=x 影响");
    }

    // ── 事件子层 + inherit*fromevent ──

    fn event_child_preset(extra_init: &str, extra_op: &str, rate: f32, instant: f32) -> ParticlePreset {
        serde_json::from_str(&format!(
            r#"{{
            "emitter":[{{"name":"sphererandom","directions":"1 1 0","distancemin":0,"distancemax":1,
                         "rate":{rate},"instantaneous":{instant}}}],
            "initializer":[{extra_init}
                {{"name":"lifetimerandom","min":9,"max":9}},{{"name":"sizerandom","min":10,"max":10}}],
            "operator":[{extra_op}{{"name":"movement"}}],
            "renderer":[{{"name":"sprite"}}],
            "maxcount":8
        }}"#
        ))
        .unwrap()
    }

    fn snap(id: u64, pos: [f32; 3], color: [f32; 3], alpha: f32) -> EventSnap {
        EventSnap {
            id,
            pos,
            vel: [0.0; 3],
            color,
            size: 10.0,
            alpha,
            rot: [0.0; 3],
            light: color,
            ang_vel: [0.0; 3],
        }
    }

    /// `eventspawn`：父粒子出生 ⇒ 在父位置爆发 `instantaneous` 颗，并记录父 id。
    #[test]
    fn eventspawn_bursts_at_the_parent_and_sets_the_parent_id() {
        let mut ps = ParticleSystem::new(
            event_child_preset("", "", 0.0, 3.0),
            [0.0; 3],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        );
        ps.set_event_kind(EventKind::Spawn, 8);
        ps.set_event_parents(&[snap(7, [100.0, 50.0, 0.0], [1.0, 0.5, 0.25], 0.5)]);
        ps.update(1.0 / 30.0);
        assert_eq!(ps.particles.len(), 3, "eventspawn 应喷 3 颗");
        for p in &ps.particles {
            assert_eq!(p.event_parent, 7);
            assert!((p.pos[0] - 100.0).abs() < 5.0, "出生点应在父位置附近");
            assert!((p.pos[1] - 50.0).abs() < 5.0);
        }
        // 下一帧同一个父粒子不再重复爆发。
        ps.update(1.0 / 30.0);
        assert_eq!(ps.particles.len(), 3);
    }

    /// `eventdeath`：父粒子消失的那一帧，在它最后的位置爆发。
    #[test]
    fn eventdeath_bursts_at_the_last_parent_position() {
        let mut ps = ParticleSystem::new(
            event_child_preset("", "", 0.0, 2.0),
            [0.0; 3],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        );
        ps.set_event_kind(EventKind::Death, 8);
        ps.set_event_parents(&[snap(3, [10.0, 20.0, 0.0], [1.0, 1.0, 1.0], 1.0)]);
        ps.update(1.0 / 30.0);
        assert_eq!(ps.particles.len(), 0, "eventdeath 不在出生时喷");
        ps.set_event_parents(&[]);
        ps.update(1.0 / 30.0);
        assert_eq!(ps.particles.len(), 2, "死亡时应喷 2 颗");
        assert!(ps.particles.iter().all(|p| p.event_parent == 3));
        assert!((ps.particles[0].pos[0] - 10.0).abs() < 5.0);
        assert!((ps.particles[0].pos[1] - 20.0).abs() < 5.0);
    }

    /// `eventfollow`：每个父粒子按 rate 持续发射（跟随位置 = 父粒子当前位置）。
    #[test]
    fn eventfollow_emits_continuously_per_parent() {
        let mut ps = ParticleSystem::new(
            event_child_preset("", "", 30.0, 0.0),
            [0.0; 3],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        );
        ps.set_event_kind(EventKind::Follow, 8);
        ps.set_event_parents(&[snap(1, [5.0, 5.0, 0.0], [1.0, 1.0, 1.0], 1.0)]);
        // 1/30 s × 30/s = 1 颗（第一步的首次快照不爆发，只走 rate）。
        ps.update(1.0 / 30.0);
        assert_eq!(ps.particles.len(), 1);
        assert_eq!(ps.particles[0].event_parent, 1);
        assert!((ps.particles[0].pos[0] - 5.0).abs() < 3.0);
        // 没有父粒子时不再发射。
        ps.set_event_parents(&[]);
        let before = ps.particles.len();
        ps.update(1.0 / 30.0);
        assert_eq!(ps.particles.len(), before, "父死光后不再发射");
    }

    /// `inheritinitialvaluefromevent`（缺省 `setcolor`）：子粒子出生时拷贝父色。
    #[test]
    fn inheritinitialvalue_copies_the_parent_color_at_spawn() {
        let mut ps = ParticleSystem::new(
            event_child_preset(r#"{"name":"inheritinitialvaluefromevent"},"#, "", 0.0, 1.0),
            [0.0; 3],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        );
        ps.set_event_kind(EventKind::Spawn, 8);
        ps.set_event_parents(&[snap(9, [0.0; 3], [0.2, 0.4, 0.6], 0.5)]);
        ps.update(1.0 / 30.0);
        assert_eq!(ps.particles.len(), 1);
        let p = &ps.particles[0];
        assert!((p.color[0] - 0.2).abs() < 1e-4);
        assert!((p.color[1] - 0.4).abs() < 1e-4);
        assert!((p.color[2] - 0.6).abs() < 1e-4);
        // 顶点色同样应是父色（没有 colorchange 覆盖）。
        let mut out = Vec::new();
        ps.build(&mut out);
        assert!((out[0][13] - 0.2).abs() < 1e-4, "顶点红 {}", out[0][13]);
    }

    /// `inheritvaluefromevent`（缺省 `setcoloropacity`）：每帧把父粒子的颜色/alpha
    /// 写进子粒子（父死 ⇒ 保持最后一次的值）。
    #[test]
    fn inheritvalue_tracks_the_parent_color_and_opacity() {
        let mut ps = ParticleSystem::new(
            event_child_preset("", r#"{"name":"inheritvaluefromevent"},"#, 0.0, 0.0),
            [0.0; 3],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        );
        ps.set_event_kind(EventKind::Spawn, 8);
        let mut p = mk_remap_particle(0.0, 10.0);
        p.id = 42;
        p.event_parent = 5;
        ps.particles.push(p);
        ps.set_event_parents(&[snap(5, [0.0; 3], [0.9, 0.3, 0.1], 0.25)]);
        ps.update(1.0 / 30.0);
        let p = &ps.particles[0];
        assert!((p.color[0] - 0.9).abs() < 1e-4, "颜色应跟随父粒子");
        assert!((p.alpha0 - 0.25).abs() < 1e-4, "alpha 应跟随父粒子");
        // 父粒子死亡 ⇒ 保持最后值。
        ps.set_event_parents(&[]);
        ps.update(1.0 / 30.0);
        assert!((ps.particles[0].color[0] - 0.9).abs() < 1e-4);
    }

    /// `layerimage`：出生点取喂入的采样点、初速缺省 0.1..0.2、Copy layer color
    /// 生效时出生色取像素色。
    #[test]
    fn layerimage_uses_sample_points_and_copies_pixel_color() {
        let preset: ParticlePreset = serde_json::from_str(
            r#"{
            "emitter":[{"name":"layerimage","rate":120}],
            "initializer":[{"name":"lifetimerandom","min":9,"max":9},
                           {"name":"sizerandom","min":10,"max":10},
                           {"name":"colorrandom","min":"255 255 255"}],
            "renderer":[{"name":"sprite"}],
            "maxcount":8
        }"#,
        )
        .unwrap();
        let mut ps = ParticleSystem::new(
            preset,
            [0.0; 3],
            [1.0, 1.0],
            &InstanceOverride::default(),
            1,
        );
        ps.set_layer_image_samples(
            vec![[10.0, 20.0, 0.0], [30.0, 40.0, 0.0]],
            vec![[0.2, 0.4, 0.6], [0.9, 0.1, 0.1]],
            true,
        );
        ps.update(1.0 / 30.0);
        assert_eq!(ps.particles.len(), 4, "120/s × 1/30 s");
        for p in &ps.particles {
            let near_a = (p.pos[0] - 10.0).abs() < 1.0 && (p.pos[1] - 20.0).abs() < 1.0;
            let near_b = (p.pos[0] - 30.0).abs() < 1.0 && (p.pos[1] - 40.0).abs() < 1.0;
            assert!(near_a || near_b, "出生点必须是采样点，实际 {:?}", p.pos);
            let sp = len3(p.vel);
            assert!((0.02..=0.25).contains(&sp), "缺省初速应在 0.1..0.2，实际 {sp}");
            // 颜色必须是两色之一（复制像素色，不是 colorrandom 的白）。
            let c = p.color;
            let a = (c[0] - 0.2).abs() < 1e-3 && (c[1] - 0.4).abs() < 1e-3;
            let b = (c[0] - 0.9).abs() < 1e-3 && (c[1] - 0.1).abs() < 1e-3;
            assert!(a || b, "颜色应取采样点像素色，实际 {c:?}");
        }
    }

}

