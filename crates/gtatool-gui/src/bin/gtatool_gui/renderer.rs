//! Dear ImGui's draw lists on Direct3D 11. A texture id is a raw ID3D11ShaderResourceView pointer.
use gtacore::texture::ImageRGBA;
use gtatool_gui::fonts;
use imgui::sys;
use windows::core::{s, Interface, Result, PCSTR};
use windows::Win32::Foundation::{E_FAIL, RECT};
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCompile, D3DCOMPILE_OPTIMIZATION_LEVEL3};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;

const SHADER: &str = r"
cbuffer Frame : register(b0) { float4x4 Projection; };
Texture2D Tex : register(t0);
SamplerState Samp : register(s0);
struct VSIn { float2 pos : POSITION; float2 uv : TEXCOORD0; float4 col : COLOR0; };
struct PSIn { float4 pos : SV_POSITION; float4 col : COLOR0; float2 uv : TEXCOORD0; };
PSIn VSMain(VSIn i) { PSIn o; o.pos = mul(Projection, float4(i.pos, 0.f, 1.f)); o.col = i.col; o.uv = i.uv; return o; }
float4 PSMain(PSIn i) : SV_Target { return i.col * Tex.Sample(Samp, i.uv); }
";

fn failed() -> windows::core::Error {
    windows::core::Error::from_hresult(E_FAIL)
}

/// Compiles one entry point of an HLSL source.
pub fn compile(source: &str, entry: PCSTR, target: PCSTR) -> Result<Vec<u8>> {
    let (mut code, mut errors) = (None, None);
    // Safety: the source slice and the strings outlive the call; the blob is copied before it is dropped.
    unsafe {
        D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            PCSTR::null(),
            None,
            None,
            entry,
            target,
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut code,
            Some(&mut errors),
        )?;
        let blob = code.ok_or_else(failed)?;
        Ok(std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize()).to_vec())
    }
}

/// An immutable or dynamic buffer holding `data`.
pub fn buffer<T: Copy>(device: &ID3D11Device, data: &[T], usage: D3D11_USAGE, bind: D3D11_BIND_FLAG) -> Result<ID3D11Buffer> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: u32::try_from(std::mem::size_of_val(data)).map_err(|_| failed())?,
        Usage: usage,
        BindFlags: bind.0 as u32,
        CPUAccessFlags: if usage == D3D11_USAGE_DYNAMIC { D3D11_CPU_ACCESS_WRITE.0 as u32 } else { 0 },
        ..Default::default()
    };
    let init = D3D11_SUBRESOURCE_DATA { pSysMem: data.as_ptr().cast(), ..Default::default() };
    let mut out = None;
    // Safety: the initial data is ByteWidth bytes long.
    unsafe { device.CreateBuffer(&desc, Some(&init), Some(&mut out))? };
    out.ok_or_else(failed)
}

fn write(context: &ID3D11DeviceContext, target: &ID3D11Buffer, bytes: &[u8], offset: usize, discard: bool) -> Result<()> {
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    let mode = if discard { D3D11_MAP_WRITE_DISCARD } else { D3D11_MAP_WRITE_NO_OVERWRITE };
    // Safety: the caller made the buffer large enough for offset + bytes.len().
    unsafe {
        context.Map(target, 0, mode, 0, Some(&mut mapped))?;
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), mapped.pData.cast::<u8>().add(offset), bytes.len());
        context.Unmap(target, 0);
    }
    Ok(())
}

/// Safety: `data` must point to `size` values that stay valid while the slice is used.
unsafe fn slice<'a, T>(data: *const T, size: i32) -> &'a [T] {
    if data.is_null() || size <= 0 {
        &[]
    } else {
        std::slice::from_raw_parts(data, size as usize)
    }
}

/// Safety: `T` is plain data without padding requirements for reading as bytes.
unsafe fn bytes_of<T>(data: &[T]) -> &[u8] {
    std::slice::from_raw_parts(data.as_ptr().cast(), std::mem::size_of_val(data))
}

/// A texture with a mip chain, for ImGui to draw. Returns 0 when it cannot be made.
pub fn create_texture(device: &ID3D11Device, context: &ID3D11DeviceContext, image: &ImageRGBA) -> usize {
    if !image.valid() {
        return 0;
    }
    let desc = D3D11_TEXTURE2D_DESC {
        Width: image.width,
        Height: image.height,
        MipLevels: 0,
        ArraySize: 1,
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
        MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
        ..Default::default()
    };
    let make = || -> Result<ID3D11ShaderResourceView> {
        // Safety: ImageRGBA::valid() means the pixels are width * height * 4 bytes.
        unsafe {
            let mut texture = None;
            device.CreateTexture2D(&desc, None, Some(&mut texture))?;
            let texture = texture.ok_or_else(failed)?;
            context.UpdateSubresource(&texture, 0, None, image.pixels.as_ptr().cast(), image.width * 4, 0);
            let view_desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
                Format: desc.Format,
                ViewDimension: D3D_SRV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_SRV { MostDetailedMip: 0, MipLevels: u32::MAX },
                },
            };
            let mut view = None;
            device.CreateShaderResourceView(&texture, Some(&view_desc), Some(&mut view))?;
            let view = view.ok_or_else(failed)?;
            context.GenerateMips(&view);
            Ok(view)
        }
    };
    make().map_or(0, |view| view.into_raw() as usize)
}

