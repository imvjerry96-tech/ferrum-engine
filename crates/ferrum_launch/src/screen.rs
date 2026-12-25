use std::{error::Error, sync::Arc, time::Duration};

use ferrum_render::{
    Gpu, Renderer,
    wgpu::{self, CurrentSurfaceTexture, SurfaceTexture, TextureFormat},
};
use winit::{dpi::PhysicalSize, event_loop::ActiveEventLoop, window::Window};

/// A window and the graphics card that draws into it.
pub struct Screen {
    pub renderer: Renderer,
    pub window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
}

impl Screen {
    pub fn open(
        events: &ActiveEventLoop,
        title: &str,
        [width, height]: [u32; 2],
        vsync: bool,
    ) -> Result<Self, Box<dyn Error>> {
        let attributes =
            Window::default_attributes().with_title(title).with_inner_size(PhysicalSize::new(width, height));
        let window = Arc::new(events.create_window(attributes)?);
        let (gpu, surface) = Gpu::for_window(window.clone())?;
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&gpu.adapter, size.width.max(1), size.height.max(1))
            .ok_or("the graphics card cannot draw to this window")?;
        let formats = surface.get_capabilities(&gpu.adapter).formats;
        // The shaders convert to sRGB themselves, see `Renderer::show`.
        use TextureFormat::{Bgra8Unorm, Rgba8Unorm};
        if let Some(format) = formats.into_iter().find(|f| matches!(f, Bgra8Unorm | Rgba8Unorm)) {
            config.format = format;
        }
        config.present_mode = if vsync { wgpu::PresentMode::AutoVsync } else { wgpu::PresentMode::AutoNoVsync };
        surface.configure(&gpu.device, &config);
        ferrum_core::note!("{}", gpu.name());
        Ok(Self { renderer: Renderer::new(gpu), window, surface, config })
    }

    /// In pixels.
    pub fn size(&self) -> [u32; 2] {
        [self.config.width, self.config.height]
    }

    pub fn format(&self) -> TextureFormat {
        self.config.format
    }

    fn configure(&mut self) {
        let size = self.window.inner_size();
        (self.config.width, self.config.height) = (size.width.max(1), size.height.max(1));
        self.surface.configure(&self.renderer.gpu().device, &self.config);
    }

    /// Prepares for images of the window's current size. Not every system
    /// announces a new one, so this has to be asked for before every image.
    pub fn fit(&mut self) {
        let size = self.window.inner_size();
        if self.size() != [size.width.max(1), size.height.max(1)] {
            self.configure();
        }
    }

    /// The next image to draw into, if there is one right now.
    pub fn next_image(&mut self) -> Result<Option<SurfaceTexture>, Box<dyn Error>> {
        match self.surface.get_current_texture() {
            CurrentSurfaceTexture::Success(texture) | CurrentSurfaceTexture::Suboptimal(texture) => {
                return Ok(Some(texture));
            }
            CurrentSurfaceTexture::Outdated | CurrentSurfaceTexture::Lost => self.configure(),
            // Hidden windows are not worth drawing. Try again later.
            CurrentSurfaceTexture::Timeout | CurrentSurfaceTexture::Occluded => {
                std::thread::sleep(Duration::from_millis(50));
            }
            CurrentSurfaceTexture::Validation => return Err("the window's surface is unusable".into()),
        }
        Ok(None)
    }

    pub fn present(&self, image: SurfaceTexture) {
        if self.config.present_mode == wgpu::PresentMode::AutoVsync {
            // Makes the next redraw wait until the display is ready for it.
            self.window.pre_present_notify();
        }
        self.renderer.gpu().queue.present(image);
    }
}
