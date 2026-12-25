//! What is drawn over the view of the level.

use std::f32::consts::FRAC_PI_2;

use egui::{Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Stroke, pos2, vec2};
use ferrum_core::{Quat, Transform, Vec3};
use ferrum_engine::{ActorEntry, ComponentId, JointKind, Value, components::PhysicsConstraintComponent};

use crate::{
    camera::Image,
    document::EntryId,
    gizmo::Pull,
    icons::{self, Icon},
    theme,
    work::Work,
};

/// The picture that stands for an actor.
pub fn icon_of(data: &ActorEntry) -> Icon {
    match data.class.as_str() {
        "PlayerStart" => icons::PERSON,
        "DirectionalLight" => icons::SUN,
        "PointLight" => icons::BULB,
        "SpotLight" => icons::SPOT,
        "PhysicsConstraint" => icons::JOINT,
        "SkyAtmosphere" => icons::SKY,
        "PostProcessVolume" => icons::SLIDERS,
        "ParticleActor" => icons::EFFECT,
        "AmbientSound" => icons::SOUND,
        "LabelActor" => icons::LABEL,
        "TerrainActor" => icons::TERRAIN,
        "SkeletalMeshActor" => icons::MOTION,
        "StaticMeshActor" => icons::MODEL,
        class if class.ends_with(".ron") => icons::PREFAB,
        class if class.ends_with(".rhai") => icons::SCRIPT,
        _ => icons::GEAR,
    }
}

/// A few words on a dark ground.
pub fn note(painter: &Painter, at: Pos2, align: Align2, text: &str) -> Rect {
    let text = painter.layout_no_wrap(text.to_owned(), FontId::proportional(theme::USUAL), theme::BRIGHT);
    let rect = align.anchor_size(at, text.size() + vec2(16.0, 8.0));
    painter.rect_filled(rect, CornerRadius::same(5), Color32::from_black_alpha(190));
    painter.galley(rect.min + vec2(8.0, 4.0), text, theme::BRIGHT);
    rect
}

/// What a pull does, in numbers.
pub fn describe(pull: Pull) -> String {
    match pull {
        Pull::Move(way) => {
            let parts = [("X", way.x), ("Y", way.y), ("Z", way.z)];
            let parts = parts.into_iter().filter(|(_, way)| way.abs() > 0.004);
            let text = parts.map(|(name, way)| format!("{name} {}", length(way))).collect::<Vec<_>>().join("   ");
            if text.is_empty() { length(0.0) } else { text }
        }
        Pull::Turn(_, angle) => format!("{}°", round(angle)),
        Pull::Scale(factors) => match factors.to_array() {
            [x, y, z] if x == y && y == z => format!("× {}", round(x)),
            [x, y, z] => format!("× {}, {}, {}", round(x), round(y), round(z)),
        },
    }
}

fn round(value: f32) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').replace("-0", "0").to_owned()
}

/// Lengths in the unit that suits them.
pub fn length(cm: f32) -> String {
    if cm.abs() >= 100_000.0 {
        format!("{} km", round(cm / 100_000.0))
    } else if cm.abs() >= 1000.0 {
        format!("{} m", round(cm / 100.0))
    } else {
        format!("{} cm", round(cm))
    }
}

/// Lines in the world.
struct Pen<'a> {
    painter: &'a Painter,
    image: &'a Image,
    corner: Pos2,
    stroke: Stroke,
}

impl Pen<'_> {
    fn lines(&self, points: impl IntoIterator<Item = Vec3>) {
        let place = |point| self.image.find(point).map(|at| pos2(self.corner.x + at.x, self.corner.y + at.y));
        let points: Vec<_> = points.into_iter().map(place).collect();
        for pair in points.windows(2) {
            if let [Some(a), Some(b)] = pair {
                self.painter.line_segment([*a, *b], self.stroke);
            }
        }
    }

    fn circle(&self, middle: Vec3, a: Vec3, b: Vec3) {
        let turn = |i: i32| (i as f32 / 64.0 * std::f32::consts::TAU).sin_cos();
        self.lines((0..=64).map(turn).map(|(sin, cos)| middle + a * cos + b * sin));
    }

    fn ball(&self, middle: Vec3, radius: f32) {
        for (a, b) in [(Vec3::X, Vec3::Y), (Vec3::Y, Vec3::Z), (Vec3::Z, Vec3::X)] {
            self.circle(middle, a * radius, b * radius);
        }
    }

    /// Everything up to `reach` that is at most so many degrees from straight
    /// ahead.
    fn cone(&self, place: &Transform, reach: f32, angle: f32) {
        let (out, along) = angle.to_radians().sin_cos();
        let turned = |axis: Vec3| place.rotation * axis;
        let (tip, sides) = (place.translation, [turned(Vec3::Y) * out * reach, turned(Vec3::Z) * out * reach]);
        let middle = tip + turned(Vec3::X) * along * reach;
        self.circle(middle, sides[0], sides[1]);
        for side in [sides[0], -sides[0], sides[1], -sides[1]] {
            self.lines([tip, middle + side]);
        }
    }

    fn cube(&self, place: &Transform, half: Vec3) {
        let corner = |x: f32, y: f32, z: f32| place.transform_point(half * Vec3::new(x, y, z));
        for z in [-1.0, 1.0] {
            let around = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0)];
            self.lines(around.map(|(x, y)| corner(x, y, z)));
        }
        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            self.lines([corner(x, y, -1.0), corner(x, y, 1.0)]);
        }
    }

    fn arrow(&self, from: Vec3, along: Vec3) {
        let side = along.any_orthonormal_vector() * along.length();
        let tip = from + along;
        self.lines([from, tip]);
        for side in [side, -side] {
            self.lines([tip, from + along * 0.8 + side * 0.1]);
        }
    }
}

