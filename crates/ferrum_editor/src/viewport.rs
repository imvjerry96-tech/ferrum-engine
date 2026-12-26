//! The view of the level: flying around, choosing things and pulling at them.

use std::collections::{BTreeSet, HashSet};

use egui::{
    Align2, Color32, CursorIcon, Event, Key, MouseWheelUnit, PointerButton, Pos2, Rect, Response, Sense, Stroke, Ui,
    pos2, vec2,
};
use ferrum_core::{Quat, Transform, Vec2, Vec3};
use ferrum_engine::{ActorEntry, Value, components::Terrain};
use serde::{Deserialize, Serialize};

use crate::{
    camera::{Eye, Image, SPEEDS},
    content::{Item, Kind},
    document::EntryId,
    gizmo::{Gizmo, Handle, Pull, Tool, snap},
    icons,
    overlay::{describe, icon_of, length, note, paint_reach},
    pick::Touch,
    texts::tr,
    theme,
    work::{Order, Work, carry},
};

/// The texture that the level is drawn into.
pub const PICTURE: egui::TextureId = egui::TextureId::User(0);

/// How far things go at once.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snap {
    pub is_on: bool,
    pub step: f32,
}

impl Snap {
    pub fn step(&self) -> Option<f32> {
        self.is_on.then_some(self.step)
    }
}

pub const MOVE_STEPS: &[f32] = &[1.0, 2.0, 5.0, 10.0, 20.0, 25.0, 50.0, 100.0, 200.0, 500.0];
pub const TURN_STEPS: &[f32] = &[1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 45.0, 90.0];
pub const SCALE_STEPS: &[f32] = &[0.01, 0.05, 0.1, 0.25, 0.5, 1.0];

pub struct Viewport {
    pub eye: Eye,
    pub tool: Tool,
    /// Along the axes of the thing instead of the world's.
    pub is_local: bool,
    pub snaps: [Snap; 3],
    pub shows_icons: bool,
    /// Where it is in the window, in points.
    pub rect: Rect,
    /// Raises or lowers the ground under the pointer while the left button drags.
    pub sculpt_on: bool,
    /// Radius of the brush, in centimetres.
    pub sculpt_radius: f32,
    /// How much height each stroke adds, in centimetres; negative digs.
    pub sculpt_amount: f32,
    /// Drag-sculpts the loaded mesh under the pointer instead of the ground.
    pub mesh_sculpt_on: bool,
    /// Brush radius for the mesh drag, cm.
    pub mesh_sculpt_radius: f32,
    /// Brush amount for the mesh drag, cm along each vertex normal.
    pub mesh_sculpt_amount: f32,
    /// Stroke centres the drag queued this frame; the Sculpt Mesh panel drains them.
    pub mesh_sculpt_points: Vec<Vec3>,
    /// Every stroke so far, so each rebuild keeps the ones before it.
    paints: Vec<(Vec2, f32, f32)>,
    drag: Option<Drag>,
    hovered: Option<Handle>,
    /// Icons in the image, for the next click.
    icons: Vec<(Rect, EntryId)>,
    guest: Option<Guest>,
}

enum Drag {
    /// Flying. True once the mouse or a key has done something.
    Look(bool),
    Slide,
    Circle,
    /// Everything between two points.
    Frame {
        from: Pos2,
        adds: bool,
    },
    Pull(Grip),
}

/// What is being pulled at, as it was at the beginning.
struct Grip {
    gizmo: Gizmo,
    handle: Handle,
    from: Vec2,
    starts: Vec<(EntryId, ActorEntry, Transform)>,
    what: &'static str,
    done: Option<Pull>,
}

/// Something from the content that hovers over the level.
enum Guest {
    Thing(EntryId),
    /// Painted onto what is below it.
    Material(EntryId, String),
}

