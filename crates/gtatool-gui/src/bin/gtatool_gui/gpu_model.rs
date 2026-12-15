//! Hardware (Direct3D 11) model viewer. It draws the same view as mesh::render_software (same camera matrices,
//! headlight shading, prelit colour, texture sampling and culling) into an offscreen target and returns that target's
//! shader resource view, which ImGui shows. The software renderer stays the fallback when this cannot draw.
use crate::renderer::{buffer, compile};
use gtacore::model::mesh::{self, Material};
use std::collections::{BTreeMap, HashMap};
use windows::core::{s, Interface, Result};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;

// Same maths as mesh::render_software: the view transform is column-major, the projection keeps the software's
// clip.w = view depth, and the headlight shade is 0.28 + 0.72 * min(|n . L|, 1) with L from the eye to the vertex in
// model space. The shade is interpolated (not taken as an absolute value per vertex) to match the software renderer.
const SHADER: &str = r"
cbuffer Frame : register(b0)
{
    column_major float4x4 World;
    float4 P;        // projection x, y, z scale and z offset
    float4 ViewPos;  // eye in model space
    float4 Base;     // material colour
    float4 Wire;     // wireframe colour
    float4 Flags;    // x: textured, y: wireframe
};
Texture2D Tex : register(t0);
SamplerState Samp : register(s0);
struct VSIn { float3 pos : POSITION; float3 nrm : NORMAL; float2 uv : TEXCOORD0; float3 col : COLOR0; };
struct PSIn { float4 pos : SV_Position; float2 uv : TEXCOORD0; float nd : TEXCOORD1; float3 col : COLOR0; };
PSIn VSMain(VSIn i)
{
    PSIn o;
    float4 v = mul(World, float4(i.pos, 1.0f));
    o.pos = float4(v.x * P.x, v.y * P.y, v.z * P.z + P.w, v.z);
    float3 L = ViewPos.xyz - i.pos;
    float ll = length(L);
    o.nd = ll > 1e-9f ? dot(i.nrm, L / ll) : 0.0f;
    o.uv = i.uv;
    o.col = saturate(i.col);
    return o;
}
float4 PSMain(PSIn i) : SV_Target
{
    if (Flags.y > 0.5f) return float4(Wire.rgb, 1.0f);
    float shade = 0.28f + 0.72f * min(abs(i.nd), 1.0f);
    float3 c = Base.rgb * i.col;
    if (Flags.x > 0.5f)
    {
        float4 t = Tex.Sample(Samp, i.uv);
        clip(t.a - 0.5f);
        c *= t.rgb;
    }
    return float4(saturate(c * shade), 1.0f);
}
";

#[repr(C)]
#[derive(Clone, Copy)]
struct GpuVertex {
    pos: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    /// Prelit colour, 0..1.
    colour: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FrameConstants {
    world: [f32; 16],
    p: [f32; 4],
    view_pos: [f32; 4],
    base: [f32; 4],
    wire: [f32; 4],
    flags: [f32; 4],
}

struct Batch {
    part: usize,
    /// Into the index buffer.
    first: u32,
    count: u32,
    texture: String,
    base: [f32; 3],
}

/// The model on the GPU (rebuilt when model_id changes).
struct Built {
    id: u64,
    parts: usize,
    vertices: ID3D11Buffer,
    indices: ID3D11Buffer,
    batches: Vec<Batch>,
}

/// The offscreen target (rebuilt when the size changes).
struct Target {
    width: u32,
    height: u32,
    rtv: ID3D11RenderTargetView,
    dsv: ID3D11DepthStencilView,
    view: ID3D11ShaderResourceView,
}

pub struct GpuModelRenderer {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    vertex_shader: ID3D11VertexShader,
    pixel_shader: ID3D11PixelShader,
    layout: ID3D11InputLayout,
    constants: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    depth: ID3D11DepthStencilState,
    /// [wireframe][cull back]
    raster: Vec<ID3D11RasterizerState>,
    built: Option<Built>,
    target: Option<Target>,
    /// Material textures of the built model, by name.
    textures: HashMap<String, ID3D11ShaderResourceView>,
}

fn failed() -> windows::core::Error {
    windows::core::Error::from_hresult(E_FAIL)
}

fn single_sample() -> DXGI_SAMPLE_DESC {
    DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }
}

