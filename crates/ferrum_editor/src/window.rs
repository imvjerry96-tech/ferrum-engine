//! The editor in a window.

use std::{
    error::Error,
    path::Path,
    time::{Duration, Instant},
};

use egui::{Event, ViewportId};
use ferrum_audio::Speakers;
use ferrum_engine::Vec2;
use ferrum_launch::{Controls, Game, Options, Screen, capture_mouse, save_png, usual_file};
use ferrum_render::{Capture, wgpu::*};
use winit::{
    application::ApplicationHandler,
    event::{DeviceEvent, DeviceId, ElementState, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::WindowId,
};

use crate::{editor::Editor, painter::Canvas, work::Order};

/// A window that nobody uses does not have to be drawn all the time.
const CALM: Duration = Duration::from_millis(50);
/// One that is hidden is never asked to draw. Files and whatever is being
/// played go on nevertheless.
const PATIENCE: Duration = Duration::from_millis(250);

pub fn run(game: Game, options: Options) -> Result<(), Box<dyn Error>> {
    let events = EventLoop::new()?;
    let speakers = (!options.mute).then(Speakers::open);
    let now = Instant::now();
    let mut app =
        App { game, options, speakers, open: None, started: now, last_frame: now, is_used: true, failure: None };
    events.run_app(&mut app)?;
    app.failure.map_or(Ok(()), Err)
}

struct App {
    game: Game,
    options: Options,
    speakers: Option<Speakers>,
    open: Option<Open>,
    started: Instant,
    last_frame: Instant,
    /// Whether this is the window that somebody works with.
    is_used: bool,
    failure: Option<Box<dyn Error>>,
}

struct Open {
    editor: Editor,
    screen: Screen,
    input: egui_winit::State,
    controls: Controls,
    /// The pointer is hidden, because the mouse moves the camera.
    is_flying: bool,
    is_shifted: bool,
    title: String,
}

impl Open {
    fn new(events: &ActiveEventLoop, game: Game, options: &Options) -> Result<Self, Box<dyn Error>> {
        let mut screen = Screen::open(events, game.title, options.size, options.vsync)?;
        screen.renderer.resolution = options.resolution.unwrap_or(0.0);
        let level = options.level.as_ref().map(|level| level.to_string_lossy().into_owned());
        let file = usual_file("Ferrum Editor");
        let mut editor =
            Editor::new(game, options.content.as_deref(), level.as_deref(), &screen.renderer, screen.format(), file)?;
        editor.view = options.view;
        editor.allow_ray_tracing = options.rays;
        let window = &screen.window;
        if options.size == Options::default().size {
            window.set_maximized(true);
        }
        let side = screen.renderer.gpu().device.limits().max_texture_dimension_2d as usize;
        let scale = Some(window.scale_factor() as f32);
        let input = egui_winit::State::new(editor.ctx.clone(), ViewportId::ROOT, window, scale, None, Some(side));
        window.request_redraw();
        Ok(Self {
            editor,
            screen,
            input,
            controls: Controls::default(),
            is_flying: false,
            is_shifted: false,
            title: String::new(),
        })
    }

    /// Whether the game gets what happens, rather than the editor around it.
    fn is_for_game(&self, event: &WindowEvent) -> bool {
        let Some(play) = &self.editor.play else { return false };
        let is_over = || {
            let at = self.editor.ctx.input(|input| input.pointer.latest_pos());
            at.is_some_and(|at| self.editor.viewport.rect.contains(at))
        };
        match event {
            WindowEvent::KeyboardInput { .. } | WindowEvent::Ime(_) => {
                self.controls.has_mouse() || play.world.ui.is_modal()
            }
            WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. } => self.controls.has_mouse() || is_over(),
            WindowEvent::CursorMoved { .. } | WindowEvent::Focused(false) => true,
            _ => false,
        }
    }

    /// Keys that work even while the game has the keyboard.
    fn shortcut(&mut self, event: &WindowEvent) -> bool {
        if let WindowEvent::ModifiersChanged(now) = event {
            self.is_shifted = now.state().shift_key();
        }
        let WindowEvent::KeyboardInput { event, .. } = event else { return false };
        let (PhysicalKey::Code(key), Some(play)) = (event.physical_key, &self.editor.play) else { return false };
        if event.state != ElementState::Pressed || event.repeat {
            return false;
        }
        let ui = &play.world.ui;
        let has_no_menu = play.world.game_mode.menu.is_empty() && !ui.is_modal();
        match key {
            KeyCode::F5 => self.editor.work.order(Order::Stop),
            KeyCode::F1 if self.is_shifted => self.controls.capture_mouse(false, &self.screen.window),
            KeyCode::Escape if has_no_menu && self.controls.has_mouse() => {
                self.controls.capture_mouse(false, &self.screen.window);
            }
            _ => return false,
        }
        true
    }

    fn event(&mut self, event: &WindowEvent) {
        if self.shortcut(event) {
            return;
        }
        let corner = self.editor.viewport.rect.min * self.editor.ctx.pixels_per_point();
        self.controls.corner = Vec2::new(corner.x, corner.y);
        let is_for_game = self.is_for_game(event);
        if is_for_game && let Some(play) = &mut self.editor.play {
            self.controls.event(event, &self.screen.window, play);
        }
        // Both have to know where the pointer is.
        if !is_for_game || matches!(event, WindowEvent::CursorMoved { .. } | WindowEvent::Focused(_)) {
            let _ = self.input.on_window_event(&self.screen.window, event);
        }
    }

    fn frame(&mut self, dt: f32, speakers: Option<&mut Speakers>) -> Result<(), Box<dyn Error>> {
        self.screen.fit();
        let window = self.screen.window.clone();
        let mut input = self.input.take_egui_input(&window);
        if std::mem::take(&mut self.editor.wants_paste) {
            input.events.extend(self.input.clipboard_text().map(Event::Paste));
        }
        let was_playing = self.editor.play.is_some();
        let Some(image) = self.screen.next_image()? else { return Ok(()) };
        let view = image.texture.create_view(&Default::default());
        let scale = self.editor.ctx.pixels_per_point();
        let canvas = Canvas { view: &view, size: self.screen.size(), scale };
        let output = self.editor.frame(input, dt, &mut self.screen.renderer, &canvas);
        self.screen.present(image);
        let is_flying = self.editor.viewport.wants_mouse();
        if is_flying != self.is_flying {
            self.is_flying = is_flying;
            capture_mouse(is_flying, &window);
        }
        if !is_flying && !self.controls.has_mouse() {
            self.input.handle_platform_output(&window, output);
        }
        match &self.editor.play {
            Some(play) => {
                if !was_playing {
                    self.controls = Controls::default();
                    self.controls.capture_mouse(!play.world.ui.is_modal(), &window);
                }
                self.controls.follow_menus(&window, play);
            }
            None if was_playing => self.controls.capture_mouse(false, &window),
            None => {}
        }
        if let Some(speakers) = speakers {
            speakers.play(self.editor.sound_scene());
        }
        let title = self.editor.title();
        if title != self.title {
            window.set_title(&title);
            self.title = title;
        }
        Ok(())
    }
}

