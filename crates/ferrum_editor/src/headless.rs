//! The editor without a window: plays recorded input and saves images. This is
//! how tests and tools work with it.

use std::{
    cmp::Reverse,
    collections::HashMap,
    error::Error,
    io::{self, Write},
    time::{Duration, Instant},
};

use egui::{
    Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, OutputCommand, PointerButton, Pos2, RawInput, Rect,
    TouchPhase,
    accesskit::{Node, NodeId, Role},
    pos2, vec2,
};
use ferrum_engine::{Name, Vec2};
use ferrum_launch::{Game, Input, Options, save_png};
use ferrum_render::{Capture, Gpu, Renderer, wgpu::*};

use crate::{editor::Editor, painter::Canvas, texts::Language};

const STEP: f32 = 1.0 / 60.0;
const FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;

pub fn run(game: Game, options: &Options) -> Result<(), Box<dyn Error>> {
    let mut robot = Robot::open(game, options)?;
    let mut script = options.input.clone();
    let mut frames = options.frames;
    if let Some(seconds) = options.exit_after {
        frames = (seconds / STEP).round() as u32;
    }
    let mut times = Vec::new();
    for frame in 0..frames {
        let mut images = script.play(f64::from(frame) * f64::from(STEP), |input| robot.take(input));
        let started = Instant::now();
        robot.frame();
        if options.bench {
            let work = started.elapsed();
            robot.renderer.gpu().device.poll(PollType::wait_indefinitely())?;
            times.push((work, started.elapsed()));
        }
        if frame + 1 == frames {
            images.extend(options.screenshot.clone());
        }
        if !images.is_empty() {
            let image = robot.look();
            for path in images {
                save_png(&image, &path)?;
            }
        }
        if robot.editor.wants_to_quit {
            break;
        }
    }
    if options.dump_state {
        write!(io::stdout(), "{}", robot.describe())?;
    }
    // Everything is loaded in the first half.
    let times = times.split_off(times.len() / 2);
    if !times.is_empty() {
        let tell = |name: &str, time: fn(&(Duration, Duration)) -> Duration| {
            let mut times: Vec<_> = times.iter().map(|both| time(both).as_secs_f64() * 1000.0).collect();
            times.sort_by(f64::total_cmp);
            let (middle, longest) = (times[times.len() / 2], times[times.len() - 1]);
            writeln!(io::stdout(), "{name}: {middle:.2} ms, at most {longest:.2} ms")
        };
        tell("work of a frame", |(work, _)| *work)?;
        tell("with the graphics card", |(_, all)| *all)?;
    }
    Ok(())
}

/// Something with a name that can be clicked on.
#[derive(Clone, Debug)]
pub struct Thing {
    pub role: Role,
    pub label: String,
    /// The part of it that is in sight.
    pub rect: Rect,
}

/// Sits in front of the editor instead of a person.
pub struct Robot {
    pub editor: Editor,
    renderer: Renderer,
    canvas: Texture,
    size: [u32; 2],
    scale: f32,
    time: f64,
    pointer: Pos2,
    modifiers: Modifiers,
    /// For this frame and those after it. A press and its release are never in
    /// the same one, just as with people.
    events: Vec<Vec<Event>>,
    clipboard: String,
    things: Vec<Thing>,
}

