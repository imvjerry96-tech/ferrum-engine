//! Models described in text: shapes put together, with joints and movements.
//!
//! ```ron
//! (
//!     materials: {"paint": "materials/paint.ron"},
//!     joints: [(name: "body", at: (0, 0, 40)), (name: "left_arm", parent: "body", at: (0, -30, 20), mirror: true)],
//!     parts: [
//!         (shape: Box(size: (50, 40, 60), bevel: 6), material: "paint", joint: "body"),
//!         (shape: Capsule(radius: 6, height: 40), joint: "left_arm", at: (0, 0, -20), mirror: true),
//!         (shape: Box(size: (20, 20, 30), bevel: 3), material: "paint", at: (0, 0, 15),
//!          modifiers: [Taper(toward: 0.6), Noise(cm: 1, seed: 4)]),
//!     ],
//!     clips: {"Wave": (duration: 1, looping: true, turn: {"left_arm": [(0, (0, 0, 0)), (0.5, (0, 0, -120))]})},
//! )
//! ```
//!
//! `(like: "models/robot.ron", materials: {"paint": "materials/red_paint.ron"})`
//! or without its hat, if those parts have the name: `without: ["hat"]`.
//! is the same model in another colour.

use std::{collections::BTreeMap, f32::consts::TAU, sync::Arc};

use ferrum_core::{Quat, Rotator, Transform, Vec2, Vec3, vec2, vec3};
use rayon::prelude::*;
use serde::Deserialize;
use crate::boolean::{CarveOp, carve, gate};

use crate::{
    Clip, Geometry, Material, Mesh, Point, Skeleton, Skin,
    animation::ClipText,
    formula::{hash, unit},
    inline::inline_variants,
    material::ColorText,
    plants::{Grass, Tree},
    relief,
    shapes::on_sphere,
};

/// A mesh with the movements that came with it.
pub struct Model {
    pub mesh: Arc<Mesh>,
    pub clips: Vec<Arc<Clip>>,
    /// The additive pose layers of `layers:` in the model file.
    pub layers: Vec<crate::animation::Layer>,
}

impl Model {
    pub fn clip(&self, name: &str) -> Option<&Arc<Clip>> {
        self.clips.iter().find(|clip| clip.name.eq_ignore_ascii_case(name))
    }

    /// The base clip's pose with the named layers folded in, in order.
    pub fn posed(
        &self,
        base: &str,
        time: f32,
        layers: &[(&str, f32)],
    ) -> Result<crate::Pose, String> {
        let skeleton = self
            .mesh
            .skeleton
            .as_ref()
            .ok_or("the model has no skeleton")?;
        let clip = self
            .clip(base)
            .ok_or_else(|| format!("the model has no clip {base}"))?;
        let mut pose = clip.sample(skeleton, time, true);
        for (name, weight) in layers {
            let layer = self
                .layers
                .iter()
                .find(|l| l.name.eq_ignore_ascii_case(name))
                .ok_or_else(|| format!("the model has no layer {name}"))?;
            layer.fold(&mut pose, skeleton, time, *weight);
        }
        Ok(pose)
    }

    /// The posed clip with the layers folded in, then squashed and stretched
    /// by how fast the joints move: the cartoon pull on top of everything
    /// else. `squash` 0 returns the plain posed clip.
    pub fn posed_squashed(
        &self,
        base: &str,
        time: f32,
        layers: &[(&str, f32)],
        squash: f32,
    ) -> Result<crate::Pose, String> {
        let skeleton = self
            .mesh
            .skeleton
            .as_ref()
            .ok_or("the model has no skeleton")?;
        let clip = self
            .clip(base)
            .ok_or_else(|| format!("the model has no clip {base}"))?;
        let mut pose = clip.sample(skeleton, time, true);
        for (name, weight) in layers {
            let layer = self
                .layers
                .iter()
                .find(|l| l.name.eq_ignore_ascii_case(name))
                .ok_or_else(|| format!("the model has no layer {name}"))?;
            layer.fold(&mut pose, skeleton, time, *weight);
        }
        crate::squash::apply(clip, skeleton, &mut pose, time, squash);
        Ok(pose)
    }
}

type Triple = (f32, f32, f32);

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, remote = "Self")]
pub enum Shape {
    /// With rounded edges when `bevel` is above zero.
    Box {
        size: Triple,
        #[serde(default)]
        bevel: f32,
    },
    Ball {
        size: Triple,
    },
    Cylinder {
        radius: f32,
        height: f32,
        #[serde(default)]
        top_radius: Option<f32>,
        #[serde(default)]
        bevel: f32,
        #[serde(default = "sides")]
        sides: u32,
    },
    Capsule {
        radius: f32,
        /// Including both ends.
        height: f32,
        #[serde(default = "sides")]
        sides: u32,
    },
    Ring {
        radius: f32,
        thickness: f32,
        #[serde(default = "sides")]
        sides: u32,
    },
    /// Turned on a lathe: pairs of radius and height.
    Lathe {
        profile: Vec<(f32, f32)>,
        #[serde(default = "sides")]
        sides: u32,
    },
    /// Follows a smooth path.
    Tube {
        path: Vec<Triple>,
        radius: f32,
        #[serde(default)]
        end_radius: Option<f32>,
        #[serde(default = "tube_sides")]
        sides: u32,
    },
    /// A flat outline given a height.
    Extrude {
        outline: Vec<(f32, f32)>,
        height: f32,
        #[serde(default)]
        bevel: f32,
    },
    /// A thin sheet facing up, bent by a number of degrees along x.
    Sheet {
        size: (f32, f32),
        #[serde(default)]
        bend: f32,
    },
    Rock {
        size: Triple,
        #[serde(default = "rock_roughness")]
        roughness: f32,
        #[serde(default)]
        seed: u32,
        #[serde(default = "rock_detail")]
        detail: u32,
    },
    /// Wood of the part's material, with leaves of another.
    Tree(Tree),
    /// Many blades on a patch of ground.
    Grass(Grass),
    /// Another model file, with its own materials.
    Model(String),
}

inline_variants!(Shape: Tree, Grass);

fn sides() -> u32 {
    48
}

fn same_size() -> (f32, f32) {
    (1.0, 1.0)
}

fn tube_sides() -> u32 {
    16
}

fn rock_roughness() -> f32 {
    0.3
}

fn rock_detail() -> u32 {
    48
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
pub enum Copies {
    #[default]
    One,
    Row {
        count: u32,
        step: Triple,
    },
    /// Around the vertical axis.
    Ring {
        count: u32,
    },
    /// Thrown on a patch of ground, each turned another way.
    Scatter {
        count: u32,
        size: (f32, f32),
        /// The smallest and the largest.
        #[serde(default = "same_size")]
        scale: (f32, f32),
        #[serde(default)]
        seed: u32,
    },
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    /// Only for models that are like this one, but without some of its parts.
    /// Several may have the same name.
    #[serde(default)]
    pub name: String,
    pub shape: Shape,
    /// Centimetres, seen from the joint, or from the model when there is none.
    #[serde(default)]
    pub at: Triple,
    /// Pitch, yaw and roll in degrees.
    #[serde(default)]
    pub turn: Triple,
    #[serde(default = "one")]
    pub scale: Triple,
    #[serde(default)]
    pub material: String,
    /// Multiplies the material's colour.
    #[serde(default)]
    pub color: Option<ColorText>,
    #[serde(default)]
    pub joint: Option<String>,
    /// Bends smoothly along these joints instead of following one stiffly.
    #[serde(default)]
    pub bend: Vec<String>,
    /// Adds the same on the other side (y), with `left` and `right` swapped
    /// in the names of joints.
    #[serde(default)]
    pub mirror: bool,
    #[serde(default)]
    pub copies: Copies,
    /// Procedural edits applied to the part's geometry, in order, before placement.
    #[serde(default)]
    pub modifiers: Vec<Modifier>,
    /// Never stands in the way, like leaves.
    #[serde(default)]
    pub passable: bool,
    /// Gives the surface the real shape of its material's pictures, with points
    /// this many centimetres apart.
    #[serde(default)]
    pub relief: Option<f32>,
    /// Shape keys, by name: one delta per vertex of the shape, in build order.
    /// A delta is an offset in centimetres, added to its vertex while the
    /// morph's weight goes from 0 to 1. Vertices at the same spot share the
    /// last delta written for it.
    #[serde(default)]
    pub morphs: BTreeMap<String, Vec<Triple>>,
}

fn one() -> Triple {
    (1.0, 1.0, 1.0)
}

/// What to do to a part's geometry before it is placed: the procedural stack
/// an author or an agent reaches for instead of writing thousands of vertices.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Modifier {
    /// Splits every triangle in four, `levels` times over.
    Subdivide {
        #[serde(default = "one_level")]
        levels: u32,
    },
    /// Narrows toward the top: 0 ends in a point, 1 leaves it alone, more flares.
    Taper {
        #[serde(default = "one_ratio")]
        toward: f32,
    },
    /// Wraps the part around the X axis, this many degrees over its height.
    Bend {
        angle: f32,
    },
    /// Twists around the vertical axis, this many degrees over its height.
    Twist {
        angle: f32,
    },
    /// Pushes every point along its normal, hashed within `cm`.
    Noise {
        #[serde(default = "one_ratio")]
        cm: f32,
        #[serde(default)]
        seed: u32,
    },
    /// Cuts the part with another shape: taken from it, added to it, or crossed
    /// with it. What the cut leaves behind is repaired before the next modifier
    /// runs, so a sliver never reaches Subdivide or a skin.
    Carve {
        op: CarveOp,
        shape: Shape,
    },
}