impl Viewport {
    pub fn new(eye: Eye) -> Self {
        Self {
            eye,
            tool: Tool::Move,
            is_local: false,
            snaps: [(true, 10.0), (true, 10.0), (false, 0.25)].map(|(is_on, step)| Snap { is_on, step }),
            shows_icons: true,
            rect: Rect::from_min_size(Pos2::ZERO, vec2(800.0, 450.0)),
            sculpt_on: false,
            sculpt_radius: 300.0,
            sculpt_amount: 40.0,
            mesh_sculpt_on: false,
            mesh_sculpt_radius: 30.0,
            mesh_sculpt_amount: 10.0,
            mesh_sculpt_points: Vec::new(),
            paints: Vec::new(),
            drag: None,
            hovered: None,
            icons: Vec::new(),
            guest: None,
        }
    }

    pub fn image(&self) -> Image {
        Image { view: self.eye.view, size: Vec2::new(self.rect.width(), self.rect.height()) }
    }

    /// Whether the mouse moves the camera, so that the pointer should stay
    /// where it is and not be seen.
    pub fn wants_mouse(&self) -> bool {
        matches!(self.drag, Some(Drag::Look(true) | Drag::Circle | Drag::Slide))
    }

    /// Whether something is held that is not let go of yet.
    pub fn is_busy(&self) -> bool {
        matches!(self.drag, Some(Drag::Pull(_))) || self.guest.is_some()
    }

    fn gizmo(&self, work: &Work) -> Option<Gizmo> {
        let entry = work.document.get(work.lead()?)?;
        let place = work.stage.place_of(&entry.data);
        // Sizes only make sense along the axes of the thing.
        let turn = if self.is_local || self.tool == Tool::Scale { place.rotation } else { Quat::IDENTITY };
        let axes = [Vec3::X, Vec3::Y, Vec3::Z].map(|axis| turn * axis);
        (self.tool != Tool::Select).then_some(Gizmo { tool: self.tool, place: place.translation, axes })
    }

    /// From a point of the window to one of the image, and back.
    fn inside(&self, at: Pos2) -> Vec2 {
        Vec2::new(at.x - self.rect.min.x, at.y - self.rect.min.y)
    }

    fn outside(&self, at: Vec2) -> Pos2 {
        pos2(at.x + self.rect.min.x, at.y + self.rect.min.y)
    }

