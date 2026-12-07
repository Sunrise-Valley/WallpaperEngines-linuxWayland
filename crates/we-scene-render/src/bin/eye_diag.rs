//! 诊断：眼睛 puppet 的 UV/骨骼/开闭眼几何。
//!
//! 用法：`eye_diag <壁纸目录> [对象 id，默认 168] [贴图名子串，默认 眼睛]`
//!
//! 输出：
//! * 每个顶点 UV 采样到“蓝色虹膜”像素的顶点数、它们绑定的骨/权重；
//! * 这些顶点在 t=0 / t=5 的装配位置；
//! * 相关骨的 final 矩阵缩放（判断开眼几何是否被骨缩放隐藏）。

use std::path::PathBuf;
use std::process::ExitCode;

use we_scene_render::mdl::{self, PoseLayer};

fn arg1(args: &[String], i: usize) -> Option<String> {
    args.get(i).cloned()
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let dir = match arg1(&args, 1) {
        Some(d) => PathBuf::from(d),
        None => {
            eprintln!("用法：eye_diag <壁纸目录> [id=168] [贴图子串=眼睛]");
            return ExitCode::from(2);
        }
    };
    let want_id: i64 = args
        .get(2)
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(168);
    let tex_pat = args.get(3).cloned().unwrap_or_else(|| "眼睛".into());

    let proj = match we_scene::Project::read_dir(&dir) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("读 project.json 失败：{e}");
            return ExitCode::FAILURE;
        }
    };
    let pkg_bytes = std::fs::read(proj.scene_pkg()).expect("读 scene.pkg 失败");
    let pkg = we_scene::pkg::Pkg::parse(&pkg_bytes).expect("解析 scene.pkg 失败");
    let read = |rel: &str| pkg.get(&pkg_bytes, rel).map(|b| b.to_vec());
    let sj = pkg
        .scene_json_entry()
        .and_then(|e| pkg.slice(&pkg_bytes, e))
        .expect("包内 scene.json");
    let doc = we_scene::scene::parse_scene(sj).expect("解析 scene.json 失败");
    let obj = doc
        .objects
        .iter()
        .find(|o| o.id == want_id)
        .or_else(|| doc.objects.iter().find(|o| o.name.contains("眼睛")))
        .expect("找不到眼睛对象");
    println!(
        "对象 id={} name={:?} origin={:?} size={:?}",
        obj.id, obj.name, obj.origin, obj.size
    );
    let image = obj.image.as_deref().expect("眼睛对象没有 image");
    let mj = read(image).expect("读模型 json 失败");
    let model = we_scene::model::Model::parse(image, &mj).expect("解析模型 json 失败");
    let ppath = model.puppet.as_deref().expect("眼睛模型没有 puppet");
    let bytes = read(ppath).expect("读 puppet 失败");

    let mut layers: Vec<PoseLayer> = Vec::new();
    for l in &obj.animation_layers {
        if l.visible && l.blend_weight() > 0.0 {
            layers.push(PoseLayer {
                id: l.animation,
                additive: l.is_additive(),
                blend: l.blend_weight(),
                rate: l.rate(),
                start: (0.0, 0.0),
            });
        }
    }
    println!("动画层：{:?}", layers.iter().map(|l| (l.id, l.additive, l.blend)).collect::<Vec<_>>());

    let mesh = mdl::parse_with_layers(&bytes, &layers, 0.0).expect("解析眼睛网格失败");
    println!(
        "版本={} 顶点={} uv={} 骨={}",
        mesh.version,
        mesh.positions.len(),
        mesh.uvs.len(),
        mesh.pose.as_ref().map(|p| p.bones()).unwrap_or(0)
    );

    // 贴图：按子串找 .tex；用材质 json 里的纹理名更稳，这里直接扫包。
    let mut hits: Vec<&we_scene::pkg::Entry> = pkg
        .entries
        .iter()
        .filter(|e| e.name.ends_with(".tex") && e.name.contains(&tex_pat))
        .collect();
    hits.sort_by_key(|e| e.name.clone());
    let e = hits.first().expect("找不到眼睛贴图");
    let tex_bytes = pkg.slice(&pkg_bytes, e).unwrap();
    let (tw, th, rgba) = match we_scene::tex::decode(tex_bytes).expect("贴图解码失败") {
        we_scene::tex::Decoded::Rgba(p) => (p.width, p.height, p.rgba),
        we_scene::tex::Decoded::Container(_, data) => {
            let img = image::load_from_memory(&data).expect("容器图解码失败").to_rgba8();
            (img.width(), img.height(), img.into_raw())
        }
    };
    println!("贴图 {} {}x{}", e.name, tw, th);

    // 蓝色虹膜检测：B 明显大于 R/G，且不是极暗/纯白。
    let is_iris = |r: u8, g: u8, b: u8| -> bool {
        b > 70 && b as i32 > r as i32 + 25 && b as i32 > g as i32 + 8 && !(r > 220 && g > 220)
    };
    let mut iris_verts: Vec<usize> = Vec::new();
    for (i, uv) in mesh.uvs.iter().enumerate() {
        let u = uv[0].rem_euclid(1.0);
        let v = uv[1].rem_euclid(1.0);
        let x = (u * (tw as f32 - 1.0)).round() as u32;
        // 纹理由 PNG 顶部到底部，uv v 是否翻转未知：两边都试。
        for flip in [false, true] {
            let yv = if flip { 1.0 - v } else { v };
            let y = ((yv * (th as f32 - 1.0)).round() as u32).min(th - 1);
            let idx = ((y * tw + x) * 4) as usize;
            if idx + 3 < rgba.len() && rgba[idx + 3] > 0 {
                if is_iris(rgba[idx], rgba[idx + 1], rgba[idx + 2]) {
                    iris_verts.push(i);
                    break;
                }
            }
        }
    }
    println!("UV 采样到蓝色虹膜的顶点：{} / {}", iris_verts.len(), mesh.uvs.len());
    // 三角形顺序：虹膜三角形在索引缓冲里的位置，和眼白/眼睑三角形比较。
    let iris_set: std::collections::HashSet<usize> = iris_verts.iter().copied().collect();
    let mut iris_tris = Vec::new();
    let mut white_tris = Vec::new();
    let total_tris = mesh.indices.len() / 3;
    for t in 0..total_tris {
        let i0 = mesh.indices[t * 3] as usize;
        let i1 = mesh.indices[t * 3 + 1] as usize;
        let i2 = mesh.indices[t * 3 + 2] as usize;
        let n = [i0, i1, i2].iter().filter(|i| iris_set.contains(i)).count();
        if n >= 2 {
            iris_tris.push(t);
        } else if n == 0 {
            // 眼白/眼睑：UV 指向高亮近白像素
            let mut white = false;
            for &i in &[i0, i1, i2] {
                let u = mesh.uvs[i][0].rem_euclid(1.0);
                let v = mesh.uvs[i][1].rem_euclid(1.0);
                let x = (u * (tw as f32 - 1.0)).round() as u32;
                for flip in [false, true] {
                    let yv = if flip { 1.0 - v } else { v };
                    let y = ((yv * (th as f32 - 1.0)).round() as u32).min(th - 1);
                    let idx = ((y * tw + x) * 4) as usize;
                    if idx + 3 < rgba.len()
                        && rgba[idx + 3] > 200
                        && rgba[idx] > 220
                        && rgba[idx + 1] > 220
                        && rgba[idx + 2] > 220
                    {
                        white = true;
                        break;
                    }
                }
            }
            if white {
                white_tris.push(t);
            }
        }
    }
    let stats = |v: &[usize]| -> String {
        if v.is_empty() {
            return "none".into();
        }
        let sum: usize = v.iter().sum();
        format!(
            "n={} first={} last={} avg={:.1}",
            v.len(),
            v[0],
            v[v.len() - 1],
            sum as f32 / v.len() as f32
        )
    };
    println!(
        "三角形顺序（共 {}）：虹膜 {}；白色眼睑/眼白 {}",
        total_tris,
        stats(&iris_tris),
        stats(&white_tris)
    );
    let mut white_bones: std::collections::BTreeMap<usize, usize> =
        std::collections::BTreeMap::new();
    let mut white_uv = [0.0f32; 4];
    let mut white_n = 0usize;
    for &t in white_tris.iter() {
        for k in 0..3 {
            let i = mesh.indices[t * 3 + k] as usize;
            let bi = mesh.blend_indices.get(i).copied().unwrap_or([0; 4]);
            let bw = mesh.blend_weights.get(i).copied().unwrap_or([0.0; 4]);
            let mut best = (0.0f32, 0usize);
            for j in 0..4 {
                if bw[j] > best.0 {
                    best = (bw[j], bi[j] as usize);
                }
            }
            *white_bones.entry(best.1).or_default() += 1;
            if k == 0 {
                white_uv[0] += mesh.uvs[i][0];
                white_uv[1] += mesh.uvs[i][1];
                white_uv[2] += mesh.uvs[i][0] * mesh.uvs[i][0];
                white_uv[3] += mesh.uvs[i][1] * mesh.uvs[i][1];
                white_n += 1;
            }
        }
    }
    if white_n > 0 {
        let mu = white_uv[0] / white_n as f32;
        let mv = white_uv[1] / white_n as f32;
        println!(
            "白色三角形主导骨：{white_bones:?}；UV 均值 u={mu:.3} v={mv:.3}"
        );
    }
    let mut iris_uv = [0.0f32; 2];
    let mut iris_n = 0usize;
    for &i in iris_verts.iter() {
        iris_uv[0] += mesh.uvs[i][0];
        iris_uv[1] += mesh.uvs[i][1];
        iris_n += 1;
    }
    if iris_n > 0 {
        println!(
            "虹膜顶点 UV 均值 u={:.3} v={:.3}",
            iris_uv[0] / iris_n as f32,
            iris_uv[1] / iris_n as f32
        );
    }
    // 按贴图颜色给三角形分三类：0=白/巩膜，1=蓝虹膜，2=深色睫毛/眉毛。
    let sample = |uv: [f32; 2]| -> (u8, u8, u8, u8) {
        let u = uv[0].rem_euclid(1.0);
        let v = uv[1].rem_euclid(1.0);
        let x = (u * (tw as f32 - 1.0)).round() as u32;
        for flip in [false, true] {
            let yv = if flip { 1.0 - v } else { v };
            let y = ((yv * (th as f32 - 1.0)).round() as u32).min(th - 1);
            let idx = ((y * tw + x) * 4) as usize;
            if idx + 3 < rgba.len() && rgba[idx + 3] > 0 {
                return (rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]);
            }
        }
        (0, 0, 0, 0)
    };
    let mut class_count = [0usize; 3];
    let mut class_sum = [0usize; 3];
    for t in 0..total_tris {
        let mut rank = 0u8;
        for k in 0..3 {
            let i = mesh.indices[t * 3 + k] as usize;
            let (r, g, b, a) = sample(mesh.uvs[i]);
            if a == 0 {
                continue;
            }
            let iris = b > 70 && b as i32 > r as i32 + 25 && b as i32 > g as i32 + 8;
            let dark = (r as u32 + g as u32 + b as u32) < 240;
            if iris {
                rank = rank.max(1);
            } else if dark {
                rank = rank.max(2);
            }
        }
        class_count[rank as usize] += 1;
        class_sum[rank as usize] += t;
    }
    for rank in 0..3 {
        let name = ["白/巩膜", "蓝虹膜", "深色睫毛/眉毛"][rank];
        if class_count[rank] > 0 {
            println!(
                "颜色类 {name}: n={} avg_idx={:.1}",
                class_count[rank],
                class_sum[rank] as f32 / class_count[rank] as f32
            );
        }
    }
    // 每类的装配包围盒（t=0）——看眼睑/巩膜/虹膜在几何上谁盖谁。
    {
        let v0 = mesh.assemble_at(0.0);
        if let Some(vs) = v0.as_ref() {
            let mut bb = [([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]); 3];
            let mut n = [0usize; 3];
            for t in 0..total_tris {
                let mut rank = 0u8;
                for k in 0..3 {
                    let i = mesh.indices[t * 3 + k] as usize;
                    let (r, g, b, a) = sample(mesh.uvs[i]);
                    if a == 0 {
                        continue;
                    }
                    let iris = b > 70 && b as i32 > r as i32 + 25 && b as i32 > g as i32 + 8;
                    let dark = (r as u32 + g as u32 + b as u32) < 240;
                    if iris {
                        rank = rank.max(1);
                    } else if dark {
                        rank = rank.max(2);
                    }
                }
                for k in 0..3 {
                    let i = mesh.indices[t * 3 + k] as usize;
                    let p = vs.get(i).copied().unwrap_or([0.0; 3]);
                    let b0 = &mut bb[rank as usize];
                    b0.0[0] = b0.0[0].min(p[0]);
                    b0.0[1] = b0.0[1].min(p[1]);
                    b0.1[0] = b0.1[0].max(p[0]);
                    b0.1[1] = b0.1[1].max(p[1]);
                }
                n[rank as usize] += 1;
            }
            for rank in 0..3 {
                if n[rank] > 0 {
                    println!(
                        "装配包围盒 {}: n_tri={} x[{:.1},{:.1}] y[{:.1},{:.1}]",
                        ["白/巩膜", "蓝虹膜", "深色睫毛/眉毛"][rank],
                        n[rank],
                        bb[rank].0[0],
                        bb[rank].1[0],
                        bb[rank].0[1],
                        bb[rank].1[1]
                    );
                }
            }
        }
    }
    // 动画事件（t≈4.867s）里运动最大的骨：区分“眨眼（眼睑骨）”与“眼球/虹膜骨”。
    if let Some(pose) = mesh.pose.as_ref() {
        let nb = pose.bones();
        let mut d: Vec<(f32, usize, [f32; 2], [f32; 2])> = Vec::new();
        for b in 0..nb {
            let (Some(m0), Some(m5)) = (pose.pose_matrix(b, 0.0), pose.pose_matrix(b, 4.8667))
            else {
                continue;
            };
            let t0 = [m0[12], m0[13]];
            let t5 = [m5[12], m5[13]];
            let dist = ((t5[0] - t0[0]).powi(2) + (t5[1] - t0[1]).powi(2)).sqrt();
            d.push((dist, b, t0, t5));
        }
        d.sort_by(|a, b| b.0.total_cmp(&a.0));
        println!("t=0→4.867s 位移最大的骨（前 12）：");
        for (dist, b, t0, t5) in d.iter().take(12) {
            println!(
                "  骨 {b}: |Δ|={dist:.2}  t0=({:.1},{:.1})  t5=({:.1},{:.1})",
                t0[0], t0[1], t5[0], t5[1]
            );
        }
    }
    if iris_verts.is_empty() {
        // 打印 UV 范围，确认是不是采样到别处。
        let (mut mn, mut mx) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
        for uv in &mesh.uvs {
            for k in 0..2 {
                mn[k] = mn[k].min(uv[k]);
                mx[k] = mx[k].max(uv[k]);
            }
        }
        println!("UV 范围 u[{:.3},{:.3}] v[{:.3},{:.3}]", mn[0], mx[0], mn[1], mx[1]);
        return ExitCode::SUCCESS;
    }

    let v0 = mesh.assemble_at(0.0);
    let v5 = mesh.assemble_at(5.0);
    let mut bones: std::collections::BTreeMap<usize, usize> = std::collections::BTreeMap::new();
    for &i in iris_verts.iter().take(40) {
        let bi = mesh.blend_indices.get(i).copied().unwrap_or([0; 4]);
        let bw = mesh.blend_weights.get(i).copied().unwrap_or([0.0; 4]);
        let p0 = v0.as_ref().and_then(|v| v.get(i)).copied().unwrap_or([0.0; 3]);
        let p5 = v5.as_ref().and_then(|v| v.get(i)).copied().unwrap_or([0.0; 3]);
        println!(
            "  v{i:5} uv=({:.3},{:.3}) bones={:?} w={:?} p0=({:.2},{:.2}) p5=({:.2},{:.2})",
            mesh.uvs[i][0], mesh.uvs[i][1], bi, bw, p0[0], p0[1], p5[0], p5[1]
        );
        for k in 0..4 {
            if bw[k] > 0.01 {
                *bones.entry(bi[k] as usize).or_default() += 1;
            }
        }
    }
    println!("虹膜顶点相关骨（骨号:出现次数）：{bones:?}");
    if let Some(pose) = mesh.pose.as_ref() {
        // 眼白/眼睑的主导骨在 t=0 的平移/缩放：判断眼睑是否被骨缩放张开。
        println!("眼白三角形主导骨 t=0：");
        for (&b, &cnt) in white_bones.iter() {
            if let Some(m) = pose.pose_matrix(b, 0.0) {
                let sx = (m[0] * m[0] + m[1] * m[1] + m[2] * m[2]).sqrt();
                let sy = (m[4] * m[4] + m[5] * m[5] + m[6] * m[6]).sqrt();
                println!(
                    "  骨 {b}（{cnt} 顶点）: parent={:?} t=({:.2},{:.2}) scl=({sx:.3},{sy:.3})",
                    pose.parent_of(b),
                    m[12],
                    m[13]
                );
            }
        }
        for (&b, _) in bones.iter() {
            let f0 = pose.pose_matrix(b, 0.0);
            let f5 = pose.pose_matrix(b, 5.0);
            let scl = |m: Option<[f32; 16]>| -> [f32; 3] {
                m.map(|m| {
                    [
                        (m[0] * m[0] + m[1] * m[1] + m[2] * m[2]).sqrt(),
                        (m[4] * m[4] + m[5] * m[5] + m[6] * m[6]).sqrt(),
                        (m[8] * m[8] + m[9] * m[9] + m[10] * m[10]).sqrt(),
                    ]
                })
                .unwrap_or([0.0; 3])
            };
            println!(
                "  骨 {b}: parent={:?} scl0={:?} scl5={:?}",
                pose.parent_of(b),
                scl(f0),
                scl(f5)
            );
        }
    }
    ExitCode::SUCCESS
}
