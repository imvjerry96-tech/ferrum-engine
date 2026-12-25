//! Meshes that bend with a skeleton. Shaders bend every point at the moment
//! they need it, so even a crowd takes hardly any memory. Only ray tracing wants
//! to know all points of a body beforehand, which is why just the nearest ones
//! take part in it.

use std::collections::HashMap;

use ferrum_asset::AssetId;
use ferrum_core::{Mat4, Vec3, Vec4};
use wgpu::*;

use crate::{
    Gpu, MeshInstance,
    content::{Content, Uploaded, create_blas, ray_sizes},
    fields::RAY_DISTANCE,
    frame::Rows,
    passes::{Compute, GrowingBuffer, Kernel, Order, Recorder, Shared, Size, Slot, shader},
    shaders,
};

/// Triangles of bodies that rays can meet, at most. Every one of them has to be
/// sorted anew in every frame.
const MOST_TRIANGLES: u32 = 1_500_000;
/// Frames after which the shape of a body that rays do not need any more is
/// thrown away.
const PATIENCE: u32 = 120;
const POINT_SIZE: u64 = size_of::<[f32; 3]>() as u64;

pub(crate) struct Skinning {
    pass: Compute,
    pub joints: GrowingBuffer,
    /// Rows of all joints of all bodies, of the last frame and of this one.
    before: Vec<Rows>,
    rows: Vec<Rows>,
    bodies: HashMap<u64, Body>,
    /// Bent points of everything that rays can meet.
    points: Buffer,
    orders: Vec<Order>,
    frame: u32,
}

struct Body {
    mesh: AssetId,
    /// Place of the first joint among the rows of a frame.
    first_joint: u32,
    /// The last frame that had it.
    frame: u32,
    solid: Option<Solid>,
}

/// What rays can meet.
struct Solid {
    blas: Blas,
    sizes: Vec<BlasTriangleGeometrySizeDescriptor>,
    first_point: u32,
    /// The last frame in which it took part.
    frame: u32,
}

/// Where to find the joints of a body, and how much space it takes up.
pub(crate) struct Bent {
    pub first_skin: u32,
    pub first_joint: u32,
    pub previous_joint: u32,
    pub center: Vec3,
    pub radius: f32,
}

impl Skinning {
    pub fn new(device: &Device, shared: Shared<BindGroupLayout>) -> Self {
        let module = shader(device, "skinning", shaders::skinning());
        let kernel = Kernel {
            label: "skinning",
            module: &module,
            entry_point: "main",
            constants: &[],
            inputs: &[Slot::BufferOut],
            with_scene: true,
        };
        Self {
            pass: Compute::new(device, shared, kernel),
            joints: GrowingBuffer::new(device, "joints"),
            before: Vec::new(),
            rows: Vec::new(),
            bodies: HashMap::new(),
            points: Self::allocate(device, 1 << 16),
            orders: Vec::new(),
            frame: 1,
        }
    }

    fn allocate(device: &Device, size: u64) -> Buffer {
        let usage = BufferUsages::STORAGE | BufferUsages::BLAS_INPUT;
        let usage =
            if device.features().contains(Features::EXPERIMENTAL_RAY_QUERY) { usage } else { BufferUsages::STORAGE };
        device.create_buffer(&BufferDescriptor { label: Some("bent points"), size, usage, mapped_at_creation: false })
    }

    /// Call before a frame.
    pub fn begin_frame(&mut self) {
        self.frame += 1;
        std::mem::swap(&mut self.before, &mut self.rows);
        self.rows.clear();
        let (now, last) = (self.frame, self.frame - 1);
        self.bodies.retain(|_, body| body.frame == last);
        for body in self.bodies.values_mut() {
            body.solid.take_if(|solid| solid.frame + PATIENCE < now);
        }
    }

