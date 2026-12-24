//! Graphics setup that works on as many GPUs as possible.
//!
//! On Windows we try, in order: wgpu on DX12, plain OpenGL (glow), then wgpu
//! on Vulkan. Each stage runs in its own process (see `main.rs`), so a stage
//! that fails at startup simply hands over to the next one. Vulkan is last:
//! on some PCs it hangs instead of failing, and a hang never hands over.
//!
//! Efficiency (measured with a song playing and the pop-out open, on a
//! laptop whose monitor hangs off its discrete GPU): DX12 3.7% of the GPU,
//! 4.4% with see-through windows, OpenGL 3.5%, the integrated GPU 10.2%.
//! So see-through windows are only turned on when the pop-out is in use.
//!
//! Overrides (mostly for debugging):
//! - `FINALE_RENDERER=dx12 | vulkan | glow | default` forces one renderer, no fallback.
//! - `WGPU_BACKEND=...` (wgpu's own variable) is respected: wgpu is tried with
//!   exactly what you set, then OpenGL.
//! - `FINALE_GPU=low | high` uses the integrated (power-saving) or the
//!   discrete (fastest) graphics card. By default Finale uses the card that
//!   drives the main screen, which avoids copying every frame between cards.
//! - `FINALE_TRANSPARENT=0` turns off see-through windows on DirectX 12.

use eframe::egui_wgpu::{NativeAdapterSelectorMethod, WgpuSetup, WgpuSetupCreateNew};
use eframe::wgpu::{self, Backends};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Whether windows can be see-through (only on DirectX 12, where wgpu can
/// present into a DirectComposition visual that keeps the alpha).
static TRANSPARENT: AtomicBool = AtomicBool::new(false);

/// True when a window's background can show the desktop behind it.
pub fn transparent_windows() -> bool {
    TRANSPARENT.load(Ordering::Relaxed)
}

/// Running on DX12 without see-through windows: a restart (with the pop-out
/// on) would turn them on.
static TRANSPARENT_ON_RESTART: AtomicBool = AtomicBool::new(false);

pub fn transparent_after_restart() -> bool {
    TRANSPARENT_ON_RESTART.load(Ordering::Relaxed)
}

/// Env var the launcher uses to tell the next process which stage to run.
pub const STAGE_VAR: &str = "FINALE_STAGE";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Renderer {
    /// wgpu on DirectX 12 (Windows).
    Dx12,
    /// wgpu on Vulkan.
    Vulkan,
    /// wgpu with its own default backend choice (and `WGPU_BACKEND`, if set).
    Default,
    /// OpenGL through glow: the most widely supported fallback.
    Glow,
}

impl Renderer {
    pub fn name(self) -> &'static str {
        match self {
            Renderer::Dx12 => "dx12",
            Renderer::Vulkan => "vulkan",
            Renderer::Default => "default",
            Renderer::Glow => "glow",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "dx12" | "d3d12" => Some(Renderer::Dx12),
            "vulkan" | "vk" => Some(Renderer::Vulkan),
            "default" | "wgpu" => Some(Renderer::Default),
            "glow" | "gl" | "opengl" => Some(Renderer::Glow),
            _ => None,
        }
    }
}

/// Which renderers to try, in order, and which one this process is running.
pub struct Plan {
    pub chain: Vec<Renderer>,
    pub stage: usize,
}

impl Plan {
    pub fn from_env() -> Self {
        let forced = std::env::var("FINALE_RENDERER").ok().and_then(|v| Renderer::parse(&v));
        let wgpu_backend_set = std::env::var_os("WGPU_BACKEND").is_some();
        let stage = std::env::var(STAGE_VAR).ok().and_then(|v| v.parse().ok()).unwrap_or(0);
        Self::new(cfg!(windows), wgpu_backend_set, forced, stage)
    }