/// How far something reaches: the light of a lamp, or the box that notices
/// who comes in.
pub fn paint_reach(painter: &Painter, image: &Image, corner: Pos2, work: &Work, id: EntryId) {
    let stroke = Stroke::new(1.2, theme::ACCENT.gamma_multiply(0.75));
    let pen = Pen { painter, image, corner, stroke };
    let world = &work.stage.world;
    let actors = work.stage.actors_of(id);
    // Whole villages would be nothing but lines.
    for actor in actors.iter().take(12) {
        let place = world.actor_transform(*actor);
        if world.actor_class(*actor) == "PlayerStart" {
            let middle = place.translation;
            for z in [-90.0, 90.0] {
                pen.circle(middle + Vec3::Z * z, Vec3::X * 35.0, Vec3::Y * 35.0);
            }
            pen.arrow(middle, Quat::from_rotation_z(place.rotator().yaw.to_radians()) * Vec3::X * 120.0);
        }
        for part in world.components_of(*actor) {
            paint_part(&pen, work, *part);
        }
    }
}

fn paint_part(pen: &Pen, work: &Work, part: ComponentId) {
    let world = &work.stage.world;
    let place = world.component_transform(part);
    let number = |name: &str| match world.component_property(part, name) {
        Some(Value::Float(value)) => value as f32,
        _ => 0.0,
    };
    match world.component_class(part).map_or("", |class| class.name) {
        "PointLightComponent" => pen.ball(place.translation, number("attenuation_radius")),
        "SpotLightComponent" => {
            let [reach, inner, outer] = ["attenuation_radius", "inner_cone_angle", "outer_cone_angle"].map(number);
            pen.cone(&place, reach, outer);
            pen.cone(&place, reach, inner.min(outer));
        }
        "PhysicsConstraintComponent" => paint_joint(pen, work, part, &place),
        "DirectionalLightComponent" => pen.arrow(place.translation, place.forward() * 200.0),
        "BoxTrigger" => {
            if let Some(Value::Vector(half)) = world.component_property(part, "half_extent") {
                pen.cube(&place, half);
            }
        }
        "Camera" => {
            let half = (number("field_of_view") * 0.5).to_radians().tan() * 100.0;
            let point = |y: f32, z: f32| place.transform_point(Vec3::new(100.0, y * half, z * half * 0.5625));
            let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0)];
            pen.lines(corners.map(|(y, z)| point(y, z)));
            corners[..4].iter().for_each(|(y, z)| pen.lines([place.translation, point(*y, *z)]));
        }
        _ => {}
    }
}

/// Whom a joint holds, and what they can still do.
fn paint_joint(pen: &Pen, work: &Work, part: ComponentId, place: &Transform) {
    let world = &work.stage.world;
    let Some(joint) = world.component::<PhysicsConstraintComponent>(part.cast()) else { return };
    let owner = world.component_owner(part);
    let find = |name: &str| owner.and_then(|owner| world.find_beside(owner, name)).map(|id| world.actor_transform(id));
    let held = find(joint.actor1.as_str()).map(|held| held.translation);
    for end in [held, find(joint.actor2.as_str()).map(|holder| holder.translation)].into_iter().flatten() {
        pen.lines([place.translation, end]);
    }
    let [x, y, z] = [Vec3::X, Vec3::Y, Vec3::Z].map(|axis| place.rotation * axis);
    let middle = place.translation;
    match joint.joint_kind() {
        JointKind::Hinge => {
            // A piece of a circle shows how far it turns, beginning where it is.
            let arm = held.map_or(x * 60.0, |held| (held - middle).reject_from_normalized(z));
            let arm = if arm.length() > 5.0 { arm.clamp_length(25.0, 300.0) } else { x * 60.0 };
            pen.lines([middle - z * 40.0, middle + z * 40.0]);
            let side = z.cross(arm);
            let (low, high) = if joint.limited { (joint.lower_limit, joint.upper_limit) } else { (0.0, 360.0) };
            let point = |i: i32| {
                let (sin, cos) = (low + (high - low) * i as f32 / 48.0).to_radians().sin_cos();
                middle + arm * cos + side * sin
            };
            pen.lines((0..=48).map(point));
            if joint.limited {
                pen.lines([point(0), middle, point(48)]);
            }
        }
        JointKind::Slider => {
            let (low, high) = if joint.limited { (joint.lower_limit, joint.upper_limit) } else { (-100.0, 100.0) };
            pen.arrow(middle + x * low, x * (high - low));
            for end in [low, high].into_iter().filter(|_| joint.limited) {
                pen.lines([middle + x * end - y * 8.0, middle + x * end + y * 8.0]);
            }
        }
        JointKind::Ball if joint.limited => {
            let down = Transform {
                translation: middle,
                rotation: place.rotation * Quat::from_rotation_y(FRAC_PI_2),
                ..*place
            };
            pen.cone(&down, 60.0, joint.upper_limit);
        }
        JointKind::Ball | JointKind::Fixed => pen.ball(middle, 12.0),
        JointKind::Rope | JointKind::Spring => pen.ball(middle, 4.0),
    }
}