    /// Lays out the view and does what the mouse and the keys ask for.
    pub fn show(&mut self, ui: &mut Ui, work: &mut Work, dt: f32) -> Response {
        self.rect = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(self.rect, Sense::click_and_drag());
        ui.painter().image(PICTURE, self.rect, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
        self.fly(ui, &response, work, dt);
        self.host(ui, &response, work);
        self.pull(ui, &response, work);
        self.paint(ui, work, &response);
        self.sculpt(ui, work, &response);
        if response.is_pointer_button_down_on() {
            response.request_focus();
        }
        response
    }

    fn fly(&mut self, ui: &Ui, response: &Response, work: &Work, dt: f32) {
        let image = self.image();
        let modifiers = ui.input(|input| input.modifiers);
        let holds =
            |button| response.is_pointer_button_down_on() && ui.input(|input| input.pointer.button_down(button));
        let wheel = if response.contains_pointer() { wheel(ui) } else { 0.0 };
        let is_flying = |drag: &Option<Drag>| matches!(drag, Some(Drag::Look(_) | Drag::Circle | Drag::Slide));
        if self.drag.is_none() {
            self.drag = match () {
                () if holds(PointerButton::Secondary) => Some(Drag::Look(false)),
                () if holds(PointerButton::Middle) => Some(Drag::Slide),
                () if modifiers.alt && self.hovered.is_none() && response.drag_started_by(PointerButton::Primary) => {
                    Some(Drag::Circle)
                }
                () => None,
            };
        } else if is_flying(&self.drag) && !ui.input(|input| input.pointer.any_down()) {
            self.drag = None;
        }
        let by = response.drag_motion();
        let by = Vec2::new(by.x, by.y);
        let mut direction = Vec3::ZERO;
        match &mut self.drag {
            Some(Drag::Look(is_moving)) => {
                let pressed = |key| f32::from(u8::from(ui.input(|input| input.key_down(key))));
                direction.x = pressed(Key::W) - pressed(Key::S) + pressed(Key::ArrowUp) - pressed(Key::ArrowDown);
                direction.y = pressed(Key::D) - pressed(Key::A) + pressed(Key::ArrowRight) - pressed(Key::ArrowLeft);
                direction.z = pressed(Key::E) - pressed(Key::Q);
                direction = direction.clamp(Vec3::NEG_ONE, Vec3::ONE);
                *is_moving |= direction != Vec3::ZERO || by != Vec2::ZERO || wheel != 0.0;
                direction *= if modifiers.shift { 3.0 } else { 1.0 };
                self.eye.look(by * 0.13);
                self.eye.speed = (self.eye.speed * 1.2f32.powf(wheel)).clamp(*SPEEDS.start(), *SPEEDS.end());
            }
            Some(Drag::Slide) => self.eye.slide(by, &image),
            Some(Drag::Circle) => self.eye.circle(by * 0.3),
            _ if wheel != 0.0 => {
                let at = response.hover_pos().unwrap_or(self.rect.center());
                let ray = image.ray(self.inside(at));
                let distance = work.touch(&ray, &[]).map_or(self.eye.distance, |(_, touch)| touch.distance);
                self.eye.approach(wheel, ray.at(distance.min(20_000.0)));
            }
            _ => {}
        }
        self.eye.fly(direction, dt);
    }

    /// Takes in what is dragged here from the content.
    fn host(&mut self, ui: &Ui, response: &Response, work: &mut Work) {
        let Some(item) = response.dnd_hover_payload::<Item>() else {
            if self.guest.take().is_some() {
                work.document.abandon();
                work.tidy();
            }
            return;
        };
        let Some(at) = ui.input(|input| input.pointer.latest_pos()) else { return };
        let ray = self.image().ray(self.inside(at));
        if item.kind == Kind::Material {
            let found = work
                .touch(&ray, &[])
                .and_then(|(_, touch)| work.stage.material_of(*work.stage.owners().get(touch.mesh)?));
            let is_same = match (&self.guest, &found) {
                (Some(Guest::Material(id, path)), Some((other, name))) => (id, path) == (other, name),
                (None, None) => true,
                _ => false,
            };
            if !is_same {
                if self.guest.take().is_some() {
                    work.document.abandon();
                }
                if let Some((id, path)) = found {
                    work.document.change("Material", &[id], |_, entry| {
                        entry.properties.insert(path.clone(), Value::Text(item.name.clone()));
                    });
                    self.guest = Some(Guest::Material(id, path));
                }
            }
        } else {
            let id = match self.guest {
                Some(Guest::Thing(id)) => id,
                _ => {
                    let Some(entry) = item.entry(work.assets()) else { return };
                    let id = work.add("Add", entry);
                    self.guest = Some(Guest::Thing(id));
                    // Its size decides where it goes.
                    work.stage.follow(&work.document);
                    id
                }
            };
            self.set_down(id, &ray, work);
        }
        if response.dnd_release_payload::<Item>().is_some() {
            if let Some(Guest::Material(id, _)) = self.guest.take() {
                work.choose(Some(id), false);
            }
            work.document.pause();
        }
    }

    /// Puts something where a ray meets the level.
    fn set_down(&self, id: EntryId, ray: &crate::pick::Ray, work: &mut Work) {
        let Some(entry) = work.document.get(id) else { return };
        let now = work.stage.place_of(&entry.data).translation;
        let class = entry.data.class.clone();
        let found = work.touch(ray, &[id]);
        let is_land = found.as_ref().and_then(|(id, _)| work.document.get(*id));
        let is_land = is_land.is_some_and(|entry| entry.data.class == "TerrainActor");
        let floor = || {
            let distance = ray.meet_plane(Vec3::ZERO, Vec3::Z).filter(|distance| *distance < 20_000.0);
            (ray.at(distance.unwrap_or(500.0)), Vec3::Z)
        };
        let (point, normal) = found.map_or_else(floor, |(_, Touch { point, normal, .. })| (point, normal));
        let bounds = work.stage.bounds_of(id).filter(|(min, max)| (*max - *min).max_element() < 1e6);
        // How far its middle has to stay away from what it is put on.
        let (offset, away) = match bounds {
            Some((min, max)) => (now - (min + max) * 0.5, (max - min) * 0.5),
            None if class == "PlayerStart" => (Vec3::ZERO, Vec3::splat(100.0)),
            None if class == "PointLight" => (Vec3::ZERO, Vec3::splat(80.0)),
            None if class == "SpotLight" => (Vec3::ZERO, Vec3::splat(300.0)),
            None if class == "PhysicsConstraint" => (Vec3::ZERO, Vec3::splat(100.0)),
            None => (Vec3::ZERO, Vec3::ZERO),
        };
        // Most things stand, even on slopes. Only walls push them away.
        let side = if normal.z > 0.5 { Vec3::Z } else { normal };
        let mut place = point + side * (side.abs() * away).element_sum() + offset;
        for axis in [0, 1] {
            place[axis] = snap(place[axis], self.snaps[0].step());
        }
        let stands = is_land && normal.z > 0.5;
        let height = place.z - point.z;
        work.document.change("Add", &[id], |_, entry| {
            entry.on_ground = stands && entry.class != "TerrainActor";
            entry.location = (place.x, place.y, if entry.on_ground { height } else { place.z });
        });
    }

    /// Puts something new into the middle of the view.
    pub fn bring(&self, item: &Item, work: &mut Work) {
        let Some(mut entry) = item.entry(work.assets()) else { return };
        if entry.class == "PhysicsConstraint" {
            // Whoever wants a joint has most likely chosen whom it should hold.
            let named = work.chosen.iter().filter_map(|id| work.document.get(*id)).map(|entry| &entry.data.name);
            let named = named.filter(|name| !name.is_empty()).map(|name| Value::Text(name.clone()));
            let ends = ["Constraint.actor1", "Constraint.actor2"].map(str::to_owned);
            entry.properties.extend(ends.into_iter().zip(named));
        }
        let id = work.add("Add", entry);
        work.stage.follow(&work.document);
        let image = self.image();
        self.set_down(id, &image.ray(image.size * 0.5), work);
        work.document.pause();
    }

    fn pull(&mut self, ui: &Ui, response: &Response, work: &mut Work) {
        let image = self.image();
        let (modifiers, origin, latest) =
            ui.input(|input| (input.modifiers, input.pointer.press_origin(), input.pointer.latest_pos()));
        let adds = modifiers.command || modifiers.shift;
        if self.drag.is_none() {
            let gizmo = self.gizmo(work);
            // By the time that a drag is known to be one, the pointer has moved.
            let at = if response.is_pointer_button_down_on() { origin } else { response.hover_pos() };
            self.hovered = gizmo.zip(at).and_then(|(gizmo, at)| gizmo.find(&image, self.inside(at)));
            if let (true, Some(from)) = (response.drag_started_by(PointerButton::Primary), origin) {
                self.drag = Some(match (gizmo, self.hovered) {
                    (Some(gizmo), Some(handle)) => {
                        let what = match self.tool {
                            _ if modifiers.alt => "Duplicate",
                            Tool::Turn => "Turn",
                            Tool::Scale => "Scale",
                            _ => "Move",
                        };
                        if modifiers.alt {
                            work.duplicate();
                        }
                        let starts = work.chosen.iter().filter_map(|id| {
                            let entry = work.document.get(*id)?;
                            Some((*id, entry.data.clone(), work.stage.place_of(&entry.data)))
                        });
                        Drag::Pull(Grip {
                            gizmo,
                            handle,
                            from: self.inside(from),
                            starts: starts.collect(),
                            what,
                            done: None,
                        })
                    }
                    _ => Drag::Frame { from, adds },
                });
            }
        }
        let is_over = !ui.input(|input| input.pointer.primary_down());
        let is_given_up = ui.input(|input| input.key_pressed(Key::Escape));
        let to = latest.map(|at| self.inside(at));
        match &mut self.drag {
            Some(Drag::Pull(_)) if is_given_up => {
                work.document.abandon();
                work.tidy();
                self.drag = None;
            }
            Some(Drag::Pull(grip)) => {
                if let Some(pull) = to.and_then(|to| grip.gizmo.pull(grip.handle, &image, grip.from, to)) {
                    let pull = grip.snap(pull, &self.snaps, self.is_local);
                    if grip.done != Some(pull) {
                        grip.apply(pull, work);
                    }
                }
                if is_over {
                    work.document.pause();
                    self.drag = None;
                }
            }
            Some(Drag::Frame { .. }) if is_given_up => self.drag = None,
            Some(Drag::Frame { from, adds }) if is_over => {
                let (frame, adds) = (Rect::from_two_pos(*from, latest.unwrap_or(*from)), *adds);
                self.drag = None;
                if !adds {
                    work.chosen.clear();
                }
                let found: BTreeSet<_> = self.within(frame, work).into_iter().collect();
                work.chosen.retain(|id| !found.contains(id));
                work.chosen.extend(found);
            }
            None | Some(Drag::Look(false)) if response.clicked() || response.secondary_clicked() => {
                let at = response.interact_pointer_pos().unwrap_or(self.rect.center());
                let id = self.find(at, work);
                // The menu of the right button is about everything chosen.
                if response.clicked() || !id.is_some_and(|id| work.is_chosen(id)) {
                    work.choose(id, adds && response.clicked());
                }
                if response.double_clicked() && id.is_some() {
                    work.order(Order::Focus);
                }
            }
            _ => {}
        }
    }

    /// What is at a point of the window.
    fn find(&self, at: Pos2, work: &Work) -> Option<EntryId> {
        let icon = self.icons.iter().rev().find(|(rect, _)| rect.contains(at));
        icon.map(|(_, id)| *id).or_else(|| {
            let (id, _) = work.touch(&self.image().ray(self.inside(at)), &[])?;
            // The ground is everywhere, so it is chosen in the list.
            (work.document.get(id)?.data.class != "TerrainActor").then_some(id)
        })
    }

    /// Everything whose middle is in a part of the image.
    fn within(&self, frame: Rect, work: &Work) -> Vec<EntryId> {
        let image = self.image();
        let is_inside = |id: EntryId, data: &ActorEntry| {
            let bounds = work.stage.bounds_of(id).filter(|(min, max)| (*max - *min).max_element() < 1e6);
            let middle = bounds.map_or_else(|| work.stage.place_of(data).translation, |(min, max)| (min + max) * 0.5);
            image.find(middle).is_some_and(|at| frame.contains(self.outside(at)))
        };
        let entries = work.document.entries().iter().filter(|entry| entry.data.class != "TerrainActor");
        entries.filter(|entry| is_inside(entry.id, &entry.data)).map(|entry| entry.id).collect()
    }

    fn paint(&mut self, ui: &Ui, work: &Work, response: &Response) {
        let (image, corner, painter) = (self.image(), self.rect.min, ui.painter_at(self.rect));
        let latest = ui.input(|input| input.pointer.latest_pos());
        // The renderer draws a line around all of them.
        for id in work.chosen.iter().rev().take(200) {
            paint_reach(&painter, &image, corner, work, *id);
        }
        self.icons.clear();
        if self.shows_icons {
            self.paint_icons(ui, &painter, work, response);
        }
        match &self.drag {
            Some(Drag::Pull(grip)) => {
                let mut gizmo = grip.gizmo;
                match grip.done {
                    Some(Pull::Move(way)) => gizmo.place += way,
                    Some(Pull::Turn(axis, angle)) => {
                        gizmo.paint_turn(&painter, &image, corner, grip.from, axis, angle);
                    }
                    _ => {}
                }
                gizmo.paint(&painter, &image, corner, Some(grip.handle), true);
                if let (Some(done), Some(at)) = (grip.done, latest) {
                    note(&painter, at + vec2(18.0, 18.0), Align2::LEFT_TOP, &describe(done));
                }
            }
            Some(Drag::Frame { from, .. }) => {
                let frame = Rect::from_two_pos(*from, latest.unwrap_or(*from));
                let (fill, line) = (theme::ACCENT.gamma_multiply(0.12), Stroke::new(1.0, theme::ACCENT));
                painter.rect(frame, 0.0, fill, line, egui::StrokeKind::Inside);
            }
            Some(Drag::Look(true)) => {
                let speed = format!("{}: {}/s", tr("Speed"), length(self.eye.speed));
                note(&painter, self.rect.center_bottom() - vec2(0.0, 14.0), Align2::CENTER_BOTTOM, &speed);
            }
            _ => {
                if let Some(gizmo) = self.gizmo(work).filter(|_| self.guest.is_none()) {
                    gizmo.paint(&painter, &image, corner, self.hovered, false);
                    if self.hovered.is_some() && response.hovered() {
                        ui.set_cursor_icon(CursorIcon::Grab);
                    }
                }
            }
        }
    }

    /// Raises or lowers the ground under the pointer while the left button drags.
    fn sculpt(&mut self, ui: &Ui, work: &mut Work, response: &Response) {
        if self.mesh_sculpt_on {
            let down =
                response.is_pointer_button_down_on() && ui.input(|input| input.pointer.button_down(PointerButton::Primary));
            if down {
                if let Some(at) = response.hover_pos().filter(|at| self.rect.contains(*at)) {
                    let ray = self.image().ray(self.inside(at));
                    if let Some((_, touch)) = work.touch(&ray, &[]) {
                        self.mesh_sculpt_points.push(ray.at(touch.distance));
                    }
                }
            }
            return;
        }
        if !self.sculpt_on {
            return;
        }
        let down =
            response.is_pointer_button_down_on() && ui.input(|input| input.pointer.button_down(PointerButton::Primary));
        if !down {
            return;
        }
        let Some(at) = response.hover_pos() else { return };
        if !self.rect.contains(at) || ui.input(|input| input.pointer.delta().length() < 0.5) {
            return;
        }
        let ray = self.image().ray(self.inside(at));
        let Some((_, touch)) = work.touch(&ray, &[]) else {
            eprintln!("[SCULPT] on down hover but the ray touched nothing");
            return;
        };
        let point = ray.at(touch.distance);
        let world = &work.stage.world;
        let mut name = None;
        for (id, _, terrain) in world.components_of_type::<Terrain>() {
            let local = world.component_transform(id).inverse_transform_point(point);
            self.paints.push((ferrum_core::vec2(local.x, local.y), self.sculpt_radius, self.sculpt_amount));
            name = Some(terrain.terrain.as_str().to_owned());
        }
        if let Some(name) = name {
            let began = std::time::Instant::now();
            let made = work.assets().terrain_painted(&name, &self.paints);
            eprintln!(
                "[SCULPT] {name} paints={} point={point:?} ok={} ms={:.1}",
                self.paints.len(),
                made.is_ok(),
                began.elapsed().as_secs_f32() * 1000.0
            );
        } else {
            eprintln!("[SCULPT] no Terrain component in the level");
        }
    }

    /// Forgets every sculpted stroke, back to the ground as the file describes it.
    pub fn clear_paint(&mut self) {
        self.paints.clear();
    }

    /// Pictures for what cannot be seen, such as lamps and sounds.
    fn paint_icons(&mut self, ui: &Ui, painter: &egui::Painter, work: &Work, response: &Response) {
        let image = self.image();
        let chosen: HashSet<_> = work.chosen.iter().collect();
        let mut found = Vec::new();
        for entry in work.document.entries() {
            let actors = work.stage.actors_of(entry.id);
            if entry.data.class == "TerrainActor" || actors.iter().any(|actor| work.stage.is_visible(*actor)) {
                continue;
            }
            let place = work.stage.place_of(&entry.data).translation;
            let Some(at) = image.find(place).map(|at| self.outside(at)) else { continue };
            if self.rect.expand(20.0).contains(at) {
                found.push((image.depth(place), at, entry));
            }
        }
        // The nearest one is painted last.
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (depth, at, entry) in found {
            let is_chosen = chosen.contains(&entry.id);
            let nearness = (1.0 - (depth - 2500.0) / 12_000.0).clamp(0.25, 1.0);
            let alpha = if is_chosen { 1.0 } else { nearness * 0.9 };
            let size = 12.0 + 8.0 * nearness;
            let color = match () {
                () if !work.stage.problems_of(entry.id).is_empty() => theme::PROBLEM,
                () if is_chosen => theme::ACCENT,
                () => Color32::WHITE,
            };
            let rect = Rect::from_center_size(at, vec2(size, size));
            painter.circle_filled(at, size * 0.78, Color32::from_black_alpha((130.0 * alpha) as u8));
            icons::paint(painter, rect, icon_of(&entry.data), color.gamma_multiply(alpha));
            self.icons.push((rect.expand(4.0), entry.id));
        }
        let pointed = response.hover_pos().filter(|_| self.drag.is_none() && self.hovered.is_none());
        let pointed = pointed.and_then(|at| self.icons.iter().rev().find(|(rect, _)| rect.contains(at)));
        if let Some((rect, id)) = pointed {
            note(painter, rect.center_bottom() + vec2(0.0, 6.0), Align2::CENTER_TOP, &work.label(*id));
            ui.set_cursor_icon(CursorIcon::PointingHand);
        }
    }
}

/// How many steps the wheel has turned.
fn wheel(ui: &Ui) -> f32 {
    let steps = |event: &Event| match event {
        Event::MouseWheel { unit: MouseWheelUnit::Point, delta, .. } => delta.y / 50.0,
        Event::MouseWheel { delta, .. } => delta.y,
        _ => 0.0,
    };
    ui.input(|input| input.events.iter().map(steps).sum())
}

impl Grip {
    fn snap(&self, pull: Pull, snaps: &[Snap; 3], is_local: bool) -> Pull {
        let lead = self.starts.last().map_or(Transform::IDENTITY, |(_, _, place)| *place);
        match pull {
            Pull::Move(way) => {
                let snapped = self.gizmo.axes.map(|axis| {
                    let along = way.dot(axis);
                    // Along the world, things end up at even numbers. Pulling
                    // along one axis must not move them along the others.
                    let start = if is_local { 0.0 } else { lead.translation.dot(axis) };
                    let is_pulled = along.abs() > 1e-3;
                    if is_pulled { axis * (snap(start + along, snaps[0].step()) - start) } else { Vec3::ZERO }
                });
                Pull::Move(snapped.into_iter().sum())
            }
            Pull::Turn(axis, angle) => Pull::Turn(axis, snap(angle, snaps[1].step())),
            Pull::Scale(factors) => Pull::Scale(Vec3::from_array(std::array::from_fn(|axis| {
                let (old, step) = (lead.scale[axis], snaps[2].step());
                if (factors[axis] - 1.0).abs() < 1e-4 || old == 0.0 {
                    return 1.0;
                }
                let new = snap(old * factors[axis], step);
                // Nothing should vanish.
                let least = step.unwrap_or(0.01).min(old.abs());
                if new.abs() < least { least / old.abs() } else { new / old }
            }))),
        }
    }

