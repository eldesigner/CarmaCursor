use std::ffi::c_void;
use std::ptr::copy_nonoverlapping;

use windows::core::Interface;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_1,
    D3D_FEATURE_LEVEL_11_0, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, D3D_SRV_DIMENSION_BUFFER,
};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;

use crate::blood::{GpuBloodCapsule, MAX_GPU_CAPSULES};
use crate::config::BloodColor;

const DXBC_VS_SPLAT: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/vs_splat.dxbc"));
const DXBC_PS_SPLAT: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ps_splat.dxbc"));
const DXBC_VS_FULLSCREEN: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/vs_fullscreen.dxbc"));
const DXBC_PS_BLOOD_RESOLVE: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/ps_blood_resolve.dxbc"));
const DXBC_VS_HAND_QUAD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/vs_hand_quad.dxbc"));
const DXBC_PS_HAND_3D: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ps_hand_3d.dxbc"));

/// Normalized UV hotspot of the pointing index fingertip inside the 3D hand quad.
pub const HAND_HOTSPOT_UV: (f32, f32) = (0.125, 0.125);

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SceneCB {
    screen_size: [f32; 2],
    inv_screen_size: [f32; 2],
    hand_quad_origin: [f32; 2],
    hand_quad_size: [f32; 2],
    hand_pitch: f32,
    hand_roll: f32,
    click_anim: f32,
    time: f32,
    blood_bright: [f32; 3],
    bake_mode: f32,
    blood_deep: [f32; 3],
    _pad0: f32,
}

pub struct HandPose {
    pub cursor_x: i32,
    pub cursor_y: i32,
    pub quad_size: f32,
    pub pitch: f32,
    pub roll: f32,
    pub click_anim: f32,
    pub time: f32,
}

pub struct GpuCore {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
    vs_splat: ID3D11VertexShader,
    ps_splat: ID3D11PixelShader,
    vs_fullscreen: ID3D11VertexShader,
    ps_blood_resolve: ID3D11PixelShader,
    vs_hand_quad: ID3D11VertexShader,
    ps_hand_3d: ID3D11PixelShader,
    scene_cb: ID3D11Buffer,
    capsule_buf: ID3D11Buffer,
    capsule_srv: ID3D11ShaderResourceView,
    blend_additive: ID3D11BlendState,
    blend_premul: ID3D11BlendState,
    raster_no_scissor: ID3D11RasterizerState,
    raster_scissor: ID3D11RasterizerState,
    sampler_linear: ID3D11SamplerState,
}