impl Robot {
    pub fn open(game: Game, options: &Options) -> Result<Self, Box<dyn Error>> {
        let renderer = Renderer::new(Gpu::headless()?);
        let level = options.level.as_ref().map(|level| level.to_string_lossy().into_owned());
        let mut editor = Editor::new(game, options.content.as_deref(), level.as_deref(), &renderer, FORMAT, None)?;
        editor.view = options.view;
        editor.allow_ray_tracing = options.rays;
        // Tests should not depend on whose computer it is.
        let is_vietnamese = options.language.as_deref() == Some("vi");
        let language = if is_vietnamese { Language::Vietnamese } else { Language::English };
        language.set();
        editor.preferences.language = language;
        editor.ctx.enable_accesskit();
        if let Some(view) = options.camera {
            editor.viewport.eye.view = view;
        }
        let canvas = renderer.gpu().device.create_texture(&TextureDescriptor {
            label: Some("editor"),
            size: Extent3d { width: options.size[0], height: options.size[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: FORMAT,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        Ok(Self {
            editor,
            renderer,
            canvas,
            size: options.size,
            scale: options.scale,
            time: 0.0,
            pointer: pos2(-1.0, -1.0),
            modifiers: Modifiers::NONE,
            events: Vec::new(),
            clipboard: String::new(),
            things: Vec::new(),
        })
    }

    /// Adds something that happens so many frames from now.
    fn event(&mut self, later: usize, event: Event) {
        if self.events.len() <= later {
            self.events.resize_with(later + 1, Vec::new);
        }
        self.events[later].push(event);
    }

    /// Something in the image with this label, or else with one like it.
    /// Input scripts have no spaces, so `_` stands for them.
    pub fn find(&self, label: &str) -> Option<&Thing> {
        let label = &label.replace('_', " ");
        // How far from it a label is. The keys behind it do not matter.
        let distance = |thing: &Thing| {
            let known = thing.label.replace('_', " ");
            match () {
                () if known == *label => Some(0),
                () if known.split(" (").next() == Some(label) => Some(1),
                () if known.starts_with(label) => Some(2),
                () if known.contains(label) => Some(3),
                () => None,
            }
        };
        // What lies on top hides the rest.
        let layer = |thing: &Thing| self.editor.ctx.layer_id_at(thing.rect.center()).map(|layer| layer.order);
        let known = self.in_sight().rev().filter_map(|thing| Some(((distance(thing)?, Reverse(layer(thing))), thing)));
        known.min_by_key(|(distance, _)| *distance).map(|(_, thing)| thing)
    }

    fn in_sight(&self) -> impl DoubleEndedIterator<Item = &Thing> {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(self.size[0] as f32, self.size[1] as f32) / self.scale);
        self.things.iter().filter(move |thing| screen.contains(thing.rect.center()))
    }

    /// Does what a person would do with the mouse and the keyboard.
    pub fn take(&mut self, input: Input) {
        if self.editor.play.is_some() {
            // F5 belongs to the editor.
            if input == Input::Press("F5".into()) {
                self.editor.stop();
            } else {
                self.editor.play_input(input);
            }
            return;
        }
        match input {
            Input::Pointer(Vec2 { x, y }) => self.point(pos2(x, y) / self.scale),
            Input::Click(label) => match self.find(&label).map(|thing| thing.rect.center()) {
                Some(place) => {
                    self.point(place);
                    self.press(PointerButton::Primary, true, 0);
                    self.press(PointerButton::Primary, false, 1);
                }
                None => {
                    let known: Vec<_> = self.in_sight().map(|thing| thing.label.as_str()).take(80).collect();
                    ferrum_core::warn!("there is no `{label}` to click on, only: {}", known.join(", "));
                }
            },
            Input::Press(key) => self.key(key, true),
            Input::Repeat(key) => self.key(key, true),
            Input::Release(key) => self.key(key, false),
            Input::Text(text) => self.event(0, Event::Text(text)),
            Input::Marked(_) => {}
            Input::Axis(axis, amount) if axis == "MouseWheelAxis".into() => {
                let (unit, delta) = (MouseWheelUnit::Line, vec2(0.0, amount));
                let (phase, modifiers) = (TouchPhase::Move, self.modifiers);
                self.event(0, Event::MouseWheel { unit, delta, phase, source: MouseWheelSource::Wheel, modifiers });
            }
            Input::Axis(axis, amount) => {
                let by = if axis == "MouseY".into() { vec2(0.0, amount) } else { vec2(amount, 0.0) };
                self.event(0, Event::MouseMoved(by));
            }
        }
    }

    pub fn point(&mut self, at: Pos2) {
        self.pointer = at;
        self.event(0, Event::PointerMoved(at));
    }

    pub fn press(&mut self, button: PointerButton, pressed: bool, later: usize) {
        let event = Event::PointerButton { pos: self.pointer, button, pressed, modifiers: self.modifiers };
        self.event(later, event);
    }

    fn key(&mut self, name: Name, pressed: bool) {
        let name = name.to_string();
        match name.as_str() {
            "LeftMouseButton" => self.press(PointerButton::Primary, pressed, 0),
            "RightMouseButton" => self.press(PointerButton::Secondary, pressed, 0),
            "MiddleMouseButton" => self.press(PointerButton::Middle, pressed, 0),
            "LeftShift" | "RightShift" | "LeftAlt" | "RightAlt" | "LeftControl" | "RightControl" => {
                match name.trim_start_matches("Left").trim_start_matches("Right") {
                    "Shift" => self.modifiers.shift = pressed,
                    "Alt" => self.modifiers.alt = pressed,
                    _ => (self.modifiers.ctrl, self.modifiers.command) = (pressed, pressed),
                }
                self.event(0, Event::ModifiersChanged(self.modifiers));
            }
            _ => {
                if self.modifiers.command && pressed {
                    match name.as_str() {
                        "C" => return self.event(0, Event::Copy),
                        "X" => return self.event(0, Event::Cut),
                        "V" => return self.event(0, Event::Paste(self.clipboard.clone())),
                        _ => {}
                    }
                }
                let known = if name == "SpaceBar" { Some(Key::Space) } else { Key::from_name(&name) };
                let Some(key) = known else { return ferrum_core::warn!("there is no key `{name}`") };
                let modifiers = self.modifiers;
                self.event(0, Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers });
            }
        }
    }

    pub fn frame(&mut self) {
        let events = if self.events.is_empty() { Vec::new() } else { self.events.remove(0) };
        self.advance(events, STEP);
    }

    fn advance(&mut self, events: Vec<Event>, dt: f32) {
        self.time += f64::from(dt);
        let size = vec2(self.size[0] as f32, self.size[1] as f32) / self.scale;
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            time: Some(self.time),
            predicted_dt: dt,
            events,
            focused: true,
            ..RawInput::default()
        };
        if let Some(viewport) = input.viewports.get_mut(&egui::ViewportId::ROOT) {
            viewport.native_pixels_per_point = Some(self.scale);
        }
        let view = self.canvas.create_view(&Default::default());
        let canvas = Canvas { view: &view, size: self.size, scale: self.scale };
        let output = self.editor.frame(input, dt, &mut self.renderer, &canvas);
        for command in output.commands {
            if let OutputCommand::CopyText(text) = command {
                self.clipboard = text;
            }
        }
        if std::mem::take(&mut self.editor.wants_paste) {
            self.event(0, Event::Paste(self.clipboard.clone()));
        }
        if let Some(update) = output.accesskit_update {
            let nodes: HashMap<NodeId, Node> = update.nodes.into_iter().collect();
            // The part of everything that is not scrolled away.
            let parts: HashMap<NodeId, Rect> = self.editor.ctx.viewport(|viewport| {
                let widgets = viewport.prev_pass.widgets.layers().flat_map(|(_, widgets)| widgets);
                widgets.map(|widget| (widget.id.accesskit_id(), widget.interact_rect)).collect()
            });
            self.things.clear();
            // From the outside to the inside, and in the order they were drawn.
            let mut open: Vec<_> = update.tree.map(|tree| tree.root).into_iter().collect();
            while let Some((id, node)) = open.pop().and_then(|id| Some((id, nodes.get(&id)?))) {
                self.things.extend(thing(node, parts.get(&id)));
                open.extend(node.children().iter().rev());
            }
        }
    }

    /// The image without noise, and with all thumbnails that are in it.
    pub fn look(&mut self) -> Capture {
        // Asks for pictures that nobody has needed before.
        for _ in 0..2 {
            self.editor.pictures.finish(&mut self.editor.painter);
            self.advance(Vec::new(), 0.0);
        }
        self.editor.settle(&mut self.renderer);
        self.advance(Vec::new(), 0.0);
        Capture::of(self.renderer.gpu(), &self.canvas)
    }

    /// One line for everything that has a name, and for all problems.
    pub fn describe(&self) -> String {
        let mut text = String::new();
        for Thing { role, label, rect } in self.in_sight() {
            let place = format!("{:.0},{:.0} {:.0}x{:.0}", rect.min.x, rect.min.y, rect.width(), rect.height());
            text += &format!("{role:?} `{label}` at {place}\n");
        }
        for (entry, problem) in self.editor.work.stage.problems() {
            text += &format!("problem: {}: {problem}\n", entry.data.name);
        }
        for (file, problem) in &self.editor.work.broken {
            text += &format!("problem: {file}: {problem}\n");
        }
        text
    }
}

fn thing(node: &Node, part: Option<&Rect>) -> Option<Thing> {
    let label = node.label().or(node.value())?.trim().to_owned();
    let whole = node.bounds()?;
    let whole = Rect::from_min_max(pos2(whole.x0 as f32, whole.y0 as f32), pos2(whole.x1 as f32, whole.y1 as f32));
    let rect = part.copied().unwrap_or(whole);
    (!label.is_empty() && rect.is_positive()).then_some(Thing { role: node.role(), label, rect })
}