    /// Asks for a mesh to be bent. None if it cannot be.
    pub fn bend(&mut self, uploaded: &Uploaded, item: &MeshInstance) -> Option<Bent> {
        let (pose, transform) = (&item.pose, &item.transform);
        if uploaded.skin.is_empty() || pose.len() < uploaded.joints.len() {
            return None;
        }
        // Spheres around the points of every joint, moved along with it.
        let (mut min, mut max) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        for ((center, radius), matrix) in uploaded.joints.iter().zip(pose).filter(|((_, radius), _)| *radius >= 0.0) {
            let largest = matrix.x_axis.length().max(matrix.y_axis.length()).max(matrix.z_axis.length());
            let (center, radius) = (matrix.transform_point3(*center), radius * largest);
            (min, max) = (min.min(center - radius), max.max(center + radius));
        }
        let center = transform.to_matrix().transform_point3((min + max) * 0.5);
        let radius = (max - min).length() * 0.5 * transform.scale.abs().max_element();

        // Joints of the last frame come first in the buffer.
        let place = self.rows.len() as u32;
        let first_joint = self.before.len() as u32 + place;
        let rows = |m: &Mat4| -> Rows { [m.row(0), m.row(1), m.row(2)].map(Vec4::from) };
        self.rows.extend(pose.iter().map(rows));
        let old = self.bodies.remove(&item.id).filter(|body| body.mesh == item.mesh.id);
        let previous_joint = old.as_ref().map_or(first_joint, |body| body.first_joint);
        let solid = old.and_then(|body| body.solid);
        self.bodies.insert(item.id, Body { mesh: item.mesh.id, first_joint: place, frame: self.frame, solid });
        Some(Bent { first_skin: uploaded.skin.start, first_joint, previous_joint, center, radius })
    }

    /// Call when everything of a frame has been asked for.
    pub fn upload(&mut self, gpu: &Gpu) {
        if !self.rows.is_empty() {
            self.joints.write_both(&gpu.device, &gpu.queue, &self.before, &self.rows);
        }
    }

    /// Bends all points of the bodies that rays can meet. `bodies` come with
    /// their distance from the camera.
    pub fn run(
        &mut self,
        gpu: &Gpu,
        recorder: &mut Recorder,
        content: &Content,
        mut bodies: Vec<(f32, &MeshInstance)>,
    ) {
        self.orders.clear();
        bodies.retain(|(distance, item)| *distance < RAY_DISTANCE && self.bodies.contains_key(&item.id));
        bodies.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.id.cmp(&b.1.id)));
        let (mut triangles, mut points) = (0, 0);
        for (_, item) in bodies {
            let mesh = &item.mesh;
            let (Some(uploaded), Some(body)) = (content.find(mesh.id), self.bodies.get_mut(&item.id)) else { continue };
            triangles += mesh.triangle_count() as u32;
            if triangles > MOST_TRIANGLES {
                break;
            }
            let create = || {
                let blas = create_blas(&gpu.device, mesh, true)?;
                Some(Solid { blas, sizes: ray_sizes(mesh), first_point: 0, frame: 0 })
            };
            if body.solid.is_none() {
                body.solid = create();
            }
            let Some(solid) = &mut body.solid else { continue };
            (solid.first_point, solid.frame) = (points, self.frame);
            let first_joint = self.before.len() as u32 + body.first_joint;
            let (vertices, skin, count) = (&uploaded.vertices, &uploaded.skin, uploaded.ray_vertices);
            self.orders.push(Order([vertices.start, skin.start, count, first_joint, points, 0, 0, 0]));
            points += count;
        }
        if self.orders.is_empty() {
            return;
        }
        if self.points.size() < u64::from(points) * POINT_SIZE {
            self.points = Self::allocate(&gpu.device, (u64::from(points) * POINT_SIZE).next_power_of_two());
        }
        let groups = |order: &Order| Size::Groups([order.0[2].div_ceil(64), 1, 1]);
        let runs: Vec<_> = self.orders.iter().map(|order| (*order, groups(order))).collect();
        recorder.dispatch(&self.pass, &[self.points.as_entire_binding()], &runs);
    }

    /// Whether a mesh follows its joints in this frame.
    pub fn is_bent(&self, id: u64) -> bool {
        self.bodies.get(&id).is_some_and(|body| body.frame == self.frame)
    }

    /// What rays can meet of a body in this frame.
    pub fn blas(&self, id: u64) -> Option<&Blas> {
        let solid = self.bodies.get(&id)?.solid.as_ref()?;
        (solid.frame == self.frame).then_some(&solid.blas)
    }

    /// What ray tracing has to be told again because it moved.
    pub fn ray_updates<'a>(&'a self, content: &'a Content) -> impl Iterator<Item = BlasBuildEntry<'a>> {
        self.bodies.values().filter_map(|body| {
            let solid = body.solid.as_ref().filter(|solid| solid.frame == self.frame)?;
            let points = (&self.points, solid.first_point, POINT_SIZE);
            let geometry = content.ray_geometry(content.find(body.mesh)?, &solid.sizes, points);
            Some(BlasBuildEntry { blas: &solid.blas, geometry })
        })
    }
}