impl GpuCore {
    pub fn new() -> Result<Self, String> {
        unsafe {
            let feature_levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1];
            let mut device: Option<ID3D11Device> = None;
            let mut context: Option<ID3D11DeviceContext> = None;

            let hr = D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            );
            if hr.is_err() {
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_WARP,
                    None,
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    Some(&feature_levels),
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut context),
                )
                .map_err(|e| format!("D3D11CreateDevice failed: {e}"))?;
            }

            let device = device.ok_or("Missing ID3D11Device")?;
            let context = context.ok_or("Missing ID3D11DeviceContext")?;

            let vs_splat = create_vs(&device, DXBC_VS_SPLAT, "VS_Splat")?;
            let ps_splat = create_ps(&device, DXBC_PS_SPLAT, "PS_Splat")?;
            let vs_fullscreen = create_vs(&device, DXBC_VS_FULLSCREEN, "VS_Fullscreen")?;
            let ps_blood_resolve = create_ps(&device, DXBC_PS_BLOOD_RESOLVE, "PS_BloodResolve")?;
            let vs_hand_quad = create_vs(&device, DXBC_VS_HAND_QUAD, "VS_HandQuad")?;
            let ps_hand_3d = create_ps(&device, DXBC_PS_HAND_3D, "PS_Hand3D")?;

            // Scene constant buffer
            let cb_desc = D3D11_BUFFER_DESC {
                ByteWidth: std::mem::size_of::<SceneCB>() as u32,
                Usage: D3D11_USAGE_DYNAMIC,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                MiscFlags: 0,
                StructureByteStride: 0,
            };
            let mut scene_cb = None;
            device
                .CreateBuffer(&cb_desc, None, Some(&mut scene_cb))
                .map_err(|e| format!("CreateBuffer(SceneCB): {e}"))?;
            let scene_cb = scene_cb.ok_or("Null SceneCB")?;

            // StructuredBuffer for GpuBloodCapsule instances
            let stride = std::mem::size_of::<GpuBloodCapsule>() as u32;
            let sb_desc = D3D11_BUFFER_DESC {
                ByteWidth: stride * (MAX_GPU_CAPSULES as u32),
                Usage: D3D11_USAGE_DYNAMIC,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                MiscFlags: D3D11_RESOURCE_MISC_BUFFER_STRUCTURED.0 as u32,
                StructureByteStride: stride,
            };
            let mut capsule_buf = None;
            device
                .CreateBuffer(&sb_desc, None, Some(&mut capsule_buf))
                .map_err(|e| format!("CreateBuffer(Capsules): {e}"))?;
            let capsule_buf = capsule_buf.ok_or("Null capsule_buf")?;

            let srv_desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_UNKNOWN,
                ViewDimension: D3D_SRV_DIMENSION_BUFFER,
                Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
                    Buffer: D3D11_BUFFER_SRV {
                        Anonymous1: D3D11_BUFFER_SRV_0 { FirstElement: 0 },
                        Anonymous2: D3D11_BUFFER_SRV_1 {
                            NumElements: MAX_GPU_CAPSULES as u32,
                        },
                    },
                },
            };
            let mut capsule_srv = None;
            device
                .CreateShaderResourceView(&capsule_buf, Some(&srv_desc), Some(&mut capsule_srv))
                .map_err(|e| format!("CreateSRV(Capsules): {e}"))?;
            let capsule_srv = capsule_srv.ok_or("Null capsule_srv")?;

            // Additive blend state for Pass 1 fluid height accumulation
            let mut add_desc = D3D11_BLEND_DESC::default();
            add_desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_ONE,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_ONE,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            let mut blend_additive = None;
            device
                .CreateBlendState(&add_desc, Some(&mut blend_additive))
                .map_err(|e| format!("CreateBlendState(add): {e}"))?;
            let blend_additive = blend_additive.ok_or("Null blend_additive")?;

            // Premultiplied alpha blend state for Pass 2 & Pass 3 onto composition backbuffer
            let mut pm_desc = D3D11_BLEND_DESC::default();
            pm_desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            let mut blend_premul = None;
            device
                .CreateBlendState(&pm_desc, Some(&mut blend_premul))
                .map_err(|e| format!("CreateBlendState(premul): {e}"))?;
            let blend_premul = blend_premul.ok_or("Null blend_premul")?;

            // Rasterizer states (normal & scissor-enabled)
            let rs_base = D3D11_RASTERIZER_DESC {
                FillMode: D3D11_FILL_SOLID,
                CullMode: D3D11_CULL_NONE,
                ScissorEnable: false.into(),
                DepthClipEnable: true.into(),
                ..Default::default()
            };
            let mut raster_no_scissor = None;
            device
                .CreateRasterizerState(&rs_base, Some(&mut raster_no_scissor))
                .map_err(|e| format!("CreateRasterizerState: {e}"))?;
            let raster_no_scissor = raster_no_scissor.ok_or("Null raster_no_scissor")?;

            let mut rs_sc = rs_base;
            rs_sc.ScissorEnable = true.into();
            let mut raster_scissor = None;
            device
                .CreateRasterizerState(&rs_sc, Some(&mut raster_scissor))
                .map_err(|e| format!("CreateRasterizerState(scissor): {e}"))?;
            let raster_scissor = raster_scissor.ok_or("Null raster_scissor")?;

            // Linear clamp sampler
            let samp_desc = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                MaxLOD: f32::MAX,
                ComparisonFunc: D3D11_COMPARISON_NEVER,
                ..Default::default()
            };
            let mut sampler_linear = None;
            device
                .CreateSamplerState(&samp_desc, Some(&mut sampler_linear))
                .map_err(|e| format!("CreateSamplerState: {e}"))?;
            let sampler_linear = sampler_linear.ok_or("Null sampler_linear")?;

            Ok(Self {
                device,
                context,
                vs_splat,
                ps_splat,
                vs_fullscreen,
                ps_blood_resolve,
                vs_hand_quad,
                ps_hand_3d,
                scene_cb,
                capsule_buf,
                capsule_srv,
                blend_additive,
                blend_premul,
                raster_no_scissor,
                raster_scissor,
                sampler_linear,
            })
        }
    }

    /// Bakes the sculpted 3D severed hand at `size x size` on the GPU with 2x2 supersampling,
    /// returning `(rgba_bytes, (hotspot_x, hotspot_y))` for Windows HCURSOR and tray HICON creation.
    pub fn bake_hand_rgba(
        &self,
        size: u32,
        blood_color: BloodColor,
    ) -> Result<(Vec<u8>, (u32, u32)), String> {
        let size = size.max(16);
        let (blood_bright, blood_deep) = blood_color.rgb_pair();
        unsafe {
            let rt_desc = D3D11_TEXTURE2D_DESC {
                Width: size,
                Height: size,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let mut rt_tex = None;
            self.device
                .CreateTexture2D(&rt_desc, None, Some(&mut rt_tex))
                .map_err(|e| format!("Bake CreateTexture2D(RT): {e}"))?;
            let rt_tex = rt_tex.ok_or("Null bake rt_tex")?;

            let mut rtv = None;
            self.device
                .CreateRenderTargetView(&rt_tex, None, Some(&mut rtv))
                .map_err(|e| format!("Bake CreateRTV: {e}"))?;
            let rtv = rtv.ok_or("Null bake rtv")?;

            let mut st_desc = rt_desc;
            st_desc.Usage = D3D11_USAGE_STAGING;
            st_desc.BindFlags = 0;
            st_desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            let mut staging = None;
            self.device
                .CreateTexture2D(&st_desc, None, Some(&mut staging))
                .map_err(|e| format!("Bake CreateTexture2D(Staging): {e}"))?;
            let staging = staging.ok_or("Null bake staging")?;

            let clear = [0.0f32, 0.0, 0.0, 0.0];
            self.context.ClearRenderTargetView(&rtv, &clear);

            let cb = SceneCB {
                screen_size: [size as f32, size as f32],
                inv_screen_size: [1.0 / size as f32, 1.0 / size as f32],
                hand_quad_origin: [0.0, 0.0],
                hand_quad_size: [size as f32, size as f32],
                hand_pitch: 0.0,
                hand_roll: 0.0,
                click_anim: 0.0,
                time: 0.0,
                blood_bright,
                bake_mode: 1.0,
                blood_deep,
                _pad0: 0.0,
            };
            self.upload_cb(&cb);

            let vp = D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: size as f32,
                Height: size as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            };
            self.context.RSSetViewports(Some(&[vp]));
            self.context.RSSetState(&self.raster_no_scissor);
            self.context
                .OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
            self.context
                .OMSetBlendState(&self.blend_premul, None, 0xFFFF_FFFF);
            self.context
                .IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            self.context.VSSetShader(&self.vs_hand_quad, None);
            self.context.PSSetShader(&self.ps_hand_3d, None);
            self.context
                .VSSetConstantBuffers(0, Some(&[Some(self.scene_cb.clone())]));
            self.context
                .PSSetConstantBuffers(0, Some(&[Some(self.scene_cb.clone())]));
            self.context.Draw(6, 0);

            self.context.OMSetRenderTargets(None, None);
            self.context.CopyResource(&staging, &rt_tex);

            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .map_err(|e| format!("Bake Map: {e}"))?;

            let mut rgba = vec![0u8; (size * size * 4) as usize];
            let src_pitch = mapped.RowPitch as usize;
            let src_base = mapped.pData as *const u8;
            for y in 0..size as usize {
                let row = std::slice::from_raw_parts(src_base.add(y * src_pitch), size as usize * 4);
                for x in 0..size as usize {
                    let b = row[x * 4];
                    let g = row[x * 4 + 1];
                    let r = row[x * 4 + 2];
                    let a = row[x * 4 + 3];
                    // Un-premultiply for Win32 CreateIconIndirect RGBA -> BGRA bitmap
                    let (ur, ug, ub) = if a > 0 && a < 255 {
                        let af = a as u32;
                        (
                            ((r as u32 * 255) / af).min(255) as u8,
                            ((g as u32 * 255) / af).min(255) as u8,
                            ((b as u32 * 255) / af).min(255) as u8,
                        )
                    } else {
                        (r, g, b)
                    };
                    let dst = (y * size as usize + x) * 4;
                    rgba[dst] = ur;
                    rgba[dst + 1] = ug;
                    rgba[dst + 2] = ub;
                    rgba[dst + 3] = a;
                }
            }
            self.context.Unmap(&staging, 0);

            let hx = ((HAND_HOTSPOT_UV.0 * size as f32).round() as u32).min(size - 1);
            let hy = ((HAND_HOTSPOT_UV.1 * size as f32).round() as u32).min(size - 1);
            Ok((rgba, (hx, hy)))
        }
    }

    unsafe fn upload_cb(&self, cb: &SceneCB) {
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        if self
            .context
            .Map(&self.scene_cb, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))
            .is_ok()
        {
            copy_nonoverlapping(cb as *const SceneCB, mapped.pData as *mut SceneCB, 1);
            self.context.Unmap(&self.scene_cb, 0);
        }
    }

    unsafe fn upload_capsules(&self, capsules: &[GpuBloodCapsule]) -> u32 {
        let count = capsules.len().min(MAX_GPU_CAPSULES);
        if count == 0 {
            return 0;
        }
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        if self
            .context
            .Map(
                &self.capsule_buf,
                0,
                D3D11_MAP_WRITE_DISCARD,
                0,
                Some(&mut mapped),
            )
            .is_ok()
        {
            copy_nonoverlapping(
                capsules.as_ptr(),
                mapped.pData as *mut GpuBloodCapsule,
                count,
            );
            self.context.Unmap(&self.capsule_buf, 0);
            count as u32
        } else {
            0
        }
    }
}