    fn apply(&mut self, pull: Pull, work: &mut Work) {
        self.done = Some(pull);
        let pivot = self.gizmo.place;
        let frame = self.starts.last().map_or(Quat::IDENTITY, |(_, _, place)| place.rotation);
        let carried = |start: &Transform| {
            let arm = start.translation - pivot;
            match pull {
                Pull::Move(way) => Transform { translation: start.translation + way, ..*start },
                Pull::Turn(_, 0.0) => *start,
                Pull::Turn(axis, angle) => {
                    let turn = Quat::from_axis_angle(axis, angle.to_radians());
                    let rotation = (turn * start.rotation).normalize();
                    Transform { translation: pivot + turn * arm, rotation, ..*start }
                }
                Pull::Scale(factors) => {
                    let translation = pivot + frame * (frame.inverse() * arm * factors);
                    Transform { translation, scale: start.scale * factors, ..*start }
                }
            }
        };
        let ids: Vec<_> = self.starts.iter().map(|(id, ..)| *id).collect();
        work.document.change(self.what, &ids, |id, entry| {
            if let Some((_, old, start)) = self.starts.iter().find(|(other, ..)| *other == id) {
                (entry.location, entry.rotation, entry.scale) = (old.location, old.rotation, old.scale);
                carry(entry, *start, carried(start));
            }
        });
    }
}
