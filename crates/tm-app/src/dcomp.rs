//! DirectComposition + DXGI premultiplied-alpha presenter for true Windows 11 transparency,
//! Acrylic blur (`Off` / `Light` / `Full`), `Tint Opacity`, and native `Mica`.
//!
//! Standard Win32 GDI `BitBlt` surfaces do not pass per-pixel premultiplied alpha (`1..254`)
//! through DWM `SetWindowCompositionAttribute` or transparent glass cleanly. Presenting a
//! 32bpp premultiplied BGRA `LayeredSurface` through a `DXGI_ALPHA_MODE_PREMULTIPLIED`
//! composition swapchain on a `WS_EX_NOREDIRECTIONBITMAP` window matches DeskKeep's
//! GPU-composited transparency while keeping our existing Direct2D / GDI surface rendering intact.

use crate::gdi_util::LayeredSurface;
use std::cell::RefCell;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
    ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG,
    DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIFactory2,
    IDXGISwapChain1, CreateDXGIFactory1,
};
use windows::core::Interface;

struct DCompShared {
    d3d_device: ID3D11Device,
    d3d_ctx: ID3D11DeviceContext,
    dxgi_factory: IDXGIFactory2,
    dcomp_device: IDCompositionDevice,
}

thread_local! {
    static DCOMP_SHARED: RefCell<Option<DCompShared>> = const { RefCell::new(None) };
}

/// Releases cached thread-local D3D11 / DirectComposition COM objects before thread exit.
pub fn shutdown_dcomp() {
    DCOMP_SHARED.with(|cell| {
        if let Ok(mut g) = cell.try_borrow_mut() {
            *g = None;
        }
    });
}

fn with_dcomp_shared<R>(f: impl FnOnce(&DCompShared) -> Option<R>) -> Option<R> {
    DCOMP_SHARED.with(|cell| {
        if cell.borrow().is_none() {
            let shared = init_dcomp_shared()?;
            *cell.borrow_mut() = Some(shared);
        }
        let guard = cell.borrow();
        f(guard.as_ref()?)
    })
}

fn init_dcomp_shared() -> Option<DCompShared> {
    unsafe {
        let levels = [D3D_FEATURE_LEVEL_11_0];
        let mut device_opt: Option<ID3D11Device> = None;
        let mut ctx_opt: Option<ID3D11DeviceContext> = None;
        let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;

        let hr = D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            Default::default(),
            flags,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut device_opt),
            None,
            Some(&mut ctx_opt),
        );
        if hr.is_err() {
            device_opt = None;
            ctx_opt = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                Default::default(),
                flags,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut device_opt),
                None,
                Some(&mut ctx_opt),
            )
            .ok()?;
        }

        let d3d_device = device_opt?;
        let d3d_ctx = ctx_opt?;
        let dxgi_device: IDXGIDevice = d3d_device.cast().ok()?;
        let dxgi_factory: IDXGIFactory2 = CreateDXGIFactory1().ok()?;
        let dcomp_device: IDCompositionDevice = DCompositionCreateDevice(&dxgi_device).ok()?;

        Some(DCompShared {
            d3d_device,
            d3d_ctx,
            dxgi_factory,
            dcomp_device,
        })
    }
}

/// Per-window DirectComposition swapchain presenter.
pub struct DCompPresenter {
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual,
    swap_chain: IDXGISwapChain1,
    width: u32,
    height: u32,
}

impl DCompPresenter {
    pub fn create(hwnd: HWND, width: i32, height: i32) -> Option<Self> {
        if hwnd.0.is_null() {
            return None;
        }
        let w = width.max(1) as u32;
        let h = height.max(1) as u32;
        with_dcomp_shared(|shared| unsafe {
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w,
                Height: h,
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
            let swap_chain = shared
                .dxgi_factory
                .CreateSwapChainForComposition(&shared.d3d_device, &desc, None)
                .ok()?;
            let target = shared.dcomp_device.CreateTargetForHwnd(hwnd, true).ok()?;
            let visual = shared.dcomp_device.CreateVisual().ok()?;
            visual.SetContent(&swap_chain).ok()?;
            target.SetRoot(&visual).ok()?;
            shared.dcomp_device.Commit().ok()?;
            Some(Self {
                _target: target,
                _visual: visual,
                swap_chain,
                width: w,
                height: h,
            })
        })
    }

    /// Uploads premultiplied BGRA pixels from `surf` into the DXGI swapchain and presents.
    pub fn present(&mut self, surf: &LayeredSurface) -> bool {
        let w = surf.width.max(1) as u32;
        let h = surf.height.max(1) as u32;
        with_dcomp_shared(|shared| unsafe {
            let mut resized = false;
            if w != self.width || h != self.height {
                self.swap_chain
                    .ResizeBuffers(
                        2,
                        w,
                        h,
                        DXGI_FORMAT_B8G8R8A8_UNORM,
                        DXGI_SWAP_CHAIN_FLAG(0),
                    )
                    .ok()?;
                self.width = w;
                self.height = h;
                resized = true;
            }
            let backbuf: ID3D11Texture2D = self.swap_chain.GetBuffer(0).ok()?;
            shared.d3d_ctx.UpdateSubresource(
                &backbuf,
                0,
                None,
                surf.pixels().as_ptr().cast(),
                w * 4,
                0,
            );
            let hr = self.swap_chain.Present(0, DXGI_PRESENT(0));
            if hr.is_err() {
                return None;
            }
            if resized {
                let _ = shared.dcomp_device.Commit();
            }
            Some(())
        })
        .is_some()
    }
}