pub struct GpuOverlay {
    pub core: GpuCore,
    swap_chain: IDXGISwapChain1,
    _dcomp_device: IDCompositionDevice,
    _dcomp_target: IDCompositionTarget,
    _dcomp_visual: IDCompositionVisual,
    backbuffer_rtv: ID3D11RenderTargetView,
    fluid_rtv: ID3D11RenderTargetView,
    fluid_srv: ID3D11ShaderResourceView,
    pub vx: i32,
    pub vy: i32,
    pub vw: i32,
    pub vh: i32,
    was_dirty: bool,
}

impl GpuOverlay {
    pub fn new(hwnd_raw: *mut c_void, vx: i32, vy: i32, vw: i32, vh: i32) -> Result<Self, String> {
        let core = GpuCore::new()?;
        let vw = vw.max(1);
        let vh = vh.max(1);

        unsafe {
            let dxgi_device: IDXGIDevice = core
                .device
                .cast()
                .map_err(|e| format!("Cast IDXGIDevice: {e}"))?;
            let adapter: IDXGIAdapter = dxgi_device
                .GetAdapter()
                .map_err(|e| format!("GetAdapter: {e}"))?;
            let factory: IDXGIFactory2 = adapter
                .GetParent()
                .map_err(|e| format!("GetParent(IDXGIFactory2): {e}"))?;

            let sc_desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: vw as u32,
                Height: vh as u32,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: 0,
            };

            let swap_chain = factory
                .CreateSwapChainForComposition(&core.device, &sc_desc, None)
                .map_err(|e| format!("CreateSwapChainForComposition: {e}"))?;

            let dcomp_device: IDCompositionDevice = DCompositionCreateDevice(&dxgi_device)
                .map_err(|e| format!("DCompositionCreateDevice: {e}"))?;
            let dcomp_target = dcomp_device
                .CreateTargetForHwnd(HWND(hwnd_raw), true)
                .map_err(|e| format!("CreateTargetForHwnd: {e}"))?;
            let dcomp_visual = dcomp_device
                .CreateVisual()
                .map_err(|e| format!("CreateVisual: {e}"))?;

            dcomp_visual
                .SetContent(&swap_chain)
                .map_err(|e| format!("Visual::SetContent: {e}"))?;
            dcomp_target
                .SetRoot(&dcomp_visual)
                .map_err(|e| format!("Target::SetRoot: {e}"))?;
            dcomp_device
                .Commit()
                .map_err(|e| format!("DComp::Commit: {e}"))?;

            let backbuffer_rtv = create_backbuffer_rtv(&core.device, &swap_chain)?;
            let (fluid_rtv, fluid_srv) =
                create_fluid_target(&core.device, vw as u32, vh as u32)?;

            Ok(Self {
                core,
                swap_chain,
                _dcomp_device: dcomp_device,
                _dcomp_target: dcomp_target,
                _dcomp_visual: dcomp_visual,
                backbuffer_rtv,
                fluid_rtv,
                fluid_srv,
                vx,
                vy,
                vw,
                vh,
                was_dirty: true,
            })
        }
    }

    pub fn bounds(&self) -> (i32, i32, i32, i32) {
        (self.vx, self.vy, self.vw, self.vh)
    }

    pub fn resize(&mut self, vx: i32, vy: i32, vw: i32, vh: i32) {
        let vw = vw.max(1);
        let vh = vh.max(1);
        self.vx = vx;
        self.vy = vy;
        if vw == self.vw && vh == self.vh {
            return;
        }
        unsafe {
            self.core.context.OMSetRenderTargets(None, None);
            let resize_res = self.swap_chain.ResizeBuffers(
                2,
                vw as u32,
                vh as u32,
                DXGI_FORMAT_B8G8R8A8_UNORM,
                DXGI_SWAP_CHAIN_FLAG(0),
            );
            if resize_res.is_ok() {
                if let Ok(rtv) = create_backbuffer_rtv(&self.core.device, &self.swap_chain) {
                    self.backbuffer_rtv = rtv;
                }
                if let Ok((frtv, fsrv)) = create_fluid_target(&self.core.device, vw as u32, vh as u32)
                {
                    self.fluid_rtv = frtv;
                    self.fluid_srv = fsrv;
                }
                self.vw = vw;
                self.vh = vh;
                self.was_dirty = true;
            }
        }
    }

    pub fn render_frame(
        &mut self,
        capsules: &[GpuBloodCapsule],
        blood_bounds: Option<(i32, i32, i32, i32)>,
        hand: Option<&HandPose>,
        blood_color: BloodColor,
    ) {
        let nothing_to_draw = capsules.is_empty() && hand.is_none();
        if nothing_to_draw && !self.was_dirty {
            return;
        }
        let (blood_bright, blood_deep) = blood_color.rgb_pair();

        unsafe {
            let ctx = &self.core.context;
            let clear = [0.0f32, 0.0, 0.0, 0.0];

            let vp = D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: self.vw as f32,
                Height: self.vh as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            };
            ctx.RSSetViewports(Some(&[vp]));
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);

            let (hand_origin, hand_size, pitch, roll, click_anim, time) = if let Some(h) = hand {
                let hx = HAND_HOTSPOT_UV.0 * h.quad_size;
                let hy = HAND_HOTSPOT_UV.1 * h.quad_size;
                let ox = (h.cursor_x - self.vx) as f32 - hx;
                let oy = (h.cursor_y - self.vy) as f32 - hy;
                (
                    [ox, oy],
                    [h.quad_size, h.quad_size],
                    h.pitch,
                    h.roll,
                    h.click_anim,
                    h.time,
                )
            } else {
                ([0.0, 0.0], [1.0, 1.0], 0.0, 0.0, 0.0, 0.0)
            };

            let cb = SceneCB {
                screen_size: [self.vw as f32, self.vh as f32],
                inv_screen_size: [1.0 / self.vw as f32, 1.0 / self.vh as f32],
                hand_quad_origin: hand_origin,
                hand_quad_size: hand_size,
                hand_pitch: pitch,
                hand_roll: roll,
                click_anim,
                time,
                blood_bright,
                bake_mode: 0.0,
                blood_deep,
                _pad0: 0.0,
            };
            self.core.upload_cb(&cb);
            ctx.VSSetConstantBuffers(0, Some(&[Some(self.core.scene_cb.clone())]));
            ctx.PSSetConstantBuffers(0, Some(&[Some(self.core.scene_cb.clone())]));
            ctx.PSSetSamplers(0, Some(&[Some(self.core.sampler_linear.clone())]));

            // Clear swapchain backbuffer
            ctx.ClearRenderTargetView(&self.backbuffer_rtv, &clear);

            // --- Stage 1 & 2: Fluid Blood Metaball Heightfield + PBR Liquid Resolve ---
            if !capsules.is_empty() {
                if let Some((left, top, right, bottom)) = blood_bounds {
                    let count = self.core.upload_capsules(capsules);
                    if count > 0 {
                        // Unbind fluid_srv before writing to fluid_rtv
                        ctx.PSSetShaderResources(1, Some(&[None]));

                        ctx.ClearRenderTargetView(&self.fluid_rtv, &clear);
                        ctx.OMSetRenderTargets(Some(&[Some(self.fluid_rtv.clone())]), None);
                        ctx.OMSetBlendState(&self.core.blend_additive, None, 0xFFFF_FFFF);
                        ctx.RSSetState(&self.core.raster_no_scissor);

                        ctx.VSSetShader(&self.core.vs_splat, None);
                        ctx.PSSetShader(&self.core.ps_splat, None);
                        ctx.VSSetShaderResources(0, Some(&[Some(self.core.capsule_srv.clone())]));
                        ctx.PSSetShaderResources(0, Some(&[Some(self.core.capsule_srv.clone())]));
                        ctx.DrawInstanced(6, count, 0, 0);

                        // Pass 2: Resolve fluid surface onto backbuffer inside active scissor rect
                        ctx.OMSetRenderTargets(Some(&[Some(self.backbuffer_rtv.clone())]), None);
                        ctx.OMSetBlendState(&self.core.blend_premul, None, 0xFFFF_FFFF);
                        ctx.RSSetState(&self.core.raster_scissor);
                        let sc_rect = RECT {
                            left,
                            top,
                            right,
                            bottom,
                        };
                        ctx.RSSetScissorRects(Some(&[sc_rect]));

                        ctx.VSSetShader(&self.core.vs_fullscreen, None);
                        ctx.PSSetShader(&self.core.ps_blood_resolve, None);
                        ctx.PSSetShaderResources(1, Some(&[Some(self.fluid_srv.clone())]));
                        ctx.Draw(3, 0);

                        ctx.PSSetShaderResources(1, Some(&[None]));
                    }
                }
            }

            // --- Stage 3: Real-Time Sculpted 3D Severed Hand ---
            if hand.is_some() {
                ctx.OMSetRenderTargets(Some(&[Some(self.backbuffer_rtv.clone())]), None);
                ctx.OMSetBlendState(&self.core.blend_premul, None, 0xFFFF_FFFF);
                ctx.RSSetState(&self.core.raster_no_scissor);
                ctx.VSSetShader(&self.core.vs_hand_quad, None);
                ctx.PSSetShader(&self.core.ps_hand_3d, None);
                ctx.Draw(6, 0);
            }

            // Non-blocking flip so WH_MOUSE_LL on main thread never stalls on VSync
            let _ = self.swap_chain.Present(0, DXGI_PRESENT(0));
        }

        self.was_dirty = !nothing_to_draw;
    }
}

