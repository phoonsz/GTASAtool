//! Software renderer.
use super::*;

// ---------------------------------------------------------------------------------------------- software renderer
#[derive(Clone, Copy, Default)]
pub(super) struct Vtx {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) z: f32,
    pub(super) w: f32, // screen x,y; depth (0..1); 1/w
    pub(super) u: f32,
    pub(super) v: f32,     // divided by w
    pub(super) shade: f32, // lambert, divided by w
    pub(super) r: f32,
    pub(super) g: f32,
    pub(super) b: f32, // prelit, divided by w
}

/// Software rasteriser: z-buffer, perspective-correct UVs, one headlight.
pub fn render_software(model: &Model, opt: &RenderOptions, textures: Option<&TextureSet>) -> ImageRGBA {
    let (width, height) = (opt.width.max(8), opt.height.max(8));
    let (wu, hu) = (width as usize, height as usize);
    let mut pixels = vec![0u8; wu * hu * 4];
    let [top, bottom] = opt.background;
    for y in 0..height {
        // vertical gradient background
        let mix = |c: usize| (i32::from(top[c]) + (i32::from(bottom[c]) - i32::from(top[c])) * y as i32 / height as i32) as u8;
        let colour = [mix(0), mix(1), mix(2), 255];
        for px in pixels[y as usize * wu * 4..][..wu * 4].chunks_exact_mut(4) {
            px.copy_from_slice(&colour);
        }
    }
    let mut depth = vec![2.0f32; wu * hu];
    let aspect = width as f32 / height as f32;
    let view = make_view(model, &opt.camera, aspect);
    let (wf, hf) = (width as f32, height as f32);

    let xform = |v: &Vertex, light: [f32; 3]| -> Option<Vtx> {
        let m = &view.world;
        let vx = v.pos[0] * m[0] + v.pos[1] * m[4] + v.pos[2] * m[8] + m[12];
        let vy = v.pos[0] * m[1] + v.pos[1] * m[5] + v.pos[2] * m[9] + m[13];
        let vz = v.pos[0] * m[2] + v.pos[1] * m[6] + v.pos[2] * m[10] + m[14];
        let p = &view.projection;
        let (cx, cy, cz, cw) = (vx * p[0], vy * p[5], vz * p[10] + p[14], vz);
        if !(cw > 1e-5) {
            return None;
        }
        let iw = 1.0 / cw;
        let nd = v.normal[0] * light[0] + v.normal[1] * light[1] + v.normal[2] * light[2];
        Some(Vtx {
            x: (cx * iw * 0.5 + 0.5) * wf,
            y: (0.5 - cy * iw * 0.5) * hf,
            z: cz * iw,
            w: iw,
            u: v.uv[0] * iw,
            v: v.uv[1] * iw,
            shade: nd * iw, // signed: the face towards the viewer lights up whichever way the normals point
            r: f32::from(v.colour[0]) * iw,
            g: f32::from(v.colour[1]) * iw,
            b: f32::from(v.colour[2]) * iw,
        })
    };

    let default_visible;
    let visible: &[u8] = if opt.part_visible.len() == model.parts.len() {
        &opt.part_visible
    } else {
        default_visible = default_visible_parts(model);
        &default_visible
    };
    for (part, &shown) in model.parts.iter().zip(visible) {
        if shown == 0 || part.materials.is_empty() {
            continue;
        }
        for (t, idx) in part.indices.chunks_exact(3).enumerate() {
            let mat = &part.materials[(part.tri_material[t] as usize).min(part.materials.len() - 1)];
            let mut corners = [None; 3];
            for k in 0..3 {
                let v = &part.vertices[idx[k] as usize];
                // Headlight: from the eye towards the vertex.
                let mut l = [view.view_pos[0] - v.pos[0], view.view_pos[1] - v.pos[1], view.view_pos[2] - v.pos[2]];
                let ll = (l[0] * l[0] + l[1] * l[1] + l[2] * l[2]).sqrt();
                if ll > 1e-9 {
                    l.iter_mut().for_each(|c| *c /= ll);
                }
                corners[k] = xform(v, l);
            }
            let [Some(a), Some(b), Some(c)] = corners else { continue };
            let tri = [a, b, c];
            let area = (tri[1].x - tri[0].x) * (tri[2].y - tri[0].y) - (tri[2].x - tri[0].x) * (tri[1].y - tri[0].y);
            if !(area.abs() >= 1e-6) {
                continue;
            }
            if opt.camera.cull_back && area > 0.0 {
                continue;
            }

            let tex = textures
                .filter(|_| opt.camera.textures && !mat.texture.is_empty())
                .and_then(|set| set.get(&mat.texture))
                .filter(|t| t.valid());
            let base: [f32; 3] = std::array::from_fn(|i| f32::from(mat.colour[i]) / 255.0);

            // None = a transparent texel (alpha below half): the pixel is skipped, so grass and leaves are cut out.
            let shade_pixel = |b0: f32, b1: f32, b2: f32| -> Option<[u8; 4]> {
                let iw = b0 * tri[0].w + b1 * tri[1].w + b2 * tri[2].w;
                let inv = 1.0 / iw;
                let mut shade = ((b0 * tri[0].shade + b1 * tri[1].shade + b2 * tri[2].shade) * inv).abs();
                shade = 0.28 + 0.72 * shade.min(1.0);
                // Prelit vertex colour (255 when the model has none).
                let vr = (b0 * tri[0].r + b1 * tri[1].r + b2 * tri[2].r) * inv;
                let vg = (b0 * tri[0].g + b1 * tri[1].g + b2 * tri[2].g) * inv;
                let vb = (b0 * tri[0].b + b1 * tri[1].b + b2 * tri[2].b) * inv;
                let mut rgb = [
                    base[0] * (vr / 255.0).clamp(0.0, 1.0),
                    base[1] * (vg / 255.0).clamp(0.0, 1.0),
                    base[2] * (vb / 255.0).clamp(0.0, 1.0),
                ];
                if let Some(tex) = tex {
                    let mut u = (b0 * tri[0].u + b1 * tri[1].u + b2 * tri[2].u) * inv;
                    let mut v = (b0 * tri[0].v + b1 * tri[1].v + b2 * tri[2].v) * inv;
                    u -= u.floor();
                    v -= v.floor();
                    let tx = ((u * tex.width as f32) as u32).min(tex.width - 1);
                    let ty = ((v * tex.height as f32) as u32).min(tex.height - 1);
                    let px = &tex.pixels[(ty as usize * tex.width as usize + tx as usize) * 4..][..4];
                    if px[3] < 128 {
                        return None;
                    }
                    for i in 0..3 {
                        rgb[i] *= f32::from(px[i]) / 255.0;
                    }
                }
                let out = |c: f32| ((c * shade).clamp(0.0, 1.0) * 255.0) as u8;
                Some([out(rgb[0]), out(rgb[1]), out(rgb[2]), 255])
            };

            if opt.camera.wireframe {
                for e in 0..3 {
                    let (a, b) = (tri[e], tri[(e + 1) % 3]);
                    let steps = ((b.x - a.x).abs().max((b.y - a.y).abs()) as i32).saturating_add(1);
                    for s in 0..=steps.min(4096) {
                        let f = s as f32 / steps as f32;
                        let (px, py) = ((a.x + (b.x - a.x) * f) as i32, (a.y + (b.y - a.y) * f) as i32);
                        if px < 0 || py < 0 || px >= width as i32 || py >= height as i32 {
                            continue;
                        }
                        let z = a.z + (b.z - a.z) * f;
                        let di = py as usize * wu + px as usize;
                        if z - 1e-4 > depth[di] {
                            continue;
                        }
                        depth[di] = depth[di].min(z);
                        pixels[di * 4..di * 4 + 4].copy_from_slice(&[120, 200, 255, 255]);
                    }
                }
                continue;
            }

            let x0 = (tri[0].x.min(tri[1].x).min(tri[2].x).floor() as i32).max(0);
            let x1 = (tri[0].x.max(tri[1].x).max(tri[2].x).ceil() as i32).min(width as i32 - 1);
            let y0 = (tri[0].y.min(tri[1].y).min(tri[2].y).floor() as i32).max(0);
            let y1 = (tri[0].y.max(tri[1].y).max(tri[2].y).ceil() as i32).min(height as i32 - 1);
            let inv_area = 1.0 / area;
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                    let b0 = ((tri[1].x - px) * (tri[2].y - py) - (tri[2].x - px) * (tri[1].y - py)) * inv_area;
                    let b1 = ((tri[2].x - px) * (tri[0].y - py) - (tri[0].x - px) * (tri[2].y - py)) * inv_area;
                    let b2 = 1.0 - b0 - b1;
                    if b0 < 0.0 || b1 < 0.0 || b2 < 0.0 {
                        continue;
                    }
                    let z = b0 * tri[0].z + b1 * tri[1].z + b2 * tri[2].z;
                    let di = y as usize * wu + x as usize;
                    if z >= depth[di] || z < 0.0 {
                        continue;
                    }
                    let Some(colour) = shade_pixel(b0, b1, b2) else { continue };
                    pixels[di * 4..di * 4 + 4].copy_from_slice(&colour);
                    depth[di] = z;
                }
            }
        }
    }
    ImageRGBA { width, height, pixels }
}