impl Open {
    /// Saves what is in the window.
    fn photograph(&mut self, path: &Path) -> Result<(), Box<dyn Error>> {
        let [width, height] = self.screen.size();
        let texture = self.screen.renderer.gpu().device.create_texture(&TextureDescriptor {
            label: Some("photograph"),
            size: Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: self.screen.format(),
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&Default::default());
        let input = self.input.take_egui_input(&self.screen.window);
        let canvas = Canvas { view: &view, size: [width, height], scale: self.editor.ctx.pixels_per_point() };
        self.editor.frame(input, 0.0, &mut self.screen.renderer, &canvas);
        save_png(&Capture::of(self.screen.renderer.gpu(), &texture), path)
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.open.is_some() {
            return;
        }
        match Open::new(events, self.game, &self.options) {
            Ok(open) => {
                self.open = Some(open);
                self.last_frame = Instant::now();
            }
            Err(error) => {
                self.failure = Some(error);
                events.exit();
            }
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(open) = &mut self.open else { return };
        match event {
            WindowEvent::CloseRequested => {
                // Asks first if something would be lost.
                open.editor.work.order(Order::Quit);
                open.screen.window.request_redraw();
            }
            WindowEvent::RedrawRequested => self.go_on(events),
            event => {
                if let WindowEvent::Focused(is_used) = event {
                    self.is_used = is_used;
                }
                open.event(&event);
                open.screen.window.request_redraw();
            }
        }
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        let (Some(open), DeviceEvent::MouseMotion { delta }) = (&mut self.open, event) else { return };
        match &mut open.editor.play {
            Some(play) => open.controls.mouse_moved(delta, play),
            None => {
                open.input.on_mouse_motion(delta);
            }
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        let Some(open) = &self.open else { return };
        let since = self.last_frame.elapsed();
        if since >= PATIENCE {
            self.go_on(events);
        } else if since >= CALM && !self.is_used {
            open.screen.window.request_redraw();
        }
        let wait = if self.is_used || since >= CALM { PATIENCE } else { CALM };
        events.set_control_flow(ControlFlow::WaitUntil(self.last_frame + wait));
    }
}

impl App {
    fn go_on(&mut self, events: &ActiveEventLoop) {
        let Some(open) = &mut self.open else { return };
        let now = Instant::now();
        // A window that was hidden should not catch up on everything.
        let dt = (now - self.last_frame).as_secs_f32().min(0.1);
        self.last_frame = now;
        let mut result = open.frame(dt, self.speakers.as_mut());
        if self.options.exit_after.is_some_and(|seconds| self.started.elapsed().as_secs_f32() >= seconds) {
            if let Some(path) = &self.options.screenshot {
                result = result.and_then(|()| open.photograph(path));
            }
            open.editor.wants_to_quit = true;
        }
        if open.editor.wants_to_quit || result.is_err() {
            self.failure = result.err();
            self.open = None;
            events.exit();
        } else if self.is_used {
            open.screen.window.request_redraw();
        }
    }
}