unsafe fn create_backbuffer_rtv(
    device: &ID3D11Device,
    swap_chain: &IDXGISwapChain1,
) -> Result<ID3D11RenderTargetView, String> {
    let backbuffer: ID3D11Texture2D = swap_chain
        .GetBuffer(0)
        .map_err(|e| format!("SwapChain::GetBuffer(0): {e}"))?;
    let mut rtv = None;
    device
        .CreateRenderTargetView(&backbuffer, None, Some(&mut rtv))
        .map_err(|e| format!("CreateRenderTargetView(backbuffer): {e}"))?;
    rtv.ok_or_else(|| "Null backbuffer RTV".to_string())
}

unsafe fn create_fluid_target(
    device: &ID3D11Device,
    width: u32,
    height: u32,
) -> Result<(ID3D11RenderTargetView, ID3D11ShaderResourceView), String> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width.max(1),
        Height: height.max(1),
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_R16G16B16A16_FLOAT,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut tex = None;
    device
        .CreateTexture2D(&desc, None, Some(&mut tex))
        .map_err(|e| format!("CreateTexture2D(fluid): {e}"))?;
    let tex = tex.ok_or("Null fluid texture")?;

    let mut rtv = None;
    device
        .CreateRenderTargetView(&tex, None, Some(&mut rtv))
        .map_err(|e| format!("CreateRTV(fluid): {e}"))?;
    let rtv = rtv.ok_or("Null fluid RTV")?;

    let mut srv = None;
    device
        .CreateShaderResourceView(&tex, None, Some(&mut srv))
        .map_err(|e| format!("CreateSRV(fluid): {e}"))?;
    let srv = srv.ok_or("Null fluid SRV")?;

    Ok((rtv, srv))
}