    pub fn new(windows: bool, wgpu_backend_set: bool, forced: Option<Renderer>, stage: usize) -> Self {
        let chain = match forced {
            Some(r) => vec![r],
            None if wgpu_backend_set => vec![Renderer::Default, Renderer::Glow],
            None if windows => vec![Renderer::Dx12, Renderer::Glow, Renderer::Vulkan],
            None => vec![Renderer::Default, Renderer::Glow],
        };
        let stage = stage.min(chain.len() - 1);
        Self { chain, stage }
    }
}

/// Which graphics card to use when a PC has two.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GpuPreference {
    /// The card driving the main screen (Windows lists it first). Measured
    /// on a laptop with its monitor on the discrete card: 4.4% of that card,
    /// against 10.2% of the integrated one plus a copy of every frame.
    MainScreen,
    /// The integrated, power-saving card.
    LowPower,
    /// The discrete, fastest card.
    HighPerformance,
}

pub fn gpu_preference() -> GpuPreference {
    match std::env::var("FINALE_GPU").ok().as_deref().map(str::to_ascii_lowercase).as_deref() {
        Some("high" | "discrete" | "performance" | "fast") => GpuPreference::HighPerformance,
        Some("low" | "integrated" | "power" | "saving") => GpuPreference::LowPower,
        _ => GpuPreference::MainScreen,
    }
}

/// Lower is better: a real GPU beats virtual or unknown adapters and
/// software rendering; among real ones `pref` decides, and then the order
/// the system lists them in (`index`, main screen's card first).
fn adapter_rank(device_type: wgpu::DeviceType, index: usize, pref: GpuPreference) -> (u8, u8, usize) {
    use wgpu::DeviceType::*;
    let class = match device_type {
        DiscreteGpu | IntegratedGpu => 0,
        VirtualGpu => 1,
        Other => 2,
        Cpu => 3,
    };
    let wanted = match (device_type, pref) {
        (IntegratedGpu, GpuPreference::LowPower) | (DiscreteGpu, GpuPreference::HighPerformance) => 0,
        (_, GpuPreference::MainScreen) => 0,
        _ => 1,
    };
    (class, wanted, index)
}

/// Pick the best adapter that can actually draw to our window.
fn adapter_selector() -> NativeAdapterSelectorMethod {
    Arc::new(|adapters, surface| {
        for (i, a) in adapters.iter().enumerate() {
            let info = a.get_info();
            log::debug!("Graphics card {i}: {} ({:?}, {:?})", info.name, info.device_type, info.backend);
        }
        let pref = gpu_preference();
        adapters
            .iter()
            .enumerate()
            .filter(|(_, a)| surface.is_none_or(|s| a.is_surface_supported(s)))
            .min_by_key(|(i, a)| adapter_rank(a.get_info().device_type, *i, pref))
            .map(|(_, a)| a.clone())
            .inspect(|a| {
                let i = a.get_info();
                log::info!("GPU: {} ({:?}, {:?})", i.name, i.device_type, i.backend);
            })
            .ok_or_else(|| "no GPU adapter can draw to the window".to_owned())
    })
}

/// The window and taskbar icon (drawn by examples/make_icon.rs).
pub fn app_icon() -> std::sync::Arc<egui::IconData> {
    let icon = image::load_from_memory(include_bytes!("../assets/icon.png"))
        .map(|img| {
            let img = img.to_rgba8();
            let (width, height) = img.dimensions();
            egui::IconData { rgba: img.into_raw(), width, height }
        })
        .unwrap_or_default();
    std::sync::Arc::new(icon)
}