fn one_level() -> u32 {
    1
}

fn one_ratio() -> f32 {
    1.0
}

/// The lowest and highest z of a geometry: what the vertical modifiers measure against.
fn height_of(given: &Geometry) -> (f32, f32) {
    let mut lo = f32::INFINITY;
    let mut hi = f32::NEG_INFINITY;
    for point in &given.points {
        lo = lo.min(point.position.z);
        hi = hi.max(point.position.z);
    }
    (lo, hi)
}

/// A stable hash in [-1, 1] of a point's place, for the noise modifier.
fn hash3(x: i32, y: i32, z: i32, seed: u32) -> f32 {
    let mut h = seed ^ 0x9e37_79b9;
    for value in [x, y, z] {
        h = (h ^ value as u32).wrapping_mul(0x0100_0193);
        h ^= h >> 15;
    }
    (h & 0x00ff_ffff) as f32 / 0x00ff_ffff as f32 * 2.0 - 1.0
}

impl Modifier {
    /// The geometry after this modifier, in the part's own space.
    pub fn applied(&self, given: &Geometry) -> Result<Geometry, String> {
        let (lo, hi) = height_of(given);
        let tall = (hi - lo).max(1e-6);
        let mut out = given.clone();
        match self {
            Modifier::Subdivide { levels } => {
                for _ in 0..*levels {
                    out = subdivide(&out);
                }
            }
            Modifier::Taper { toward } => {
                for point in out.points.iter_mut() {
                    let t = (point.position.z - lo) / tall;
                    let scale = 1.0 + (toward - 1.0) * t;
                    point.position.x *= scale;
                    point.position.y *= scale;
                }
            }
            Modifier::Bend { angle } => {
                let total = angle.to_radians();
                for point in out.points.iter_mut() {
                    let theta = total * (point.position.z - lo) / tall;
                    let (cos, sin) = (theta.cos(), theta.sin());
                    let (y, z) = (point.position.y, point.position.z - lo);
                    point.position.y = y * cos - z * sin;
                    point.position.z = lo + y * sin + z * cos;
                    let (ny, nz) = (point.normal.y, point.normal.z);
                    point.normal.y = ny * cos - nz * sin;
                    point.normal.z = ny * sin + nz * cos;
                }
            }
            Modifier::Twist { angle } => {
                let total = angle.to_radians();
                for point in out.points.iter_mut() {
                    let theta = total * (point.position.z - lo) / tall;
                    let (cos, sin) = (theta.cos(), theta.sin());
                    let (x, y) = (point.position.x, point.position.y);
                    point.position.x = x * cos - y * sin;
                    point.position.y = x * sin + y * cos;
                    let (nx, ny) = (point.normal.x, point.normal.y);
                    point.normal.x = nx * cos - ny * sin;
                    point.normal.y = nx * sin + ny * cos;
                }
            }
            Modifier::Noise { cm, seed } => {
                for point in out.points.iter_mut() {
                    if point.normal.length_squared() < 1e-8 {
                        continue;
                    }
                    let cell = (point.position / 0.5).round();
                    let h = hash3(cell.x as i32, cell.y as i32, cell.z as i32, *seed);
                    point.position += point.normal * (cm * h);
                }
            }
            Modifier::Carve { op, shape } => {
                let other = shape.geometry()?;
                out = gate(&carve(&out, &other, *op));
            }
        }
        Ok(out)
    }
}