unsafe fn create_vs(
    device: &ID3D11Device,
    dxbc: &[u8],
    name: &str,
) -> Result<ID3D11VertexShader, String> {
    let mut vs = None;
    device
        .CreateVertexShader(dxbc, None, Some(&mut vs))
        .map_err(|e| format!("CreateVertexShader({name}): {e}"))?;
    vs.ok_or_else(|| format!("Null VS for {name}"))
}

unsafe fn create_ps(
    device: &ID3D11Device,
    dxbc: &[u8],
    name: &str,
) -> Result<ID3D11PixelShader, String> {
    let mut ps = None;
    device
        .CreatePixelShader(dxbc, None, Some(&mut ps))
        .map_err(|e| format!("CreatePixelShader({name}): {e}"))?;
    ps.ok_or_else(|| format!("Null PS for {name}"))
}

/// Computes the exact live 3D severed wrist offset (in screen pixels from cursor hotspot)
/// matching `worldToHandLocal` in `shaders.hlsl` so blood spurts directly from the swinging stump.
pub fn wrist_offset_3d(quad_size: f32, pitch: f32, roll: f32) -> (i32, i32) {
    // Local vector from fingertip (-0.22, 1.05, 0.03) to severed wrist center (0.01, -0.60, 0.01)
    let mut v = [0.23f32, -1.65, -0.02];

    // Inverse of rotZ(-0.76) => rotZ(+0.76)
    v = rot_z(v, 0.76);
    // Inverse of rotY(0.30) => rotY(-0.30)
    v = rot_y(v, -0.30);
    // Inverse of rotX(-0.24) => rotX(+0.24)
    v = rot_x(v, 0.24);
    // Dynamic inertia pitch & roll around fingertip
    v = rot_x(v, pitch);
    v = rot_y(v, roll);

    // Camera plane spans [-1.20, +1.20] across quad_size (width = 2.40, +Y_world is up = -Y_screen)
    let px_per_unit = quad_size / 2.40;
    let dx = (v[0] * px_per_unit).round() as i32;
    let dy = (-v[1] * px_per_unit).round() as i32;
    (dx, dy)
}

