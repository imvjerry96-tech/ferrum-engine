use std::{
    error::Error,
    io::{self, Write},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use ferrum_audio::Speakers;
use ferrum_engine::Datum;
use ferrum_render::{DrawList, RenderScene, Renderer};
use winit::{
    application::ApplicationHandler,
    event::{DeviceEvent, DeviceId, ElementState, KeyEvent, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{Fullscreen, WindowId},
};

use crate::{Controls, Game, Options, Screen, Session, gamepads::Gamepads, pace::Pace, session::save_png};

const STATISTICS: &str = "engine/statistics.ron";
/// A window that has not been asked to draw for so long is hidden. Its game
/// goes on without images.
const PATIENCE: Duration = Duration::from_millis(250);
const HIDDEN_FRAME: Duration = Duration::from_millis(33);

pub fn run(game: Game, options: Options) -> Result<(), Box<dyn Error>> {
    let session = Session::start_with(game, &options)?;
    let speakers = (!options.mute).then(Speakers::open);
    let events = EventLoop::new()?;
    let now = Instant::now();
    let mut app = App {
        game,
        options,
        session,
        speakers,
        gamepads: Gamepads::open(),
        cinematic: None,
        screen: None,
        controls: Controls::default(),
        started: now,
        last_frame: now,
        last_second: now,
        last_log: now,
        frames: 0,
        longest: 0.0,
        record: 0.0,
        triangles: 0.0,
        pace: Pace::new(),
        waiting: None,
        is_hidden: false,
        failure: None,
    };
    events.run_app(&mut app)?;
    app.failure.map_or(Ok(()), Err)
}

/// What the game looked like after a step.
struct Picture {
    scene: RenderScene,
    /// Has nothing to do with the one before.
    is_new: bool,
}

impl Picture {
    fn of(session: &mut Session, options: &Options) -> Self {
        let mut scene = session.scene(options.camera);
        if !options.interface {
            scene.interface = DrawList::default();
        }
        Self { scene, is_new: std::mem::take(&mut session.has_jumped) }
    }

    /// Tells the graphics card what to draw. Returns how long that took, in
    /// milliseconds, and how many million triangles there are.
    fn draw(&self, renderer: &mut Renderer, size: [u32; 2]) -> (f32, f32) {
        let started = Instant::now();
        if self.is_new {
            renderer.cut();
        }
        renderer.render(&self.scene, size);
        (milliseconds(started), renderer.triangle_count(&self.scene) as f32 / 1e6)
    }
}

fn milliseconds(started: Instant) -> f32 {
    started.elapsed().as_secs_f32() * 1e3
}

struct App {
    game: Game,
    options: Options,
    session: Session,
    speakers: Option<Speakers>,
    /// The cinematic playing, if the run has one. Its camera wins over the
    /// options camera every frame.
    cinematic: Option<ferrum_engine::Player>,
    gamepads: Gamepads,
    screen: Option<Screen>,
    controls: Controls,
    started: Instant,
    last_frame: Instant,
    last_second: Instant,
    /// Last time the cinematic camera was printed, once a second.
    last_log: Instant,
    /// Shown since `last_second`, and the longest of them in milliseconds.
    frames: u32,
    longest: f32,
    /// How long it took to describe the last image to the graphics card, in
    /// milliseconds, and how many million triangles were in it.
    record: f32,
    triangles: f32,
    pace: Pace,
    /// What the game has already taken its next step after, but is still to be
    /// drawn.
    waiting: Option<Picture>,
    is_hidden: bool,
    failure: Option<Box<dyn Error>>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.screen.is_some() {
            return;
        }
        match Screen::open(events, self.game.title, self.options.size, self.options.vsync) {
            Ok(mut screen) => {
                screen.renderer.debug_view = self.options.view;
                screen.renderer.allow_ray_tracing = self.options.rays;
                screen.window.request_redraw();
                self.screen = Some(screen);
                // Opening takes a while. The game starts now.
                self.started = Instant::now();
                self.last_frame = self.started;
                self.last_second = self.started;
            }
            Err(error) => {
                self.failure = Some(error);
                events.exit();
            }
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => events.exit(),
            WindowEvent::RedrawRequested => {
                self.is_hidden = false;
                self.go_on(events);
            }
            WindowEvent::KeyboardInput { event, .. } if self.shortcut(&event) => {}
            event => {
                if let Some(screen) = &self.screen {
                    self.controls.event(&event, &screen.window, &mut self.session);
                }
            }
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        let wait = |app: &Self| if app.is_hidden { HIDDEN_FRAME } else { PATIENCE };
        if self.screen.is_some() && self.last_frame.elapsed() >= wait(self) {
            self.is_hidden = true;
            self.go_on(events);
        }
        events.set_control_flow(ControlFlow::WaitUntil(self.last_frame + wait(self)));
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta } = event {
            self.controls.mouse_moved(delta, &mut self.session);
        }
    }
}

impl App {
    fn go_on(&mut self, events: &ActiveEventLoop) {
        if let Err(error) = self.frame(events) {
            self.failure = Some(error);
            events.exit();
        }
    }

    fn frame(&mut self, events: &ActiveEventLoop) -> Result<(), Box<dyn Error>> {
        let Some(screen) = &mut self.screen else { return Ok(()) };
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32();
        self.last_frame = now;
        let playing = now - self.started;

        if self.cinematic.is_none() && self.options.cinematic.is_some() {
            if let Some(path) = self.options.cinematic.clone() {
                if let Ok(text) = std::fs::read_to_string(&path) {
                    if let Ok(cinematic) = ferrum_engine::Cinematic::parse(&text) {
                        self.cinematic = Some(ferrum_engine::Player::new(cinematic));
                    }
                }
            }
        }
        let camera = match self.cinematic.as_mut() {
            Some(player) => {
                player.update(&mut self.session.world, dt)?;
                player.camera()
            }
            None => None,
        };
        if self.cinematic.is_some() && now.duration_since(self.last_log).as_secs() >= 1 {
            if let Some(player) = self.cinematic.as_ref() {
                if let Some(view) = player.camera() {
                    eprintln!(
                        "cinematic camera after {:.1}s: ({:.1}, {:.1}, {:.1})",
                        playing.as_secs_f32(),
                        view.translation.x,
                        view.translation.y,
                        view.translation.z
                    );
                }
            }
            self.last_log = now;
        }
        if let Some(camera) = camera {
            let field = self.options.camera.map(|view| view.field_of_view).unwrap_or(90.0);
            self.options.camera = Some(ferrum_render::View {
                location: camera.translation,
                rotation: camera.rotator(),
                field_of_view: field,
            });
        }

        screen.fit();
        let size = screen.size();
        let images = self.options.input.play(playing.as_secs_f64(), |input| self.session.handle(input));
        for input in self.gamepads.listen(now, self.session.world.ui.is_modal()) {
            self.session.handle(input);
        }
        // The world does not take long steps, but a slow frame must not turn
        // into slow motion: catch up with up to four sub-steps of 1/30 s.
        let steps = (dt / (1.0 / 30.0)).ceil().clamp(1.0, 4.0);
        let is_shown = !self.is_hidden || !images.is_empty();
        let (session, options, speakers) = (&mut self.session, &self.options, &mut self.speakers);
        let mut goes_on = true;
        let mut step = |session: &mut Session| {
            goes_on = (0..steps as u32).all(|_| session.tick(dt / steps, size));
        };
        let mut sound = |session: &mut Session| {
            if let Some(speakers) = speakers {
                speakers.play(session.sound_scene());
            }
        };
        let renderer = &mut screen.renderer;
        let waiting = self.waiting.take();
        let started = Instant::now();
        let drawn = if !is_shown {
            step(session);
            sound(session);
            None
        } else if self.pace.is_ahead && images.is_empty() {
            let (drawn, game) = self.pace.both(
                || waiting.map(|picture| picture.draw(renderer, size)),
                || {
                    step(session);
                    self.waiting = Some(Picture::of(session, options));
                    sound(session);
                    milliseconds(started)
                },
            );
            drawn.map(|drawn| (drawn, game))
        } else {
            step(session);
            let picture = Picture::of(session, options);
            let game = milliseconds(started);
            let (drawn, ()) = self.pace.both(|| picture.draw(renderer, size), || sound(session));
            Some((drawn, game))
        };
        if !goes_on {
            self.session.keep();
            events.exit();
        }
        if let Some(((record, triangles), game)) = drawn {
            self.pace.learn(game, record, dt * 1e3);
            (self.record, self.triangles) = (record, triangles);
            self.show(dt)?;
        }
        if let Some(screen) = self.screen.as_ref().filter(|_| is_shown) {
            screen.window.request_redraw();
        }
        for path in images {
            if let Some(screen) = &mut self.screen {
                save_png(&screen.renderer.capture(), &path)?;
            }
        }
        let since = (now - self.last_second).as_secs_f32();
        if since >= 0.5 {
            let rate = self.frames as f32 / since;
            self.show_statistics(rate);
            self.session.keep();
            if let Some(screen) = &self.screen {
                let title = format!("{} | {} | {rate:.0} FPS", self.game.title, self.session.status());
                screen.window.set_title(&title);
            }
            (self.last_second, self.frames, self.longest) = (now, 0, 0.0);
            self.session.reload_if_changed();
        }
        if self.options.exit_after.is_some_and(|seconds| playing.as_secs_f32() >= seconds) {
            let average = self.session.world.frame() as f32 / playing.as_secs_f32();
            let (frames, seconds) = (self.session.world.frame(), playing.as_secs_f32());
            writeln!(io::stdout(), "{frames} frames in {seconds:.2} s, {average:.0} FPS\n{}", self.session.status())?;
            if let (Some(path), Some(screen)) = (&self.options.screenshot, &mut self.screen) {
                save_png(&screen.renderer.capture(), path)?;
            }
            events.exit();
        }
        if let Some(screen) = &self.screen {
            self.controls.follow_menus(&screen.window, &self.session);
        }
        self.follow_settings();
        Ok(())
    }

    /// Puts what was drawn last into the window.
    fn show(&mut self, dt: f32) -> Result<(), Box<dyn Error>> {
        let Some(screen) = &mut self.screen else { return Ok(()) };
        if let Some(image) = screen.next_image()? {
            let view = image.texture.create_view(&Default::default());
            screen.renderer.show(&view, screen.format());
            screen.present(image);
            self.frames += 1;
            self.longest = self.longest.max(dt * 1e3);
        }
        Ok(())
    }

    fn show_statistics(&mut self, rate: f32) {
        let (times, actors) = (self.session.times, self.session.world.actor_count());
        let Some(screen) = &mut self.screen else { return };
        if !self.session.world.ui.is_shown(STATISTICS) {
            return;
        }
        self.session.measure_network(self.last_second.elapsed().as_secs_f32());
        let ui = &mut self.session.world.ui;
        let graphics: f32 = screen.renderer.gpu_times_lately().iter().map(|(_, time)| time).sum();
        for (name, value) in [
            ("engine.fps", rate),
            ("engine.frame", 1e3 / rate.max(1e-3)),
            ("engine.longest", self.longest),
            ("engine.game", times.game),
            ("engine.interface", times.interface),
            ("engine.draw", self.record),
            ("engine.graphics", graphics),
            ("engine.triangles", self.triangles),
            ("engine.actors", actors as f32),
        ] {
            ui.set(name, value);
        }
    }

    fn follow_settings(&mut self) {
        let Some(screen) = &mut self.screen else { return };
        let ui = &self.session.world.ui;
        let is_on = |name: &str| ui.get(name).map(|value| value.number() > 0.5);
        let is_full = screen.window.fullscreen().is_some();
        if let Some(wanted) = is_on("settings.fullscreen").filter(|wanted| *wanted != is_full) {
            screen.window.set_fullscreen(wanted.then_some(Fullscreen::Borderless(None)));
        }
        if let Some(rays) = is_on("settings.rays") {
            screen.renderer.allow_ray_tracing = rays && self.options.rays;
        }
        // Anything but a number, like `auto`, leaves it to the renderer.
        let resolution = self.options.resolution.unwrap_or_else(|| ui.number("settings.resolution"));
        screen.renderer.resolution = resolution;
    }

    /// Keys that belong to the engine rather than the game.
    fn shortcut(&mut self, event: &KeyEvent) -> bool {
        let (PhysicalKey::Code(key), Some(screen)) = (event.physical_key, &mut self.screen) else { return false };
        if event.state != ElementState::Pressed || event.repeat {
            return false;
        }
        let world = &mut self.session.world;
        match key {
            // Otherwise it opens or closes a menu.
            KeyCode::Escape if world.game_mode.menu.is_empty() && !world.ui.is_modal() => {
                self.controls.capture_mouse(false, &screen.window);
            }
            KeyCode::F1 => {
                screen.renderer.debug_view = screen.renderer.debug_view.next();
                ferrum_core::note!("showing {:?}", screen.renderer.debug_view);
            }
            KeyCode::F3 => {
                if world.ui.is_shown(STATISTICS) {
                    world.ui.hide_here(STATISTICS)
                } else {
                    world.ui.show_here(STATISTICS)
                }
            }
            KeyCode::F5 => {
                self.session.reload();
            }
            KeyCode::F11 => {
                let is_full = world.ui.get("settings.fullscreen").is_some_and(|value| value.number() > 0.5);
                world.ui.set("settings.fullscreen", Datum::Bool(!is_full));
            }
            KeyCode::F12 => {
                let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
                if let Err(error) = save_png(&screen.renderer.capture(), format!("screenshot_{time}.png").as_ref()) {
                    ferrum_core::warn!("{error}");
                }
            }
            _ => return false,
        }
        true
    }
}