/// `see_through`: the pop-out "Now playing" window is in use, so let windows
/// show the desktop behind them (costs a little more of the GPU).
pub fn native_options(renderer: Renderer, see_through: bool) -> eframe::NativeOptions {
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Finale: Special Story")
            .with_icon(app_icon())
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([1000.0, 640.0]),
        ..Default::default()
    };

    match renderer {
        Renderer::Glow => options.renderer = eframe::Renderer::Glow,
        Renderer::Default => options.renderer = eframe::Renderer::Wgpu,
        Renderer::Dx12 | Renderer::Vulkan => {
            options.renderer = eframe::Renderer::Wgpu;
            let mut setup = WgpuSetupCreateNew::without_display_handle();
            setup.instance_descriptor.backends =
                if renderer == Renderer::Dx12 { Backends::DX12 } else { Backends::VULKAN };
            setup.native_adapter_selector = Some(adapter_selector());
            let transparent_allowed = std::env::var("FINALE_TRANSPARENT").map_or(see_through, |v| v != "0");
            // (Not when it's forced off: then a restart changes nothing.)
            if renderer == Renderer::Dx12 && !transparent_allowed && std::env::var_os("FINALE_TRANSPARENT").is_none() {
                TRANSPARENT_ON_RESTART.store(true, Ordering::Relaxed);
            }
            if renderer == Renderer::Dx12 && transparent_allowed {
                // Lets the pop-out "Now playing" window be see-through. The main
                // window paints itself fully opaque, so it looks the same.
                setup.instance_descriptor.backend_options.dx12.presentation_system =
                    wgpu::Dx12SwapchainKind::DxgiFromVisual;
                options.viewport = options.viewport.with_transparent(true);
                TRANSPARENT.store(true, Ordering::Relaxed);
            }
            options.wgpu_options.wgpu_setup = WgpuSetup::CreateNew(setup);
        }
    }
    options
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_icon_loads() {
        let icon = app_icon();
        assert_eq!((icon.width, icon.height), (256, 256));
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
    }

    #[test]
    fn windows_chain_is_dx12_then_opengl_then_vulkan() {
        let p = Plan::new(true, false, None, 0);
        assert_eq!(p.chain, [Renderer::Dx12, Renderer::Glow, Renderer::Vulkan]);
        assert_eq!(p.stage, 0);
    }

    #[test]
    fn other_platforms_use_wgpu_then_opengl() {
        let p = Plan::new(false, false, None, 0);
        assert_eq!(p.chain, [Renderer::Default, Renderer::Glow]);
    }

    #[test]
    fn wgpu_backend_env_is_respected() {
        let p = Plan::new(true, true, None, 0);
        assert_eq!(p.chain, [Renderer::Default, Renderer::Glow]);
    }

    #[test]
    fn forced_renderer_has_no_fallback() {
        let p = Plan::new(true, false, Some(Renderer::Glow), 5);
        assert_eq!(p.chain, [Renderer::Glow]);
        assert_eq!(p.stage, 0);
    }

    #[test]
    fn stage_is_clamped() {
        assert_eq!(Plan::new(true, false, None, 99).stage, 2);
    }

    #[test]
    fn parses_renderer_names() {
        assert_eq!(Renderer::parse("DX12"), Some(Renderer::Dx12));
        assert_eq!(Renderer::parse(" opengl "), Some(Renderer::Glow));
        assert_eq!(Renderer::parse("nope"), None);
    }

    #[test]
    fn real_gpus_beat_software_and_the_preference_picks_between_them() {
        use GpuPreference::*;
        use wgpu::DeviceType::*;
        // Default: whichever real card the system lists first (the main screen's).
        assert!(adapter_rank(DiscreteGpu, 0, MainScreen) < adapter_rank(IntegratedGpu, 1, MainScreen));
        assert!(adapter_rank(IntegratedGpu, 0, MainScreen) < adapter_rank(DiscreteGpu, 1, MainScreen));
        // ...but never a virtual or software one ahead of a real card.
        assert!(adapter_rank(IntegratedGpu, 3, MainScreen) < adapter_rank(VirtualGpu, 0, MainScreen));
        assert!(adapter_rank(DiscreteGpu, 3, MainScreen) < adapter_rank(Cpu, 0, MainScreen));
        // Asked for: the integrated or the discrete card, wherever it's listed.
        assert!(adapter_rank(IntegratedGpu, 1, LowPower) < adapter_rank(DiscreteGpu, 0, LowPower));
        assert!(adapter_rank(DiscreteGpu, 1, HighPerformance) < adapter_rank(IntegratedGpu, 0, HighPerformance));
        for pref in [MainScreen, LowPower, HighPerformance] {
            assert!(adapter_rank(Other, 0, pref) < adapter_rank(Cpu, 0, pref));
        }
    }
}