fn rot_x(p: [f32; 3], a: f32) -> [f32; 3] {
    let (s, c) = a.sin_cos();
    [p[0], c * p[1] - s * p[2], s * p[1] + c * p[2]]
}

fn rot_y(p: [f32; 3], a: f32) -> [f32; 3] {
    let (s, c) = a.sin_cos();
    [c * p[0] + s * p[2], p[1], -s * p[0] + c * p[2]]
}

fn rot_z(p: [f32; 3], a: f32) -> [f32; 3] {
    let (s, c) = a.sin_cos();
    [c * p[0] - s * p[1], s * p[0] + c * p[1], p[2]]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shaders_compile_and_bake_3d_hand() {
        let core = GpuCore::new().expect("D3D11 + HLSL shaders must initialize cleanly");
        let (rgba, (hx, hy)) = core
            .bake_hand_rgba(128, BloodColor::Scarlet)
            .expect("GPU 3D hand bake must succeed");
        assert_eq!(rgba.len(), 128 * 128 * 4);
        assert!(hx < 32 && hy < 32, "hotspot ({hx}, {hy}) should be near top-left");

        let solid_pixels = rgba.chunks_exact(4).filter(|p| p[3] > 220).count();
        let transparent_pixels = rgba.chunks_exact(4).filter(|p| p[3] == 0).count();
        assert!(
            solid_pixels > 1500,
            "expected substantial 3D hand body pixels, got {solid_pixels}"
        );
        assert!(
            transparent_pixels > 3000,
            "expected transparent background around 3D hand, got {transparent_pixels}"
        );

        let (wx, wy) = wrist_offset_3d(160.0, 0.0, 0.0);
        assert!(wx > 30 && wy > 30, "3D wrist offset ({wx}, {wy}) must be down-right");

        // Optional visual inspection dump when CARMA_PREVIEW_DIR is set
        if let Ok(dir) = std::env::var("CARMA_PREVIEW_DIR") {
            let dir_path = std::path::PathBuf::from(dir);
            let _ = std::fs::create_dir_all(&dir_path);
            let (rgba256, (hx256, hy256)) =
                core.bake_hand_rgba(256, BloodColor::Scarlet).unwrap();
            save_checker_preview_png(&dir_path.join("hand_preview.png"), &rgba256, 256, 256, Some((hx256, hy256)));
            let blood_rgba = render_blood_preview(&core, 512, 512);
            save_checker_preview_png(&dir_path.join("blood_preview.png"), &blood_rgba, 512, 512, None);
        }
    }

    fn render_blood_preview(core: &GpuCore, w: u32, h: u32) -> Vec<u8> {
        use crate::blood::BloodSim;
        use crate::config::Intensity;

        let mut sim = BloodSim::new(2026);
        sim.on_click(150, 90, (50, 50), Intensity::High);
        sim.on_move(260, 140, 1000, (50, 50), Intensity::High);
        sim.on_move(410, 180, 1016, (50, 50), Intensity::High);
        for _ in 0..38 {
            sim.update(0.04, (0, 0, w as i32, h as i32));
        }
        sim.on_click(310, 210, (50, 50), Intensity::Medium);
        for _ in 0..8 {
            sim.update(0.03, (0, 0, w as i32, h as i32));
        }

        let (capsules, _) = sim.build_gpu_capsules(0, 0, w as i32, h as i32, 1.15);
        unsafe {
            let (fluid_rtv, fluid_srv) = create_fluid_target(&core.device, w, h).unwrap();
            let rt_desc = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let mut out_tex = None;
            core.device.CreateTexture2D(&rt_desc, None, Some(&mut out_tex)).unwrap();
            let out_tex = out_tex.unwrap();
            let mut out_rtv = None;
            core.device.CreateRenderTargetView(&out_tex, None, Some(&mut out_rtv)).unwrap();
            let out_rtv = out_rtv.unwrap();

            let mut st_desc = rt_desc;
            st_desc.Usage = D3D11_USAGE_STAGING;
            st_desc.BindFlags = 0;
            st_desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            let mut staging = None;
            core.device.CreateTexture2D(&st_desc, None, Some(&mut staging)).unwrap();
            let staging = staging.unwrap();

            let ctx = &core.context;
            let clear = [0.0f32, 0.0, 0.0, 0.0];
            ctx.ClearRenderTargetView(&fluid_rtv, &clear);
            ctx.ClearRenderTargetView(&out_rtv, &clear);

            let (blood_bright, blood_deep) = BloodColor::Scarlet.rgb_pair();
            let cb = SceneCB {
                screen_size: [w as f32, h as f32],
                inv_screen_size: [1.0 / w as f32, 1.0 / h as f32],
                hand_quad_origin: [280.0, 180.0],
                hand_quad_size: [170.0, 170.0],
                hand_pitch: -0.14,
                hand_roll: 0.18,
                click_anim: 0.35,
                time: 1.2,
                blood_bright,
                bake_mode: 0.0,
                blood_deep,
                _pad0: 0.0,
            };
            core.upload_cb(&cb);
            let count = core.upload_capsules(capsules);

            let vp = D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: w as f32,
                Height: h as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            };
            ctx.RSSetViewports(Some(&[vp]));
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetConstantBuffers(0, Some(&[Some(core.scene_cb.clone())]));
            ctx.PSSetConstantBuffers(0, Some(&[Some(core.scene_cb.clone())]));
            ctx.PSSetSamplers(0, Some(&[Some(core.sampler_linear.clone())]));

            ctx.OMSetRenderTargets(Some(&[Some(fluid_rtv)]), None);
            ctx.OMSetBlendState(&core.blend_additive, None, 0xFFFF_FFFF);
            ctx.RSSetState(&core.raster_no_scissor);
            ctx.VSSetShader(&core.vs_splat, None);
            ctx.PSSetShader(&core.ps_splat, None);
            ctx.VSSetShaderResources(0, Some(&[Some(core.capsule_srv.clone())]));
            ctx.PSSetShaderResources(0, Some(&[Some(core.capsule_srv.clone())]));
            ctx.DrawInstanced(6, count, 0, 0);

            ctx.OMSetRenderTargets(Some(&[Some(out_rtv.clone())]), None);
            ctx.OMSetBlendState(&core.blend_premul, None, 0xFFFF_FFFF);
            ctx.VSSetShader(&core.vs_fullscreen, None);
            ctx.PSSetShader(&core.ps_blood_resolve, None);
            ctx.PSSetShaderResources(1, Some(&[Some(fluid_srv)]));
            ctx.Draw(3, 0);
            ctx.PSSetShaderResources(1, Some(&[None]));

            // Also composite live tilted 3D hand onto the scene preview!
            ctx.VSSetShader(&core.vs_hand_quad, None);
            ctx.PSSetShader(&core.ps_hand_3d, None);
            ctx.Draw(6, 0);

            ctx.OMSetRenderTargets(None, None);
            ctx.CopyResource(&staging, &out_tex);

            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)).unwrap();
            let mut premul_rgba = vec![0u8; (w * h * 4) as usize];
            let pitch = mapped.RowPitch as usize;
            let base = mapped.pData as *const u8;
            for y in 0..h as usize {
                let row = std::slice::from_raw_parts(base.add(y * pitch), w as usize * 4);
                for x in 0..w as usize {
                    let dst = (y * w as usize + x) * 4;
                    premul_rgba[dst] = row[x * 4 + 2];
                    premul_rgba[dst + 1] = row[x * 4 + 1];
                    premul_rgba[dst + 2] = row[x * 4];
                    premul_rgba[dst + 3] = row[x * 4 + 3];
                }
            }
            ctx.Unmap(&staging, 0);
            premul_rgba
        }
    }

    fn save_checker_preview_png(
        path: &std::path::Path,
        rgba: &[u8],
        w: u32,
        h: u32,
        hotspot: Option<(u32, u32)>,
    ) {
        // Note: bake_hand_rgba returns straight RGBA; render_blood_preview returns premul RGBA (hotspot == None)
        let is_straight = hotspot.is_some();
        let mut out = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let checker = ((x / 16) + (y / 16)) % 2 == 0;
                // Left half dark theme desktop, right half light theme desktop
                let bg: [f32; 3] = if x < w / 2 {
                    if checker { [34.0, 37.0, 44.0] } else { [46.0, 50.0, 58.0] }
                } else if checker {
                    [232.0, 235.0, 240.0]
                } else {
                    [210.0, 215.0, 222.0]
                };

                let i = ((y * w + x) * 4) as usize;
                let a = rgba[i + 3] as f32 / 255.0;
                let (pr, pg, pb) = if is_straight {
                    (rgba[i] as f32 * a, rgba[i + 1] as f32 * a, rgba[i + 2] as f32 * a)
                } else {
                    (rgba[i] as f32, rgba[i + 1] as f32, rgba[i + 2] as f32)
                };
                out[i] = (pr + bg[0] * (1.0 - a)).clamp(0.0, 255.0) as u8;
                out[i + 1] = (pg + bg[1] * (1.0 - a)).clamp(0.0, 255.0) as u8;
                out[i + 2] = (pb + bg[2] * (1.0 - a)).clamp(0.0, 255.0) as u8;
                out[i + 3] = 255;
            }
        }
        if let Some((hx, hy)) = hotspot {
            // Draw small cyan crosshair around hotspot to verify exact fingertip alignment
            for d in -4i32..=4 {
                for &(px, py) in &[(hx as i32 + d, hy as i32), (hx as i32, hy as i32 + d)] {
                    if px >= 0 && px < w as i32 && py >= 0 && py < h as i32 && d.abs() >= 2 {
                        let idx = ((py as u32 * w + px as u32) * 4) as usize;
                        out[idx] = 0;
                        out[idx + 1] = 255;
                        out[idx + 2] = 255;
                    }
                }
            }
        }
        let file = std::fs::File::create(path).unwrap();
        let mut enc = png::Encoder::new(file, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().unwrap();
        writer.write_image_data(&out).unwrap();
    }
}