/// Splits every triangle in four, sharing the new edge points so the surface stays closed.
fn subdivide(given: &Geometry) -> Geometry {
    let mut points = given.points.clone();
    let mut skin = given.skin.clone();
    let mut edges: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    let mut indices = Vec::with_capacity(given.indices.len() * 4);
    let mut midpoint = |a: u32, b: u32| -> u32 {
        let key = (a.min(b), a.max(b));
        if let Some(&found) = edges.get(&key) {
            return found;
        }
        let (pa, pb) = (&points[a as usize], &points[b as usize]);
        let mut middle = pa.clone();
        middle.position = (pa.position + pb.position) * 0.5;
        let normal = pa.normal + pb.normal;
        middle.normal = if normal.length_squared() > 1e-8 { normal } else { Vec3::ZERO };
        middle.uv = (pa.uv + pb.uv) * 0.5;
        middle.tangent = pa.tangent + pb.tangent;
        middle.color = (pa.color + pb.color) * 0.5;
        points.push(middle);
        if !given.skin.is_empty() {
            skin.push(given.skin[a as usize]);
        }
        let at = (points.len() - 1) as u32;
        edges.insert(key, at);
        at
    };
    for chunk in given.indices.chunks_exact(3) {
        let (a, b, c) = (chunk[0], chunk[1], chunk[2]);
        let (ab, bc, ca) = (midpoint(a, b), midpoint(b, c), midpoint(c, a));
        indices.extend([a, ab, ca, ab, b, bc, ca, bc, c, ab, bc, ca]);
    }
    Geometry { points, skin, indices, material: given.material, passable: given.passable, relief: given.relief, morphs: given.morphs.clone(), weights: given.weights.clone() }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JointText {
    pub name: String,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub at: Triple,
    #[serde(default)]
    pub turn: Triple,
    #[serde(default)]
    pub mirror: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ModelText {
    /// Another model file. Everything is as it is there, except for what is
    /// said here: materials and clips with the same names, and more parts.
    pub like: String,
    /// The names of parts of the other model that this one does not have.
    pub without: Vec<String>,
    /// Short names for material files.
    pub materials: BTreeMap<String, String>,
    pub joints: Vec<JointText>,
    pub parts: Vec<Part>,
    pub clips: BTreeMap<String, ClipText>,
    /// Additive pose layers, folded into a clip on demand.
    #[serde(default)]
    pub layers: Vec<crate::animation::LayerText>,
}

impl ModelText {
    /// Lays it over another one.
    pub(crate) fn over(self, below: Self) -> Result<Self, String> {
        let mut all = below;
        for name in &self.without {
            if !all.parts.iter().any(|part| part.name == *name) {
                let mut known: Vec<_> = all.parts.iter().map(|part| part.name.as_str()).collect();
                known.retain(|name| !name.is_empty());
                known.dedup();
                let known = if known.is_empty() { "none with a name".to_owned() } else { known.join(", ") };
                return Err(format!("without: there is no part {name}; there are {known}"));
            }
            all.parts.retain(|part| part.name != *name);
        }
        all.materials.extend(self.materials);
        all.joints.extend(self.joints);
        all.parts.extend(self.parts);
        all.clips.extend(self.clips);
        all.layers.extend(self.layers);
        Ok(all)
    }

    pub fn build(
        &self,
        name: &str,
        material: impl Fn(&str) -> Result<Arc<Material>, String>,
        model: impl Fn(&str) -> Result<Arc<Model>, String>,
    ) -> Result<Model, String> {
        let skeleton = self.skeleton()?;
        let rest = skeleton.global(&skeleton.rest_pose());
        let joint = |wanted: &str| {
            skeleton.find(wanted).ok_or_else(|| {
                let known: Vec<&str> = skeleton.joints.iter().map(|j| j.name.as_str()).collect();
                format!("there is no joint {wanted}; there are {}", known.join(", "))
            })
        };

        let mut materials: Vec<Arc<Material>> = Vec::new();
        let mut sections: Vec<Geometry> = Vec::new();
        for (index, part) in self.parts.iter().enumerate() {
            let context = |e: String| format!("part {}: {e}", index + 1);
            let look = |name: &str| match self.materials.get(name) {
                Some(file) => material(file).map_err(context),
                None if name.is_empty() => Ok(Material::plain()),
                None if name.ends_with(".ron") => material(name).map_err(context),
                None => {
                    let known: Vec<&str> = self.materials.keys().map(String::as_str).collect();
                    let known = if known.is_empty() { "none at all".to_owned() } else { known.join(", ") };
                    Err(context(format!("there is no material {name}; there are {known}")))
                }
            };
            // Most shapes leave their material to the part.
            let pieces: Vec<(Geometry, Arc<Material>)> = match &part.shape {
                Shape::Model(file) => pieces_of(&model(file).map_err(context)?.mesh),
                Shape::Tree(tree) => {
                    let (wood, leaves) = (look(&part.material)?, look(&tree.foliage)?);
                    let grown = tree.grow().map_err(context)?;
                    vec![(grown.trunk, wood.clone()), (grown.branches, wood), (grown.leaves, leaves)]
                }
                shape => vec![(shape.geometry().map_err(context)?, look(&part.material)?)],
            };
            let tint = part.color.as_ref().map(ColorText::to_vec3).transpose().map_err(context)?;
            for (mut piece, look) in pieces {
                if let Some(tint) = tint {
                    piece = piece.painted(tint);
                }
                for modifier in &part.modifiers {
                    piece = modifier.applied(&piece)?;
                }
                // Shape keys ride the piece into the mesh, one delta per vertex.
                for (name, deltas) in &part.morphs {
                    let deltas: Vec<Vec3> = deltas.iter().map(|d| Vec3::from(*d)).collect();
                    if deltas.len() != piece.points.len() {
                        return Err(context(format!(
                            "the {name} morph has {} deltas but the shape builds {} vertices",
                            deltas.len(),
                            piece.points.len()
                        )));
                    }
                    piece.morphs.push((name.clone(), deltas));
                }
                let turn = Rotator::new(part.turn.0, part.turn.1, part.turn.2);
                let placed = Transform::new(part.at.into(), turn, part.scale.into());
                let mut whole = Geometry::default();
                for copy in part.copies.transforms() {
                    whole.append(piece.clone().transformed(&placed.then(&copy)));
                }
                let material = materials.iter().position(|m| m.id == look.id).unwrap_or_else(|| {
                    materials.push(look.clone());
                    materials.len() - 1
                });
                let passable = part.passable || piece.passable;
                let relief = part.relief;
                let is_same = |s: &Geometry| (s.material, s.passable, s.relief) == (material, passable, relief);
                let slot = sections.iter().position(is_same).unwrap_or_else(|| {
                    sections.push(Geometry { material, passable, relief, ..Default::default() });
                    sections.len() - 1
                });
                for mirrored in [false, true] {
                    if mirrored && !part.mirror {
                        continue;
                    }
                    let name = |joint: &str| if mirrored { other_side(joint) } else { joint.to_owned() };
                    let mut own = if mirrored {
                        whole.clone().transformed(&Transform::IDENTITY.with_scale(vec3(1.0, -1.0, 1.0)))
                    } else {
                        whole.clone()
                    };
                    let follows = part.joint.as_deref().or(part.bend.first().map(String::as_str));
                    let mut follow = 0;
                    if let Some(joint_name) = follows {
                        follow = joint(&name(joint_name)).map_err(context)?;
                        let (scale, rotation, translation) = rest[follow].to_scale_rotation_translation();
                        own = own.transformed(&Transform { translation, rotation, scale });
                    }
                    if !skeleton.joints.is_empty() {
                        own.skin = if part.bend.len() > 1 {
                            let chain = part
                                .bend
                                .iter()
                                .map(|j| joint(&name(j)))
                                .collect::<Result<Vec<usize>, _>>()
                                .map_err(context)?;
                            let line: Vec<Vec3> = chain.iter().map(|j| rest[*j].w_axis.truncate()).collect();
                            let bones = line.windows(2).map(|ends| ends[0].distance(ends[1]));
                            own.refine((bones.fold(f32::INFINITY, f32::min) / 6.0).max(1.0));
                            own.points.iter().map(|p| bend_weights(p.position, &chain, &line)).collect()
                        } else {
                            let skin = Skin { joints: [follow as u16, 0, 0, 0], weights: [1.0, 0.0, 0.0, 0.0] };
                            vec![skin; own.points.len()]
                        };
                    }
                    sections[slot].append(own);
                }
            }
        }
        if sections.iter().all(|s| s.indices.is_empty()) {
            return Err("a model needs parts".to_owned());
        }
        for section in &sections {
            if let Some(step) = section.relief {
                relief::check(section, &materials[section.material], step)?;
            }
        }
        let clips = self
            .clips
            .iter()
            .map(|(name, clip)| clip.build(name, &skeleton).map(Arc::new))
            .collect::<Result<Vec<_>, _>>()?;
        let layers = self
            .layers
            .iter()
            .map(|layer| layer.build(&skeleton))
            .collect::<Result<Vec<_>, _>>()?;
        let skeleton = (!skeleton.joints.is_empty()).then(|| Arc::new(skeleton));
        Ok(Model { mesh: Arc::new(Mesh::build(name, sections, materials, skeleton)), clips, layers })
    }

    /// The skeleton the clips and parts are posed against, without building
    /// the mesh — what a checking tool needs.
    pub fn skeleton(&self) -> Result<Skeleton, String> {
        let mut joints: Vec<(String, Option<usize>, Transform)> = Vec::new();
        for text in &self.joints {
            for mirrored in [false, true] {
                if mirrored && !text.mirror {
                    continue;
                }
                let find = |name: &str| joints.iter().position(|(known, ..)| known.eq_ignore_ascii_case(name));
                let name = if mirrored { other_side(&text.name) } else { text.name.clone() };
                if find(&name).is_some() {
                    return Err(format!("there are two joints with the name {name}"));
                }
                let parent = match &text.parent {
                    None => None,
                    Some(parent) => Some(
                        mirrored
                            .then(|| find(&other_side(parent)))
                            .flatten()
                            .or_else(|| find(parent))
                            .ok_or_else(|| format!("joint {name}: its parent {parent} must come before it"))?,
                    ),
                };
                let side = if mirrored { -1.0 } else { 1.0 };
                let at = vec3(text.at.0, text.at.1 * side, text.at.2);
                let turn = Rotator::new(text.turn.0, text.turn.1 * side, text.turn.2 * side);
                joints.push((name, parent, Transform::new(at, turn, Vec3::ONE)));
            }
        }
        Ok(Skeleton::new(joints))
    }
}

/// `left_arm` becomes `right_arm` and the other way round.
pub(crate) fn other_side(name: &str) -> String {
    for (a, b) in [("left", "right"), ("right", "left"), ("Left", "Right"), ("Right", "Left")] {
        if name.contains(a) {
            return name.replace(a, b);
        }
    }
    name.to_owned()
}

/// Shares a point between the two nearest joints of a chain.
fn bend_weights(p: Vec3, chain: &[usize], line: &[Vec3]) -> Skin {
    let mut best = (f32::INFINITY, 0, 0.0);
    for (i, ends) in line.windows(2).enumerate() {
        let along = ends[1] - ends[0];
        let t = (p - ends[0]).dot(along) / along.length_squared().max(1e-6);
        let distance = p.distance_squared(ends[0] + along * t.clamp(0.0, 1.0));
        if distance < best.0 - 1e-3 {
            best = (distance, i, t);
        }
    }
    let (_, segment, t) = best;
    let smooth = |x: f32| x * x * (3.0 - 2.0 * x);
    // Right at a joint both sides count the same.
    let (other, weight) = if t > 0.5 {
        (segment + 1, 0.5 * smooth((t.min(1.0) - 0.5) * 2.0) + (t - 1.0).clamp(0.0, 0.5))
    } else if segment > 0 {
        (segment - 1, 0.5 * smooth((0.5 - t.max(0.0)) * 2.0))
    } else {
        (segment, 0.0)
    };
    Skin {
        joints: [chain[segment] as u16, chain[other] as u16, 0, 0],
        weights: [1.0 - weight.min(1.0), weight.min(1.0), 0.0, 0.0],
    }
}

/// Takes a finished mesh apart again, one piece per material.
fn pieces_of(mesh: &Mesh) -> Vec<(Geometry, Arc<Material>)> {
    mesh.sections
        .iter()
        .map(|section| {
            let range = section.first_index as usize..(section.first_index + section.index_count) as usize;
            let mut piece = Geometry { passable: section.passable, ..Default::default() };
            let mut moved = std::collections::HashMap::new();
            for &i in &mesh.indices[range] {
                let index = *moved.entry(i).or_insert_with(|| {
                    let v = &mesh.vertices[i as usize];
                    piece.points.push(Point {
                        position: v.position,
                        normal: crate::mesh::unpack_unit(v.normal),
                        uv: v.uv,
                        color: ferrum_core::Vec4::from_array(v.color.to_le_bytes().map(|c| f32::from(c) / 255.0)),
                        ..Default::default()
                    });
                    piece.points.len() as u32 - 1
                });
                piece.indices.push(index);
            }
            (piece, mesh.materials.get(section.material).cloned().unwrap_or_else(Material::plain))
        })
        .collect()
}

impl Copies {
    fn transforms(self) -> Vec<Transform> {
        match self {
            Self::One => vec![Transform::IDENTITY],
            Self::Row { count, step } => (0..count).map(|i| Transform::at(Vec3::from(step) * i as f32)).collect(),
            Self::Ring { count } => (0..count)
                .map(|i| Transform::IDENTITY.with_rotation(Rotator::from_yaw(360.0 * i as f32 / count as f32)))
                .collect(),
            Self::Scatter { count, size, scale, seed } => (0..count as i32)
                .map(|i| {
                    let random = |k: i32| unit(hash(i, k, seed));
                    let at = (vec2(random(0), random(1)) - 0.5) * Vec2::from(size);
                    Transform::new(at.extend(0.0), Rotator::from_yaw(random(2) * 360.0), Vec3::ONE)
                        .with_scale(Vec3::splat(scale.0 + (scale.1 - scale.0) * random(3)))
                })
                .collect(),
        }
    }
}

impl Shape {
    pub fn geometry(&self) -> Result<Geometry, String> {
        let mut out = Geometry::default();
        let positive = |what: &str, value: f32| {
            if value > 0.0 { Ok(()) } else { Err(format!("{what} must be above 0, not {value}")) }
        };
        match self {
            Shape::Box { size, bevel } => {
                let size = Vec3::from(*size);
                positive("size", size.min_element())?;
                rounded_box(&mut out, size * 0.5, bevel.clamp(0.0, size.min_element() * 0.499));
            }
            Shape::Ball { size } => {
                let radius = Vec3::from(*size) * 0.5;
                positive("size", radius.min_element())?;
                let around = (radius.max_element() * 0.06).round().max(1.0);
                out.surface(64, 32, |p| {
                    let n = on_sphere(p.x, p.y * TAU / 2.0);
                    (n * radius, n / radius)
                });
                out.points.iter_mut().for_each(|p| p.uv *= vec2(around, around * 0.5));
            }
            Shape::Cylinder { radius, height, top_radius, bevel, sides } => {
                positive("height", *height)?;
                let (r, top, h) = (*radius, top_radius.unwrap_or(*radius), height * 0.5);
                positive("radius", r.max(top))?;
                let bevel = bevel.clamp(0.0, (h * 0.99).min(r.max(top) * 0.99));
                let mut profile = vec![vec2(0.0, h)];
                for (corner, from) in [(vec2(top, h), 0.0), (vec2(r, -h), 0.25)] {
                    let round = bevel.min(corner.x * 0.99);
                    if round <= 0.0 {
                        profile.push(corner);
                        continue;
                    }
                    let center = corner - vec2(round, corner.y.signum() * round);
                    for i in 0..=4 {
                        let (sin, cos) = ((from + i as f32 / 16.0) * TAU).sin_cos();
                        profile.push(center + vec2(sin, cos) * round);
                    }
                }
                profile.push(vec2(0.0, -h));
                lathe(&mut out, &profile, *sides);
            }
            Shape::Capsule { radius, height, sides } => {
                positive("radius", *radius)?;
                let straight = (height * 0.5 - radius).max(0.0);
                let mut profile = Vec::new();
                for side in [1.0, -1.0] {
                    for i in 0..=8 {
                        let angle = if side > 0.0 { i as f32 / 32.0 } else { 0.25 + i as f32 / 32.0 };
                        let (sin, cos) = (angle * TAU).sin_cos();
                        profile.push(vec2(sin * radius, cos * radius + straight * side));
                    }
                }
                lathe(&mut out, &profile, *sides);
            }
            Shape::Ring { radius, thickness, sides } => {
                positive("thickness", *thickness)?;
                let r = thickness * 0.5;
                let repeat = vec2((radius * TAU / 100.0).round().max(1.0), (r * TAU / 100.0).round().max(1.0) * 0.5);
                out.surface(*sides, 16, |p| {
                    let out = on_sphere(p.x, TAU / 4.0);
                    let (sin, cos) = (p.y * TAU).sin_cos();
                    let normal = out * cos + Vec3::Z * sin;
                    (out * *radius + normal * r, normal)
                });
                out.points.iter_mut().for_each(|p| p.uv *= repeat);
            }
            Shape::Lathe { profile, sides } => {
                if profile.len() < 2 {
                    return Err("a profile needs two points or more".to_owned());
                }
                let mut profile: Vec<Vec2> = profile.iter().map(|p| Vec2::from(*p)).collect();
                // Listed from top to bottom the surface faces outwards.
                let turned: f32 = profile.windows(2).map(|w| (w[0].x + w[1].x) * (w[0].y - w[1].y)).sum();
                if turned < 0.0 {
                    profile.reverse();
                }
                lathe(&mut out, &profile, *sides);
            }
            Shape::Tube { path, radius, end_radius, sides } => {
                if path.len() < 2 {
                    return Err("a path needs two points or more".to_owned());
                }
                positive("radius", *radius)?;
                let path: Vec<Vec3> = path.iter().map(|p| Vec3::from(*p)).collect();
                tube(&mut out, &path, *radius, end_radius.unwrap_or(*radius), *sides);
            }
            Shape::Extrude { outline, height, bevel } => {
                if outline.len() < 3 {
                    return Err("an outline needs three points or more".to_owned());
                }
                positive("height", *height)?;
                let outline: Vec<Vec2> = outline.iter().map(|p| Vec2::from(*p)).collect();
                extrude(&mut out, outline, *height, bevel.min(height * 0.49))?;
            }
            Shape::Sheet { size, bend } => {
                let steps = if *bend == 0.0 { 1 } else { 12 };
                let angle = bend.to_radians();
                out.surface(steps, 1, |p| {
                    let x = (p.x - 0.5) * size.0;
                    let y = (p.y - 0.5) * size.1;
                    if angle.abs() < 1e-3 {
                        return (vec3(x, y, 0.0), Vec3::Z);
                    }
                    let radius = size.0 / angle;
                    let (sin, cos) = (x / radius).sin_cos();
                    (vec3(sin * radius, y, (cos - 1.0) * radius), vec3(sin, 0.0, cos))
                });
            }
            Shape::Rock { size, roughness, seed, detail } => {
                let radius = Vec3::from(*size) * 0.5;
                positive("size", radius.min_element())?;
                rock(&mut out, radius, *roughness, *seed, (*detail).clamp(4, 1500));
            }
            Shape::Grass(grass) => out = grass.grow()?,
            Shape::Tree(_) => return Err("leaves of a tree need a material of their own".to_owned()),
            Shape::Model(_) => return Err("a model inside a model needs its file".to_owned()),
        }
        out.make_pictures_readable();
        Ok(out)
    }
}

/// Texture coordinates count metres, so that patterns have the same size everywhere.
const METRE: f32 = 100.0;

fn rounded_box(out: &mut Geometry, half: Vec3, bevel: f32) {
    let steps = if bevel > 0.0 { 3 } else { 0 };
    let inner = half - bevel;
    // Lines of the grid along one axis: denser where the edge is round.
    let lines = |half: f32| -> Vec<f32> {
        let mut lines = Vec::new();
        for i in 0..=steps {
            let angle = std::f32::consts::FRAC_PI_4 * (1.0 - i as f32 / steps.max(1) as f32);
            lines.push(-(half - bevel) - bevel * angle.tan() * f32::from(steps > 0));
        }
        let mirrored: Vec<f32> = lines.iter().rev().map(|x| -x).collect();
        lines.extend(mirrored);
        lines
    };
    for axis in 0..3 {
        let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
        let (across, up) = (lines(half[a]), lines(half[b]));
        for side in [-1.0, 1.0] {
            let first = out.points.len() as u32;
            for y in &up {
                for x in &across {
                    let mut p = Vec3::ZERO;
                    (p[axis], p[a], p[b]) = (half[axis] * side, *x, *y);
                    let core = p.clamp(-inner, inner);
                    let normal = if bevel > 0.0 { (p - core).normalize() } else { Vec3::AXES[axis] * side };
                    let position = if bevel > 0.0 { core + normal * bevel } else { p };
                    // Upright on walls.
                    let uv = match axis {
                        0 => vec2(p.y * side, -p.z),
                        1 => vec2(-p.x * side, -p.z),
                        _ => vec2(p.y, -p.x * side),
                    };
                    out.points.push(Point { position, normal, uv: uv / METRE, ..Default::default() });
                }
            }
            let columns = across.len() as u32;
            for y in 0..up.len() as u32 - 1 {
                for x in 0..columns - 1 {
                    let i = first + y * columns + x;
                    out.triangle(i, i + 1, i + columns + 1);
                    out.triangle(i, i + columns + 1, i + columns);
                }
            }
        }
    }
}

/// Edges sharper than this stay sharp.
const CREASE: f32 = 0.77; // cosine of 40 degrees

/// Normals at both ends of every piece of a line, rounded where it bends gently.
fn smooth_normals(line: &[Vec2], closed: bool) -> Vec<[Vec2; 2]> {
    let count = if closed { line.len() } else { line.len() - 1 };
    let flat = |i: usize| {
        let along = line[(i + 1) % line.len()] - line[i];
        vec2(-along.y, along.x).normalize_or_zero()
    };
    let shared = |i: usize, other: Option<usize>| match other.map(flat) {
        Some(n) if n.dot(flat(i)) > CREASE => (n + flat(i)).normalize(),
        _ => flat(i),
    };
    (0..count)
        .map(|i| {
            let before = if i > 0 { Some(i - 1) } else { closed.then_some(count - 1) };
            let after = if i + 1 < count { Some(i + 1) } else { closed.then_some(0) };
            [shared(i, before), shared(i, after)]
        })
        .collect()
}

/// Turns a line of radius and height around the vertical axis, top first.
fn lathe(out: &mut Geometry, profile: &[Vec2], sides: u32) {
    let normals = smooth_normals(profile, false);
    let widest = profile.iter().map(|p| p.x).fold(0.0, f32::max);
    let around = (widest * TAU / METRE).round().max(1.0);
    let mut down = 0.0;
    for (ends, normals) in profile.windows(2).zip(normals) {
        let length = ends[0].distance(ends[1]);
        let start = out.points.len();
        out.surface(sides.max(3), 1, |p| {
            let i = usize::from(p.y > 0.5);
            let outwards = on_sphere(p.x, TAU / 4.0);
            let at = outwards * ends[i].x + Vec3::Z * ends[i].y;
            (at, outwards * normals[i].x + Vec3::Z * normals[i].y)
        });
        let flat = (ends[0].y - ends[1].y).abs() < length * 0.3;
        for point in &mut out.points[start..] {
            // Lids are mapped from above, walls around.
            point.uv = if flat {
                point.position.truncate() / METRE
            } else {
                vec2(point.uv.x * around, (down + point.uv.y * length) / METRE)
            };
        }
        down += length;
    }
}

/// A smooth curve through all points (centripetal enough for hoses).
pub(crate) fn smooth_path(path: &[Vec3]) -> Vec<Vec3> {
    if path.len() == 2 {
        return path.to_vec();
    }
    let at = |i: i32| path[i.clamp(0, path.len() as i32 - 1) as usize];
    let mut out = Vec::new();
    for i in 0..path.len() as i32 - 1 {
        let (a, b, c, d) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        for step in 0..8 {
            let t = step as f32 / 8.0;
            let (t2, t3) = (t * t, t * t * t);
            out.push(
                (b * 2.0 + (c - a) * t + (a * 2.0 - b * 5.0 + c * 4.0 - d) * t2 + (b * 3.0 - a - c * 3.0 + d) * t3)
                    * 0.5,
            );
        }
    }
    out.push(path[path.len() - 1]);
    out
}

fn tube(out: &mut Geometry, path: &[Vec3], radius: f32, end_radius: f32, sides: u32) {
    let path = smooth_path(path);
    let count = path.len();
    let direction = |i: usize| (path[(i + 1).min(count - 1)] - path[i.saturating_sub(1)]).normalize_or(Vec3::Z);
    // The frame turns with the path without twisting around it.
    let mut side = direction(0).any_orthonormal_vector();
    let mut frames = Vec::with_capacity(count);
    for i in 0..count {
        let along = direction(i);
        side = (side - along * side.dot(along)).normalize_or(along.any_orthonormal_vector());
        frames.push((side, along.cross(side)));
    }
    let sides = sides.max(3);
    let around = (radius * TAU / METRE).round().max(1.0) * 0.5;
    let first = out.points.len() as u32;
    let mut length = 0.0;
    for i in 0..count {
        if i > 0 {
            length += path[i].distance(path[i - 1]);
        }
        let r = radius + (end_radius - radius) * i as f32 / (count - 1) as f32;
        for k in 0..=sides {
            let (sin, cos) = (k as f32 / sides as f32 * TAU).sin_cos();
            let normal = frames[i].0 * cos + frames[i].1 * sin;
            let uv = vec2(k as f32 / sides as f32 * around, length / METRE);
            out.points.push(Point { position: path[i] + normal * r, normal, uv, ..Default::default() });
        }
    }
    let columns = sides + 1;
    for i in 0..count as u32 - 1 {
        for k in 0..sides {
            let a = first + i * columns + k;
            out.triangle(a, a + 1, a + columns + 1);
            out.triangle(a, a + columns + 1, a + columns);
        }
    }
    for (i, normal, r) in [(0, -direction(0), radius), (count - 1, direction(count - 1), end_radius)] {
        let center = out.points.len() as u32;
        out.points.push(Point { position: path[i], normal, ..Default::default() });
        for k in 0..=sides {
            let (sin, cos) = (k as f32 / sides as f32 * TAU).sin_cos();
            let offset = (frames[i].0 * cos + frames[i].1 * sin) * r;
            out.points.push(Point {
                position: path[i] + offset,
                normal,
                uv: vec2(cos, sin) * r / METRE,
                ..Default::default()
            });
        }
        for k in 0..sides {
            out.triangle(center, center + 1 + k, center + 2 + k);
        }
    }
}

fn extrude(out: &mut Geometry, mut outline: Vec<Vec2>, height: f32, bevel: f32) -> Result<(), String> {
    if crosses_itself(&outline) {
        return Err("the outline crosses itself".to_owned());
    }
    let area = |line: &[Vec2]| -> f32 { (0..line.len()).map(|i| line[i].perp_dot(line[(i + 1) % line.len()])).sum() };
    // Clockwise, so that normals of the edges point outwards.
    if area(&outline) > 0.0 {
        outline.reverse();
    }
    let normals = smooth_normals(&outline, true);
    let count = outline.len();
    let inset: Vec<Vec2> = (0..count)
        .map(|i| {
            let flat = |i: usize| {
                let along = outline[(i + 1) % count] - outline[i];
                vec2(-along.y, along.x).normalize_or_zero()
            };
            let (a, b) = (flat((i + count - 1) % count), flat(i));
            let middle = (a + b).normalize_or(b);
            outline[i] - middle * bevel / middle.dot(b).max(0.35)
        })
        .collect();
    let h = height * 0.5;
    let mut along = 0.0;
    for i in 0..count {
        let next = (i + 1) % count;
        let length = outline[i].distance(outline[next]);
        // From the upper lid over both rounded edges to the lower one.
        let rows: Vec<(f32, f32)> = if bevel > 0.0 {
            let arc = (0..=4).map(|k| (k as f32 / 16.0 * TAU).sin_cos());
            let upper = arc.clone().map(|(sin, cos)| (1.0 - sin, h - bevel + bevel * cos));
            let lower = arc.map(|(sin, cos)| (1.0 - cos, -h + bevel - bevel * sin));
            upper.chain(lower).collect()
        } else {
            vec![(0.0, h), (0.0, -h)]
        };
        let first = out.points.len() as u32;
        for (inwards, z) in &rows {
            for (k, end) in [i, next].into_iter().enumerate() {
                let at = outline[end].lerp(inset[end], *inwards);
                let up = if bevel > 0.0 { ((z.abs() - (h - bevel)) / bevel).clamp(0.0, 1.0) * z.signum() } else { 0.0 };
                let flat = (1.0 - up * up).max(0.0).sqrt();
                out.points.push(Point {
                    position: at.extend(*z),
                    normal: (normals[i][k] * flat).extend(up),
                    uv: vec2(along + k as f32 * length, h - z) / METRE,
                    ..Default::default()
                });
            }
        }
        for row in 0..rows.len() as u32 - 1 {
            let a = first + row * 2;
            out.triangle(a, a + 1, a + 3);
            out.triangle(a, a + 3, a + 2);
        }
        along += length;
    }
    let triangles = fill(&inset).ok_or("the outline is too narrow for its bevel")?;
    for side in [1.0, -1.0] {
        let first = out.points.len() as u32;
        out.points.extend(inset.iter().map(|p| Point {
            position: p.extend(h * side),
            normal: Vec3::Z * side,
            uv: vec2(p.y, -p.x) / METRE,
            ..Default::default()
        }));
        triangles.iter().for_each(|t| out.triangle(first + t[0], first + t[1], first + t[2]));
    }
    Ok(())
}

fn crosses_itself(outline: &[Vec2]) -> bool {
    let n = outline.len();
    let edge = |i: usize| (outline[i], outline[(i + 1) % n]);
    let side = |a: Vec2, b: Vec2, p: Vec2| (b - a).perp_dot(p - a);
    (0..n).any(|i| {
        // Neighbouring edges share a corner and cannot cross.
        (i + 2..n).filter(|j| (j + 1) % n != i).any(|j| {
            let ((a, b), (c, d)) = (edge(i), edge(j));
            side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0
        })
    })
}

/// Cuts a clockwise outline into triangles, one corner after the other.
fn fill(outline: &[Vec2]) -> Option<Vec<[u32; 3]>> {
    let mut left: Vec<u32> = (0..outline.len() as u32).collect();
    let mut triangles = Vec::new();
    let at = |i: u32| outline[i as usize];
    while left.len() > 3 {
        let n = left.len();
        let ear = (0..n).find(|&i| {
            let [a, b, c] = [left[(i + n - 1) % n], left[i], left[(i + 1) % n]];
            let (p, q, r) = (at(a), at(b), at(c));
            let inside = |x: Vec2| {
                (q - p).perp_dot(x - p) < 0.0 && (r - q).perp_dot(x - q) < 0.0 && (p - r).perp_dot(x - r) < 0.0
            };
            (q - p).perp_dot(r - q) < -1e-9 && !left.iter().any(|&o| o != a && o != b && o != c && inside(at(o)))
        });
        match ear {
            Some(i) => {
                triangles.push([left[(i + n - 1) % n], left[i], left[(i + 1) % n]]);
                left.remove(i);
            }
            None => {
                // Corners in a straight line add nothing.
                let i = (0..n).find(|&i| {
                    let [p, q, r] = [at(left[(i + n - 1) % n]), at(left[i]), at(left[(i + 1) % n])];
                    (q - p).perp_dot(r - q).abs() <= 1e-9
                })?;
                left.remove(i);
            }
        }
    }
    triangles.push([left[0], left[1], left[2]]);
    Some(triangles)
}

/// Smooth random blobs in space, from -1 to 1.
pub fn noise3(p: Vec3, seed: u32) -> f32 {
    let cell = p.floor();
    let f = p - cell;
    let ease = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let corner = |dx: i32, dy: i32, dz: i32| {
        let z = (cell.z as i32 + dz) as u32;
        let h = hash(cell.x as i32 + dx, cell.y as i32 + dy, seed ^ z.wrapping_mul(0x27D4_EB2F));
        let direction = on_sphere(unit(h), (1.0 - 2.0 * unit(h.wrapping_mul(0x9E37_79B1))).acos());
        direction.dot(f - vec3(dx as f32, dy as f32, dz as f32))
    };
    let mut layers = [0.0; 2];
    for (dz, layer) in layers.iter_mut().enumerate() {
        let dz = dz as i32;
        let near = corner(0, 0, dz) + (corner(1, 0, dz) - corner(0, 0, dz)) * ease.x;
        let far = corner(0, 1, dz) + (corner(1, 1, dz) - corner(0, 1, dz)) * ease.x;
        *layer = near + (far - near) * ease.y;
    }
    ((layers[0] + (layers[1] - layers[0]) * ease.z) * 1.6).clamp(-1.0, 1.0)
}

fn rock(out: &mut Geometry, radius: Vec3, roughness: f32, seed: u32, detail: u32) {
    // A few flat cuts make it look broken, noise makes it look weathered.
    let cuts: Vec<(Vec3, f32)> = (0..14)
        .map(|i| {
            let h = hash(i, 91, seed);
            let direction = on_sphere(unit(h), (1.0 - 2.0 * unit(h.wrapping_mul(0x9E37_79B1))).acos());
            (direction, 0.72 + 0.25 * unit(h.wrapping_mul(0x85EB_CA77)))
        })
        .collect();
    let place = |n: Vec3| {
        let mut r = 1.0_f32;
        for (direction, distance) in &cuts {
            let facing = n.dot(*direction);
            if facing > 0.05 {
                r = r.min(distance / facing);
            }
        }
        let mut noise = 0.0;
        let (mut size, mut weight) = (1.7, 1.0);
        for octave in 0..7 {
            noise += noise3(n * size + octave as f32 * 7.3, seed.wrapping_add(octave)) * weight;
            size *= 2.1;
            weight *= 0.48;
        }
        n * (r * (1.0 + noise * roughness * 0.35)) * radius
    };
    // Six sides of a cube, blown up, have no poles.
    for axis in 0..3 {
        for side in [-1.0, 1.0] {
            let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
            let first = out.points.len() as u32;
            out.points.par_extend((0..(detail + 1) * (detail + 1)).into_par_iter().map(|i| {
                // Even angles give even squares.
                let bend = |i: u32| ((i as f32 / detail as f32 - 0.5) * TAU / 4.0).tan();
                let mut p = Vec3::ZERO;
                (p[axis], p[a], p[b]) = (side, bend(i % (detail + 1)) * side, bend(i / (detail + 1)));
                let position = place(p.normalize());
                let uv = vec2(position[a], position[b]) / METRE;
                Point { position, normal: Vec3::ZERO, uv, ..Default::default() }
            }));
            for y in 0..detail {
                for x in 0..detail {
                    let i = first + y * (detail + 1) + x;
                    let j = i + detail + 1;
                    out.indices.extend([i, i + 1, j + 1, i, j + 1, j]);
                }
            }
        }
    }
    // Normals follow from neighbours at the same place, also across the sides.
    let step = 0.6 / detail as f32;
    out.points.par_iter_mut().for_each(|point| {
        let n = (point.position / radius).normalize();
        let along = n.any_orthonormal_vector();
        let across = n.cross(along);
        let at = |v: Vec3| place((n + v * step).normalize());
        let normal = (at(along) - at(-along)).cross(at(across) - at(-across));
        point.normal = if normal.dot(n) < 0.0 { -normal } else { normal }.normalize_or(n);
    });
}

/// The rotation that takes the vertical axis to a direction.
pub fn upright_to(direction: Vec3) -> Quat {
    Quat::from_rotation_arc(Vec3::Z, direction.normalize_or(Vec3::Z))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{gltf_export, gltf_import};

    fn build(text: &str) -> Result<Model, String> {
        let text: ModelText = crate::library::from_ron(text)?;
        text.build("test", |file| Err(format!("no {file} here")), |file| Err(format!("no {file} here")))
    }

    /// Only right if a mesh is closed and all its triangles face outwards.
    fn volume(mesh: &Mesh) -> f32 {
        let corner = |i: &u32| mesh.vertices[*i as usize].position;
        mesh.indices.chunks(3).map(|t| corner(&t[0]).dot(corner(&t[1]).cross(corner(&t[2]))) / 6.0).sum()
    }

    fn shape(text: &str) -> Geometry {
        crate::library::from_ron::<Shape>(text).unwrap().geometry().unwrap()
    }

    #[test]
    fn a_morph_written_in_text_bends_the_mesh() {
        // The box's vertex count is discovered, not guessed: the deltas are
        // written to match whatever the shape builds.
        let n = shape("Box(size: (10, 10, 10), bevel: 0)").points.len();
        let deltas: Vec<String> = (0..n).map(|_| "(0, 0, -2)".to_owned()).collect();
        let text = format!(
            r#"(
                materials: {{}},
                joints: [(name: "root")],
                parts: [(shape: Box(size: (10, 10, 10), bevel: 0),
                         morphs: {{"squash": [{}]}})],
                clips: {{}},
            )"#,
            deltas.join(", ")
        );
        let model = build(&text).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(model.mesh.morphs.len(), 1);
        assert_eq!(model.mesh.morphs[0].name, "squash");
        assert_eq!(model.mesh.morphs[0].deltas.len(), model.mesh.vertices.len());
        let flat = model.mesh.morphed(&[0.0]);
        assert_eq!(flat.vertices.len(), model.mesh.vertices.len());
        let bent = model.mesh.morphed(&[1.0]);
        for (a, b) in model.mesh.vertices.iter().zip(&bent.vertices) {
            assert!((a.position.z - b.position.z - 2.0).abs() < 1e-3, "{} vs {}", a.position.z, b.position.z);
        }
    }

    #[test]
    fn a_morph_with_the_wrong_number_of_deltas_is_named() {
        let text = r#"(
            materials: {},
            joints: [(name: "root")],
            parts: [(shape: Box(size: (10, 10, 10), bevel: 0),
                     morphs: {"squash": [(0, 0, -2)]})],
            clips: {},
        )"#;
        let err = match build(text) {
            Ok(_) => panic!("a one-delta morph on a box should not build"),
            Err(e) => e,
        };
        assert!(err.contains("squash"), "{err}");
        assert!(err.contains("deltas"), "{err}");
        assert!(err.contains("vertices"), "{err}");
    }

    #[test]
    fn a_morphed_mesh_gets_a_fresh_id() {
        let n = shape("Box(size: (10, 10, 10), bevel: 0)").points.len();
        let deltas: Vec<String> = (0..n).map(|_| "(0, 0, -2)".to_owned()).collect();
        let text = format!(
            r#"(
                materials: {{}},
                joints: [(name: "root")],
                parts: [(shape: Box(size: (10, 10, 10), bevel: 0),
                         morphs: {{"squash": [{}]}})],
                clips: {{}},
            )"#,
            deltas.join(", ")
        );
        let model = build(&text).unwrap_or_else(|e| panic!("{e}"));
        let base = &model.mesh;
        let first = base.morphed(&[0.5]);
        let second = base.morphed(&[1.0]);
        // The GPU cache keys meshes by id: a snapshot that shares the base's
        // id would be served from the base's stale upload.
        assert_ne!(first.id, base.id);
        assert_ne!(second.id, first.id);
        // The sculpt path publishes in place and keeps the id.
        let published = base.with_vertices(base.vertices.clone());
        assert_eq!(published.id, base.id);
    }

    #[test]
    fn taper_narrows_the_top() {
        let g = shape("Cylinder(radius: 5, height: 10)");
        let t = Modifier::Taper { toward: 0.0 }.applied(&g).unwrap();
        let (_, hi) = height_of(&t);
        let top = t
            .points
            .iter()
            .filter(|p| p.position.z > hi - 0.1)
            .map(|p| p.position.x.hypot(p.position.y))
            .fold(0.0, f32::max);
        assert!(top < 0.5, "top radius {top}");
    }

    #[test]
    fn twist_turns_the_top_ring() {
        let g = shape("Cylinder(radius: 5, height: 10, sides: 3)");
        let tw = Modifier::Twist { angle: 45.0 }.applied(&g).unwrap();
        let ring = |g: &Geometry| {
            let (_, hi) = height_of(g);
            g.points
                .iter()
                .filter(|p| p.position.z > hi - 0.1)
                .map(|p| p.position.y.abs())
                .fold(0.0, f32::max)
        };
        assert!((ring(&tw) - ring(&g)).abs() > 0.1, "ring did not turn: {} vs {}", ring(&tw), ring(&g));
    }

    #[test]
    fn bend_wraps_the_top_over() {
        let g = shape("Box(size: (5, 5, 10), bevel: 0)");
        let b = Modifier::Bend { angle: 90.0 }.applied(&g).unwrap();
        let (_, hi) = height_of(&b);
        let top_y = b
            .points
            .iter()
            .filter(|p| p.position.z > hi - 2.0)
            .map(|p| p.position.y.abs())
            .fold(0.0, f32::max);
        assert!(top_y > 4.0, "top bent over by only {top_y}");
    }

    #[test]
    fn noise_is_hashed_and_stable() {
        let g = shape("Cylinder(radius: 5, height: 10)");
        let a = Modifier::Noise { cm: 2.0, seed: 3 }.applied(&g).unwrap();
        let b = Modifier::Noise { cm: 2.0, seed: 3 }.applied(&g).unwrap();
        let c = Modifier::Noise { cm: 2.0, seed: 4 }.applied(&g).unwrap();
        assert_eq!(a.points.len(), g.points.len());
        for (p, q) in a.points.iter().zip(&b.points) {
            assert_eq!(p.position, q.position);
        }
        assert!(a.points.iter().zip(&c.points).any(|(p, q)| (p.position - q.position).length() > 1e-4));
    }

    #[test]
    fn subdivide_quadruples_every_level() {
        let g = shape("Cylinder(radius: 5, height: 10)");
        let s = Modifier::Subdivide { levels: 2 }.applied(&g).unwrap();
        assert_eq!(s.indices.len(), g.indices.len() * 16);
        assert!(s.points.len() > g.points.len());
    }

    #[test]
    fn modifiers_parse_inside_a_part() {
        let text: ModelText = crate::library::from_ron(
            "(parts: [(shape: Box(size: (4, 4, 4), bevel: 0), modifiers: [Taper(toward: 0.5), Noise(cm: 1, seed: 2)])])",
        )
        .unwrap();
        assert_eq!(text.parts[0].modifiers.len(), 2);
    }

    #[test]
    fn a_model_can_do_without_parts_of_another_one() {
        let read = |text: &str| crate::library::from_ron::<ModelText>(text).unwrap();
        let robot = r#"(parts: [
            (shape: Ball(size: (30, 30, 30))),
            (name: "hat", shape: Box(size: (20, 20, 20)), at: (0, 0, 25)),
            (name: "hat", shape: Box(size: (40, 40, 2)), at: (0, 0, 15)),
        ])"#;
        let child = |text: &str| read(text).over(read(robot));
        let bald = child(r#"(like: "x", without: ["hat"])"#).unwrap();
        assert_eq!(bald.parts.len(), 1);
        let funnel = child(r#"(like: "x", without: ["hat"], parts: [(shape: Cylinder(radius: 5, height: 9))])"#);
        assert_eq!(funnel.unwrap().parts.len(), 2);
        let error = child(r#"(like: "x", without: ["shoes"])"#).unwrap_err();
        assert_eq!(error, "without: there is no part shoes; there are hat");
    }

    #[test]
    fn plants_can_be_part_of_a_model() {
        let text = r#"(parts: [
            (shape: Tree(height: 400, twigs: 60, leaves: 100)),
            (shape: Grass(blades: 30), at: (100, 0, 0)),
            (shape: Rock(size: (20, 20, 10))),
        ])"#;
        let model = build(text).unwrap();
        assert!(model.mesh.bounds.max.z > 350.0 && model.mesh.bounds.max.x > 100.0);
        let (points, _) = model.mesh.solid();
        assert!(points.iter().all(|p| p.x < 70.0), "nobody bumps into grass");
        let error = |text: &str| build(&format!("(parts: [(shape: {text})])")).map(|_| ()).unwrap_err();
        assert!(error("Tree(hight: 4)").contains("`hight`") && error("Tree(hight: 4)").contains("`height`"));
        assert!(error("Tree(height: 0)").contains("must be above 0"));
        assert!(error("Bush(height: 4)").contains("Bush"), "{}", error("Bush(height: 4)"));
    }

    #[test]
    fn shapes_have_the_volume_they_should() {
        let pi = std::f32::consts::PI;
        for (shape, expected) in [
            ("Box(size: (10, 20, 30))", 6000.0),
            ("Box(size: (10, 20, 30), bevel: 0.5)", 5975.0),
            ("Ball(size: (20, 20, 40))", 4.0 / 3.0 * pi * 10.0 * 10.0 * 20.0),
            ("Cylinder(radius: 10, height: 30)", pi * 3000.0),
            ("Cylinder(radius: 10, height: 30, top_radius: 0)", pi * 1000.0),
            ("Cylinder(radius: 10, height: 30, bevel: 0.5)", pi * 2990.0),
            ("Capsule(radius: 10, height: 40)", pi * (100.0 * 20.0 + 4000.0 / 3.0)),
            ("Ring(radius: 30, thickness: 10)", 2.0 * pi * 30.0 * pi * 25.0),
            ("Lathe(profile: [(0, 10), (10, 10), (10, -10), (0, -10)])", pi * 2000.0),
            ("Lathe(profile: [(0, -10), (10, -10), (10, 10), (0, 10)])", pi * 2000.0),
            ("Tube(path: [(0, 0, 0), (100, 0, 0)], radius: 5, sides: 32)", pi * 2500.0),
            ("Extrude(outline: [(0, 0), (30, 0), (30, 10), (10, 10), (10, 30), (0, 30)], height: 5)", 2500.0),
        ] {
            let model = build(&format!("(parts: [(shape: {shape})])")).unwrap();
            let found = volume(&model.mesh);
            assert!((found / expected - 1.0).abs() < 0.03, "{shape}: {found} instead of {expected}");
        }
        let rock = build("(parts: [(shape: Rock(size: (100, 100, 100)))])").unwrap();
        assert!((2e5..6e5).contains(&volume(&rock.mesh)), "{}", volume(&rock.mesh));
    }

    const ROBOT: &str = r##"(
        joints: [
            (name: "body", at: (0, 0, 50)),
            (name: "left_arm", parent: "body", at: (0, -20, 10), turn: (0, 0, 30), mirror: true),
            (name: "left_hand", parent: "left_arm", at: (5, 0, -20), mirror: true),
        ],
        parts: [
            (shape: Box(size: (20, 30, 40), bevel: 2), joint: "body", color: "#ff8000"),
            (shape: Tube(path: [(0, 0, 0), (5, 0, -20)], radius: 3), bend: ["left_arm", "left_hand"], mirror: true),
            (shape: Ball(size: (4, 4, 4)), at: (30, 0, 0), joint: "body", copies: Ring(count: 3)),
        ],
        clips: {"Wave": (duration: 1, looping: true, turn: {"right_arm": [(0, (0, 0, 0)), (0.5, (0, 0, -90))]})},
    )"##;

    const LAYERED: &str = r##"(
        joints: [
            (name: "body", at: (0, 0, 50)),
            (name: "left_arm", parent: "body", at: (0, -20, 10)),
        ],
        parts: [(shape: Box(size: (10, 10, 10), bevel: 1), joint: "body")],
        clips: {"Walk": (duration: 1, looping: true)},
        layers: [(name: "Wave", weight: 1.0, joints: ["left_arm"],
                   clip: (duration: 1,
                          turn: {"left_arm": [(0, (0, 0, 90))]},
                          shift: {"left_arm": [(0, (0, 8, 0))]}))],
    )"##;

    #[test]
    fn squashing_changes_the_scale_and_keeps_the_volume() {
        let robot = build(ROBOT).unwrap();
        let plain = robot.posed_squashed("Wave", 0.3, &[], 0.0).expect("a pose");
        let squashed = robot.posed_squashed("Wave", 0.3, &[], 1.0).expect("a pose");
        let moved = (0..robot.mesh.skeleton.as_ref().unwrap().joints.len())
            .filter(|j| plain.0[*j].scale != squashed.0[*j].scale)
            .count();
        assert!(moved > 0, "a walking robot should squash somewhere");
        for j in 0..plain.0.len() {
            let before = plain.0[j].scale;
            let after = squashed.0[j].scale;
            let vol_b = before.x * before.y * before.z;
            let vol_a = after.x * after.y * after.z;
            assert!((vol_a - vol_b).abs() < 1e-4, "joint {j} volume {vol_b} -> {vol_a}");
        }
    }

    #[test]
    fn a_layer_folds_into_the_pose_at_its_weight() {
        let robot = build(LAYERED).unwrap();
        let plain = robot.posed("Walk", 0.0, &[]).expect("a pose");
        let waved = robot.posed("Walk", 0.0, &[("Wave", 1.0)]).expect("a pose");
        let half = robot.posed("Walk", 0.0, &[("Wave", 0.5)]).expect("a pose");
        // The turn one pose adds on top of another, in radians. The fixture's
        // third turn slot spins around X, so read the angle off that axis.
        let turn = |over: &crate::Pose, base: &crate::Pose| {
            let q = base.0[1].rotation.conjugate() * over.0[1].rotation;
            let mut a = 2.0 * q.x.atan2(q.w);
            if a > std::f32::consts::PI {
                a -= std::f32::consts::TAU;
            }
            if a < -std::f32::consts::PI {
                a += std::f32::consts::TAU;
            }
            a
        };
        assert!(turn(&plain, &plain).abs() < 1e-4);
        assert!((turn(&waved, &plain) + 1.5708).abs() < 1e-3, "{:?}", turn(&waved, &plain));
        assert!((turn(&half, &plain) + 0.7854).abs() < 1e-3, "{:?}", turn(&half, &plain));
        assert!(
            (waved.0[1].translation.y - plain.0[1].translation.y - 8.0).abs() < 1e-3,
            "{:?}",
            waved.0[1].translation
        );
        assert!(
            (half.0[1].translation.y - plain.0[1].translation.y - 4.0).abs() < 1e-3,
            "{:?}",
            half.0[1].translation
        );
    }

    #[test]
    fn a_layer_names_its_joints_or_stays_out() {
        let text = r##"(
            joints: [(name: "body", at: (0, 0, 50))],
            parts: [(shape: Box(size: (10, 10, 10), bevel: 1), joint: "body")],
            clips: {"Walk": (duration: 1)},
            layers: [(name: "Ghost", clip: (duration: 1, turn: {"nowhere": [(0, (0, 0, 0))]}))],
        )"##;
        let err = match build(&text) {
            Ok(_) => panic!("a layer naming a missing joint should fail"),
            Err(problem) => problem,
        };
        assert!(err.contains("nowhere"), "{err}");
    }

    #[test]
    fn mirrored_parts_are_true_mirror_images() {
        let robot = build(ROBOT).unwrap();
        let skeleton = robot.mesh.skeleton.as_ref().unwrap();
        let names: Vec<&str> = skeleton.joints.iter().map(|j| j.name.as_str()).collect();
        assert_eq!(names, ["body", "left_arm", "right_arm", "left_hand", "right_hand"]);
        let rest = skeleton.global(&skeleton.rest_pose());
        let (left, right) = (rest[3].w_axis, rest[4].w_axis);
        assert!((left.y + right.y).abs() < 1e-3 && (left.x - right.x).abs() < 1e-3 && (left.z - right.z).abs() < 1e-3);
        assert!((robot.mesh.bounds.min.y + robot.mesh.bounds.max.y).abs() < 1.0, "{:?}", robot.mesh.bounds);
        assert!(volume(&robot.mesh) > 0.0);
    }

    #[test]
    fn mistakes_in_models_point_at_the_part() {
        let error = |text: &str| build(text).err().unwrap();
        assert_eq!(error("(parts: [(shape: Box(size: (0, 1, 1)))])"), "part 1: size must be above 0, not 0");
        assert_eq!(
            error(r#"(parts: [(shape: Ball(size: (1, 1, 1)), material: "gold")])"#),
            "part 1: there is no material gold; there are none at all"
        );
        assert_eq!(
            error(r#"(joints: [(name: "a")], parts: [(shape: Ball(size: (1, 1, 1)), joint: "b")])"#),
            "part 1: there is no joint b; there are a"
        );
        assert_eq!(
            error("(parts: [(shape: Extrude(outline: [(0, 0), (9, 9), (9, 0), (0, 9)], height: 5))])"),
            "part 1: the outline crosses itself"
        );
    }

    #[test]
    fn models_survive_a_trip_through_gltf() {
        let robot = build(ROBOT).unwrap();
        let file = gltf_export::export(&robot.mesh, &robot.clips);
        let back = gltf_import::import("back", &file, None, |uri| Err(format!("{uri} is not needed"))).unwrap();
        assert!((back.mesh.bounds.min - robot.mesh.bounds.min).length() < 0.01, "{:?}", back.mesh.bounds);
        assert!((back.mesh.bounds.max - robot.mesh.bounds.max).length() < 0.01);
        assert!((volume(&back.mesh) / volume(&robot.mesh) - 1.0).abs() < 0.01, "triangles still face outwards");
        assert_eq!(back.mesh.triangle_count(), robot.mesh.triangle_count());

        // The same movement moves the same points.
        let hands = |model: &Model| {
            let skeleton = model.mesh.skeleton.as_ref().unwrap();
            let pose = model.clip("Wave").unwrap().sample(skeleton, 0.4, true);
            let global = skeleton.global(&pose);
            let skinning = skeleton.skinning(&pose);
            let lowest = (0..model.mesh.vertices.len())
                .map(|i| {
                    let (v, s) = (&model.mesh.vertices[i], &model.mesh.skin[i]);
                    let part =
                        |k: usize| skinning[usize::from(s.joints[k])].transform_point3(v.position) * s.weights[k];
                    part(0) + part(1) + part(2) + part(3)
                })
                .fold(Vec3::NEG_INFINITY, Vec3::max);
            (global[skeleton.find("right_hand").unwrap()].w_axis.truncate(), lowest)
        };
        let (a, b) = (hands(&robot), hands(&back));
        assert!(a.0.distance(b.0) < 0.1 && a.1.distance(b.1) < 0.1, "{a:?} {b:?}");
        let rest = robot.mesh.skeleton.as_ref().unwrap().rest_pose();
        let unmoved = robot.mesh.skeleton.as_ref().unwrap().global(&rest)[4].w_axis.truncate();
        assert!(a.0.distance(unmoved) > 10.0, "the arm did move");
    }

    #[test]
    fn a_single_object_can_be_taken_out_of_a_file() {
        let robot = build(ROBOT).unwrap();
        let file = gltf_export::export(&robot.mesh, &[]);
        let error = gltf_import::import("x", &file, Some("tail"), |_| Err(String::new())).err().unwrap();
        assert!(error.starts_with("there is no object tail; there are test, body, left_arm"), "{error}");
        assert!(gltf_import::import("x", &file, Some("test"), |_| Err(String::new())).is_ok());
        assert!(gltf_import::import("x", b"nonsense", None, |_| Err(String::new())).is_err());
    }
}