impl GpuModelRenderer {
    pub fn new(device: &ID3D11Device, context: &ID3D11DeviceContext) -> Result<GpuModelRenderer> {
        let vs = compile(SHADER, s!("VSMain"), s!("vs_4_0"))?;
        let ps = compile(SHADER, s!("PSMain"), s!("ps_4_0"))?;
        let element = |name, format, offset| D3D11_INPUT_ELEMENT_DESC {
            SemanticName: name,
            Format: format,
            AlignedByteOffset: offset,
            InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
            ..Default::default()
        };
        let elements = [
            element(s!("POSITION"), DXGI_FORMAT_R32G32B32_FLOAT, 0),
            element(s!("NORMAL"), DXGI_FORMAT_R32G32B32_FLOAT, 12),
            element(s!("TEXCOORD"), DXGI_FORMAT_R32G32_FLOAT, 24),
            element(s!("COLOR"), DXGI_FORMAT_R32G32B32_FLOAT, 32),
        ];
        // Safety: descriptors and byte code are valid locals.
        unsafe {
            let (mut vertex_shader, mut pixel_shader, mut layout) = (None, None, None);
            device.CreateVertexShader(&vs, None, Some(&mut vertex_shader))?;
            device.CreatePixelShader(&ps, None, Some(&mut pixel_shader))?;
            device.CreateInputLayout(&elements, &vs, Some(&mut layout))?;
            let constants = buffer(device, &[FrameConstants::default()], D3D11_USAGE_DEFAULT, D3D11_BIND_CONSTANT_BUFFER)?;

            let mut raster = Vec::new();
            for wire in [false, true] {
                for cull in [false, true] {
                    let desc = D3D11_RASTERIZER_DESC {
                        FillMode: if wire { D3D11_FILL_WIREFRAME } else { D3D11_FILL_SOLID },
                        CullMode: if cull { D3D11_CULL_BACK } else { D3D11_CULL_NONE },
                        // The software renderer culls triangles that are clockwise on screen with y down, so
                        // counter-clockwise on screen is the front.
                        FrontCounterClockwise: true.into(),
                        DepthClipEnable: true.into(),
                        ..Default::default()
                    };
                    let mut state = None;
                    device.CreateRasterizerState(&desc, Some(&mut state))?;
                    raster.push(state.ok_or_else(failed)?);
                }
            }
            let mut depth = None;
            device.CreateDepthStencilState(
                &D3D11_DEPTH_STENCIL_DESC {
                    DepthEnable: true.into(),
                    DepthWriteMask: D3D11_DEPTH_WRITE_MASK_ALL,
                    DepthFunc: D3D11_COMPARISON_LESS,
                    ..Default::default()
                },
                Some(&mut depth),
            )?;
            // Nearest sampling with wrap, as the software renderer samples.
            let mut sampler = None;
            device.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_MIP_POINT,
                    AddressU: D3D11_TEXTURE_ADDRESS_WRAP,
                    AddressV: D3D11_TEXTURE_ADDRESS_WRAP,
                    AddressW: D3D11_TEXTURE_ADDRESS_WRAP,
                    ComparisonFunc: D3D11_COMPARISON_NEVER,
                    MaxLOD: f32::MAX,
                    ..Default::default()
                },
                Some(&mut sampler),
            )?;
            Ok(GpuModelRenderer {
                device: device.clone(),
                context: context.clone(),
                vertex_shader: vertex_shader.ok_or_else(failed)?,
                pixel_shader: pixel_shader.ok_or_else(failed)?,
                layout: layout.ok_or_else(failed)?,
                constants,
                sampler: sampler.ok_or_else(failed)?,
                depth: depth.ok_or_else(failed)?,
                raster,
                built: None,
                target: None,
                textures: HashMap::new(),
            })
        }
    }

    fn build_model(&self, model_id: u64, model: &mesh::Model) -> Result<Built> {
        let mut vertices = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        let mut batches = Vec::new();
        let fallback = Material { texture: String::new(), colour: [255; 4] };
        for (pi, part) in model.parts.iter().enumerate() {
            let base = vertices.len() as u32;
            vertices.extend(part.vertices.iter().map(|v| GpuVertex {
                pos: v.pos,
                normal: v.normal,
                uv: v.uv,
                colour: std::array::from_fn(|k| f32::from(v.colour[k]) / 255.0),
            }));
            // Triangles grouped by material, so that each group is one draw call with one texture and colour.
            let mut groups: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
            for (tri, corners) in part.indices.chunks_exact(3).enumerate() {
                let material = part.tri_material.get(tri).copied().unwrap_or(0);
                groups.entry(material).or_default().extend(corners.iter().map(|&i| base + i));
            }
            for (material, list) in groups {
                let last = part.materials.len().saturating_sub(1);
                let mat = part.materials.get((material as usize).min(last)).unwrap_or(&fallback);
                batches.push(Batch {
                    part: pi,
                    first: indices.len() as u32,
                    count: list.len() as u32,
                    texture: mat.texture.clone(),
                    base: std::array::from_fn(|k| f32::from(mat.colour[k]) / 255.0),
                });
                indices.extend(list);
            }
        }
        if vertices.is_empty() || indices.is_empty() {
            return Err(failed());
        }
        Ok(Built {
            id: model_id,
            parts: model.parts.len(),
            vertices: buffer(&self.device, &vertices, D3D11_USAGE_IMMUTABLE, D3D11_BIND_VERTEX_BUFFER)?,
            indices: buffer(&self.device, &indices, D3D11_USAGE_IMMUTABLE, D3D11_BIND_INDEX_BUFFER)?,
            batches,
        })
    }

    fn make_target(&self, width: u32, height: u32) -> Result<Target> {
        let colour_desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: single_sample(),
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            ..Default::default()
        };
        let depth_desc = D3D11_TEXTURE2D_DESC {
            Format: DXGI_FORMAT_D24_UNORM_S8_UINT,
            BindFlags: D3D11_BIND_DEPTH_STENCIL.0 as u32,
            ..colour_desc
        };
        // Safety: valid descriptors; every output is checked.
        unsafe {
            let (mut colour, mut depth, mut rtv, mut dsv, mut view) = (None, None, None, None, None);
            self.device.CreateTexture2D(&colour_desc, None, Some(&mut colour))?;
            let colour = colour.ok_or_else(failed)?;
            self.device.CreateRenderTargetView(&colour, None, Some(&mut rtv))?;
            self.device.CreateShaderResourceView(&colour, None, Some(&mut view))?;
            self.device.CreateTexture2D(&depth_desc, None, Some(&mut depth))?;
            self.device.CreateDepthStencilView(&depth.ok_or_else(failed)?, None, Some(&mut dsv))?;
            Ok(Target {
                width,
                height,
                rtv: rtv.ok_or_else(failed)?,
                dsv: dsv.ok_or_else(failed)?,
                view: view.ok_or_else(failed)?,
            })
        }
    }

    fn load_texture(&mut self, name: &str, textures: &mesh::TextureSet) -> Option<ID3D11ShaderResourceView> {
        if let Some(view) = self.textures.get(name) {
            return Some(view.clone());
        }
        let image = textures.get(name).filter(|i| i.valid())?;
        let desc = D3D11_TEXTURE2D_DESC {
            Width: image.width,
            Height: image.height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: single_sample(),
            Usage: D3D11_USAGE_IMMUTABLE,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            ..Default::default()
        };
        let init = D3D11_SUBRESOURCE_DATA {
            pSysMem: image.pixels.as_ptr().cast(),
            SysMemPitch: image.width * 4,
            SysMemSlicePitch: 0,
        };
        // Safety: a valid image holds width * height * 4 bytes.
        let view = unsafe {
            let (mut texture, mut view) = (None, None);
            self.device.CreateTexture2D(&desc, Some(&init), Some(&mut texture)).ok()?;
            self.device.CreateShaderResourceView(&texture?, None, Some(&mut view)).ok()?;
            view?
        };
        self.textures.insert(name.to_string(), view.clone());
        Some(view)
    }

    /// Draws the model with the camera and visibility of `options` at options.width x options.height. Returns the
    /// ImGui texture id of the picture, or 0 when it cannot draw, so the caller can fall back.
    pub fn render(
        &mut self,
        model_id: u64,
        model: &mesh::Model,
        options: &mesh::RenderOptions,
        textures: Option<&mesh::TextureSet>,
    ) -> usize {
        let width = options.width.clamp(8, 4096);
        let height = options.height.clamp(8, 4096);
        if self.built.as_ref().is_none_or(|b| b.id != model_id) {
            self.textures.clear();
            self.built = self.build_model(model_id, model).ok();
        }
        if self.target.as_ref().is_none_or(|t| t.width != width || t.height != height) {
            self.target = self.make_target(width, height).ok();
        }
        let (Some(built), Some(target)) = (self.built.take(), self.target.take()) else { return 0 };
        self.draw(&built, &target, model, options, textures);
        let id = target.view.as_raw() as usize;
        self.built = Some(built);
        self.target = Some(target);
        id
    }

    fn draw(
        &mut self,
        built: &Built,
        target: &Target,
        model: &mesh::Model,
        options: &mesh::RenderOptions,
        textures: Option<&mesh::TextureSet>,
    ) {
        let view = mesh::make_view(model, &options.camera, target.width as f32 / target.height as f32);
        let mut constants = FrameConstants {
            world: view.world,
            p: [view.projection[0], view.projection[5], view.projection[10], view.projection[14]],
            view_pos: [view.view_pos[0], view.view_pos[1], view.view_pos[2], 0.0],
            wire: [120.0 / 255.0, 200.0 / 255.0, 1.0, 1.0],
            ..Default::default()
        };
        let wire = options.camera.wireframe;
        let visible = if options.part_visible.len() == built.parts {
            options.part_visible.clone()
        } else {
            mesh::default_visible_parts(model)
        };
        let context = self.context.clone();
        // Safety: every bound object belongs to this device and outlives the draw calls.
        unsafe {
            // The caller (the GUI) has its own render target bound; keep it and put it back afterwards.
            let mut previous_rtv = [None];
            let mut previous_dsv = None;
            context.OMGetRenderTargets(Some(&mut previous_rtv), Some(&mut previous_dsv));

            context.OMSetRenderTargets(Some(&[Some(target.rtv.clone())]), &target.dsv);
            context.RSSetViewports(Some(&[D3D11_VIEWPORT {
                Width: target.width as f32,
                Height: target.height as f32,
                MaxDepth: 1.0,
                ..Default::default()
            }]));
            // One colour: the middle of the gradient the software view draws.
            let [top, bottom] = options.background;
            let mid = |c: usize| (f32::from(top[c]) + f32::from(bottom[c])) / 510.0;
            context.ClearRenderTargetView(&target.rtv, &[mid(0), mid(1), mid(2), 1.0]);
            context.ClearDepthStencilView(&target.dsv, (D3D11_CLEAR_DEPTH.0 | D3D11_CLEAR_STENCIL.0) as u32, 1.0, 0);

            let stride = std::mem::size_of::<GpuVertex>() as u32;
            let offset = 0u32;
            let vertices = Some(built.vertices.clone());
            context.IASetVertexBuffers(0, 1, Some(&vertices), Some(&stride), Some(&offset));
            context.IASetIndexBuffer(&built.indices, DXGI_FORMAT_R32_UINT, 0);
            context.IASetInputLayout(&self.layout);
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            context.VSSetShader(&self.vertex_shader, None);
            context.PSSetShader(&self.pixel_shader, None);
            context.VSSetConstantBuffers(0, Some(&[Some(self.constants.clone())]));
            context.PSSetConstantBuffers(0, Some(&[Some(self.constants.clone())]));
            context.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            context.OMSetBlendState(None, None, u32::MAX);
            context.OMSetDepthStencilState(&self.depth, 0);
            context.RSSetState(&self.raster[usize::from(wire) * 2 + usize::from(options.camera.cull_back)]);

            for batch in &built.batches {
                if visible.get(batch.part).is_none_or(|&v| v == 0) {
                    continue;
                }
                let texture = textures
                    .filter(|_| options.camera.textures && !batch.texture.is_empty())
                    .and_then(|set| self.load_texture(&batch.texture, set));
                constants.base = [batch.base[0], batch.base[1], batch.base[2], 1.0];
                constants.flags = [f32::from(u8::from(texture.is_some())), f32::from(u8::from(wire)), 0.0, 0.0];
                context.UpdateSubresource(&self.constants, 0, None, std::ptr::from_ref(&constants).cast(), 0, 0);
                context.PSSetShaderResources(0, Some(&[texture]));
                context.DrawIndexed(batch.count, batch.first, 0);
            }

            context.PSSetShaderResources(0, Some(&[None]));
            context.OMSetRenderTargets(Some(&previous_rtv), previous_dsv.as_ref());
        }
    }
}