pub fn destroy_texture(id: usize) {
    if id != 0 {
        // Safety: the id is a pointer create_texture got from into_raw, and the app destroys each id once.
        drop(unsafe { ID3D11ShaderResourceView::from_raw(id as *mut _) });
    }
}

pub struct ImguiRenderer {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    vertex_shader: ID3D11VertexShader,
    pixel_shader: ID3D11PixelShader,
    layout: ID3D11InputLayout,
    constants: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    blend: ID3D11BlendState,
    rasterizer: ID3D11RasterizerState,
    depth: ID3D11DepthStencilState,
    /// (buffer, capacity in elements)
    vertices: Option<(ID3D11Buffer, usize)>,
    indices: Option<(ID3D11Buffer, usize)>,
    font: usize,
}

impl Drop for ImguiRenderer {
    fn drop(&mut self) {
        destroy_texture(self.font);
    }
}

impl ImguiRenderer {
    pub fn new(device: &ID3D11Device, context: &ID3D11DeviceContext) -> Result<ImguiRenderer> {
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
            element(s!("POSITION"), DXGI_FORMAT_R32G32_FLOAT, 0),
            element(s!("TEXCOORD"), DXGI_FORMAT_R32G32_FLOAT, 8),
            element(s!("COLOR"), DXGI_FORMAT_R8G8B8A8_UNORM, 16),
        ];
        let (pixels, width, height) = fonts::atlas_pixels();
        let font = create_texture(device, context, &ImageRGBA { width, height, pixels: pixels.to_vec() });
        fonts::set_atlas_texture(font);
        // Safety: descriptors and byte code are valid locals.
        unsafe {
            let (mut vertex_shader, mut pixel_shader, mut layout) = (None, None, None);
            device.CreateVertexShader(&vs, None, Some(&mut vertex_shader))?;
            device.CreatePixelShader(&ps, None, Some(&mut pixel_shader))?;
            device.CreateInputLayout(&elements, &vs, Some(&mut layout))?;
            let constants = buffer(device, &[0f32; 16], D3D11_USAGE_DYNAMIC, D3D11_BIND_CONSTANT_BUFFER)?;

            let mut sampler = None;
            device.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    ComparisonFunc: D3D11_COMPARISON_ALWAYS,
                    MaxLOD: f32::MAX,
                    ..Default::default()
                },
                Some(&mut sampler),
            )?;
            let mut blend_desc = D3D11_BLEND_DESC::default();
            blend_desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_SRC_ALPHA,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            let mut blend = None;
            device.CreateBlendState(&blend_desc, Some(&mut blend))?;
            let mut rasterizer = None;
            device.CreateRasterizerState(
                &D3D11_RASTERIZER_DESC {
                    FillMode: D3D11_FILL_SOLID,
                    CullMode: D3D11_CULL_NONE,
                    ScissorEnable: true.into(),
                    DepthClipEnable: true.into(),
                    ..Default::default()
                },
                Some(&mut rasterizer),
            )?;
            let mut depth = None;
            device.CreateDepthStencilState(&D3D11_DEPTH_STENCIL_DESC::default(), Some(&mut depth))?;

            Ok(ImguiRenderer {
                device: device.clone(),
                context: context.clone(),
                vertex_shader: vertex_shader.ok_or_else(failed)?,
                pixel_shader: pixel_shader.ok_or_else(failed)?,
                layout: layout.ok_or_else(failed)?,
                constants,
                sampler: sampler.ok_or_else(failed)?,
                blend: blend.ok_or_else(failed)?,
                rasterizer: rasterizer.ok_or_else(failed)?,
                depth: depth.ok_or_else(failed)?,
                vertices: None,
                indices: None,
                font,
            })
        }
    }

    fn reserve(&self, current: &mut Option<(ID3D11Buffer, usize)>, count: usize, size: usize, bind: D3D11_BIND_FLAG) -> Result<()> {
        if current.as_ref().is_some_and(|c| c.1 >= count) {
            return Ok(());
        }
        let capacity = count + 5000;
        let zeros = vec![0u8; capacity * size];
        *current = Some((buffer(&self.device, &zeros, D3D11_USAGE_DYNAMIC, bind)?, capacity));
        Ok(())
    }

    /// Draws into the bound render target.
    ///
    /// Safety: `data` is the draw data of the frame just rendered.
    pub unsafe fn draw(&mut self, data: &sys::ImDrawData) -> Result<()> {
        let (width, height) = (data.DisplaySize.x, data.DisplaySize.y);
        if width <= 0.0 || height <= 0.0 || data.CmdListsCount == 0 {
            return Ok(());
        }
        let lists = slice(data.CmdLists.cast_const(), data.CmdListsCount);

        let mut vertices = self.vertices.take();
        let mut indices = self.indices.take();
        let vertex_size = std::mem::size_of::<sys::ImDrawVert>();
        self.reserve(&mut vertices, data.TotalVtxCount.max(0) as usize, vertex_size, D3D11_BIND_VERTEX_BUFFER)?;
        self.reserve(&mut indices, data.TotalIdxCount.max(0) as usize, 2, D3D11_BIND_INDEX_BUFFER)?;
        self.vertices = vertices;
        self.indices = indices;
        let (Some((vb, _)), Some((ib, _))) = (&self.vertices, &self.indices) else { return Ok(()) };
        let (mut v_at, mut i_at) = (0, 0);
        for (n, &list) in lists.iter().enumerate() {
            let list = &*list;
            let v = bytes_of(slice(list.VtxBuffer.Data, list.VtxBuffer.Size));
            let i = bytes_of(slice(list.IdxBuffer.Data, list.IdxBuffer.Size));
            write(&self.context, vb, v, v_at, n == 0)?;
            write(&self.context, ib, i, i_at, n == 0)?;
            v_at += v.len();
            i_at += i.len();
        }

        let (l, t) = (data.DisplayPos.x, data.DisplayPos.y);
        let (r, b) = (l + width, t + height);
        // Column-major, as HLSL reads a float4x4 from a constant buffer.
        let projection: [f32; 16] = [
            2.0 / (r - l), 0.0, 0.0, 0.0,
            0.0, 2.0 / (t - b), 0.0, 0.0,
            0.0, 0.0, 0.5, 0.0,
            (r + l) / (l - r), (t + b) / (b - t), 0.5, 1.0,
        ];
        write(&self.context, &self.constants, bytes_of(&projection), 0, true)?;

        let c = &self.context;
        c.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: width, Height: height, MaxDepth: 1.0, ..Default::default() }]));
        let stride = vertex_size as u32;
        let offset = 0u32;
        let vb = Some(vb.clone());
        c.IASetVertexBuffers(0, 1, Some(&vb), Some(&stride), Some(&offset));
        c.IASetIndexBuffer(ib, DXGI_FORMAT_R16_UINT, 0);
        c.IASetInputLayout(&self.layout);
        c.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        c.VSSetShader(&self.vertex_shader, None);
        c.VSSetConstantBuffers(0, Some(&[Some(self.constants.clone())]));
        c.PSSetShader(&self.pixel_shader, None);
        c.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
        c.OMSetBlendState(&self.blend, Some(&[0.0; 4]), u32::MAX);
        c.OMSetDepthStencilState(&self.depth, 0);
        c.RSSetState(&self.rasterizer);

        let (mut vertex_base, mut index_base) = (0, 0);
        for &list in lists {
            let list = &*list;
            for cmd in slice(list.CmdBuffer.Data, list.CmdBuffer.Size) {
                if cmd.UserCallback.is_some() {
                    continue;
                }
                let clip = RECT {
                    left: (cmd.ClipRect.x - l) as i32,
                    top: (cmd.ClipRect.y - t) as i32,
                    right: (cmd.ClipRect.z - l) as i32,
                    bottom: (cmd.ClipRect.w - t) as i32,
                };
                if clip.right <= clip.left || clip.bottom <= clip.top {
                    continue;
                }
                c.RSSetScissorRects(Some(&[clip]));
                let raw = cmd.TextureId.cast::<std::ffi::c_void>();
                // Borrowed: the reference count stays with whoever made the texture.
                let view = ID3D11ShaderResourceView::from_raw_borrowed(&raw).cloned();
                c.PSSetShaderResources(0, Some(&[view]));
                c.DrawIndexed(cmd.ElemCount, index_base + cmd.IdxOffset, (vertex_base + cmd.VtxOffset) as i32);
            }
            vertex_base += list.VtxBuffer.Size as u32;
            index_base += list.IdxBuffer.Size as u32;
        }
        c.PSSetShaderResources(0, Some(&[None]));
        Ok(())
    }
}
