//! Reads glTF 2.0, the format every modelling program can write.

use std::{collections::HashMap, sync::Arc};

use ferrum_core::{Mat4, Quat, Transform, Vec2, Vec3, Vec4, vec3};
use gltf::{
    animation::{Interpolation, util::ReadOutputs},
    mesh::Mode,
};

use crate::{
    AssetId, Blend, Clip, Geometry, Joint, JointTrack, Mapping, Material, Mesh, Model, MorphTrack, Point, Skeleton, Skin, Texture,
    TextureSet, Track,
};

/// Mirrors the world and swaps axes: glTF is right-handed, in metres, with Y
/// up and models that look along Z.
fn direction(v: [f32; 3]) -> Vec3 {
    vec3(v[2], -v[0], v[1])
}

fn position(v: [f32; 3]) -> Vec3 {
    direction(v) * 100.0
}

fn rotation([x, y, z, w]: [f32; 4]) -> Quat {
    // Turns run the other way in a mirror.
    Quat::from_vec4((-direction([x, y, z])).extend(w)).normalize()
}

fn scale([x, y, z]: [f32; 3]) -> Vec3 {
    vec3(z, x, y)
}

fn matrix(m: [[f32; 4]; 4]) -> Mat4 {
    let to_ours = Mat4::from_cols(-Vec4::Y, Vec4::Z, Vec4::X, Vec4::W) * Mat4::from_scale(Vec3::splat(100.0));
    to_ours * Mat4::from_cols_array_2d(&m) * to_ours.inverse()
}

/// Reads a `.gltf` or `.glb` file. `node` picks a single object out of a file
/// with many. `read` finds files that the first one mentions.
/// Everything a `.glb` holds before the engine builds its mesh: parts with
/// their material indices, the materials, the skeleton and the clips.
pub struct Imported {
    pub parts: Vec<Geometry>,
    pub materials: Vec<std::sync::Arc<crate::material::Material>>,
    pub skeleton: Option<std::sync::Arc<Skeleton>>,
    pub clips: Vec<std::sync::Arc<crate::animation::Clip>>,
}

/// Reads a `.glb` or `.gltf` into parts, stopping before the mesh is built so
/// a tool can normalize what it finds first.
pub fn parts(
    name: &str,
    file: &[u8],
    node: Option<&str>,
    read: impl Fn(&str) -> Result<Vec<u8>, String>,
) -> Result<Imported, String> {
    let gltf::Gltf { document, blob } = gltf::Gltf::from_slice(file).map_err(|e| format!("not a glTF file: {e}"))?;
    let load = |uri: &str| match uri.strip_prefix("data:") {
        Some(data) => {
            let encoded = data.split_once("base64,").ok_or("only base64 data can be embedded")?.1;
            decode_base64(encoded).ok_or_else(|| "damaged base64 data".to_owned())
        }
        None => read(&percent_decode(uri)),
    };
    let buffers = document
        .buffers()
        .map(|buffer| match buffer.source() {
            gltf::buffer::Source::Bin => blob.clone().ok_or_else(|| "the binary part is missing".to_owned()),
            gltf::buffer::Source::Uri(uri) => load(uri),
        })
        .collect::<Result<Vec<_>, _>>()?;
    for (buffer, data) in document.buffers().zip(&buffers) {
        if data.len() < buffer.length() {
            return Err(format!("a buffer has {} bytes instead of {}", data.len(), buffer.length()));
        }
    }
    let image = |image: gltf::Image| -> Result<Vec<u8>, String> {
        match image.source() {
            gltf::image::Source::Uri { uri, .. } => load(uri),
            gltf::image::Source::View { view, .. } => {
                let start = view.offset();
                Ok(buffers[view.buffer().index()][start..start + view.length()].to_vec())
            }
        }
    };
    let materials = materials(name, &document, image)?;

    let scene = document.default_scene().or_else(|| document.scenes().next()).ok_or("the file has no scene")?;
    let mut nodes = Vec::new();
    match node {
        None => scene.nodes().for_each(|root| collect(&root, None, false, &mut nodes)),
        Some(wanted) => {
            let found = document.nodes().find(|n| n.name() == Some(wanted)).ok_or_else(|| {
                let known: Vec<&str> = document.nodes().filter_map(|n| n.name()).collect();
                format!("there is no object {wanted}; there are {}", known.join(", "))
            })?;
            collect(&found, None, true, &mut nodes);
        }
    }

    let moving = document.skins().next().is_some() || (document.animations().next().is_some() && node.is_none());
    let mut global: Vec<Mat4> = Vec::with_capacity(nodes.len());
    for (_, parent, local) in &nodes {
        let local = local.to_matrix();
        global.push(parent.map_or(local, |parent: usize| global[parent] * local));
    }
    let place: HashMap<usize, usize> = nodes.iter().enumerate().map(|(i, (node, ..))| (node.index(), i)).collect();
    let mut joints: Vec<Joint> = nodes
        .iter()
        .zip(&global)
        .map(|((node, parent, local), global)| Joint {
            name: node.name().map_or_else(|| format!("node {}", node.index()), str::to_owned),
            parent: *parent,
            rest: *local,
            inverse_bind: global.inverse(),
        })
        .collect();

    // One section for every material.
    let mut parts: Vec<Geometry> = Vec::new();
    for (own, (node, ..)) in nodes.iter().enumerate() {
        let Some(mesh) = node.mesh() else { continue };
        let skin = node.skin().map(|skin| {
            let binds: Vec<Mat4> = skin
                .reader(|b| Some(&buffers[b.index()]))
                .read_inverse_bind_matrices()
                .map(|all| all.map(matrix).collect())
                .unwrap_or_default();
            let used: Vec<u16> = skin
                .joints()
                .enumerate()
                .map(|(i, joint)| {
                    let index = place.get(&joint.index()).copied().unwrap_or(own);
                    if let Some(bind) = binds.get(i) {
                        joints[index].inverse_bind = *bind;
                    }
                    index as u16
                })
                .collect();
            used
        });
        for primitive in mesh.primitives() {
            let mut part = geometry(&primitive, &buffers, &mesh)?;
            match &skin {
                Some(used) => {
                    for skin in &mut part.skin {
                        skin.joints = skin.joints.map(|j| used.get(usize::from(j)).copied().unwrap_or(own as u16));
                    }
                }
                None => {
                    let matrix = global[own];
                    let turn = matrix.inverse().transpose();
                    for point in &mut part.points {
                        point.position = matrix.transform_point3(point.position);
                        point.normal = turn.transform_vector3(point.normal).normalize_or_zero();
                        let tangent = matrix.transform_vector3(point.tangent.truncate()).normalize_or_zero();
                        let mirrored = matrix.determinant() < 0.0;
                        point.tangent = tangent.extend(if mirrored { -point.tangent.w } else { point.tangent.w });
                    }
                    if matrix.determinant() < 0.0 {
                        part.indices.as_chunks_mut::<3>().0.iter_mut().for_each(|t| t.swap(1, 2));
                    }
                    if moving {
                        let rigid = Skin { joints: [own as u16, 0, 0, 0], weights: [1.0, 0.0, 0.0, 0.0] };
                        part.skin = vec![rigid; part.points.len()];
                    }
                }
            }
            part.material = primitive.material().index().unwrap_or(materials.len() - 1);
            match parts.iter_mut().find(|p| p.material == part.material) {
                Some(same) => same.append(part),
                None => parts.push(part),
            }
        }
    }
    if parts.iter().all(|part| part.indices.is_empty()) {
        return Err("there are no triangles in it".to_owned());
    }

    let clips = if node.is_none() { clips(name, &document, &buffers, &place, &joints) } else { Vec::new() };
    let skeleton = moving.then(|| Arc::new(Skeleton { joints }));
    Ok(Imported { parts, materials, skeleton, clips })
}

/// Reads a `.glb` or `.gltf` and builds the engine's mesh from it.
pub fn import(
    name: &str,
    file: &[u8],
    node: Option<&str>,
    read: impl Fn(&str) -> Result<Vec<u8>, String>,
) -> Result<Model, String> {
    let found = parts(name, file, node, read)?;
    let mesh = Mesh::build(name, found.parts, found.materials, found.skeleton);
    Ok(Model { mesh: Arc::new(mesh), clips: found.clips, layers: Vec::new() })
}

/// Lists objects with their parents first. A picked object is moved to the origin.
fn collect<'a>(
    node: &gltf::Node<'a>,
    parent: Option<usize>,
    at_origin: bool,
    nodes: &mut Vec<(gltf::Node<'a>, Option<usize>, Transform)>,
) {
    let (t, r, s) = node.transform().decomposed();
    let mut local = Transform { translation: position(t), rotation: rotation(r), scale: scale(s) };
    if at_origin {
        (local.translation, local.rotation) = (Vec3::ZERO, Quat::IDENTITY);
    }
    let own = nodes.len();
    nodes.push((node.clone(), parent, local));
    for child in node.children() {
        collect(&child, Some(own), false, nodes);
    }
}

fn geometry(primitive: &gltf::Primitive, buffers: &[Vec<u8>], mesh: &gltf::Mesh) -> Result<Geometry, String> {
    let reader = primitive.reader(|buffer| Some(&buffers[buffer.index()]));
    let mut part = Geometry::default();
    let Some(positions) = reader.read_positions() else { return Ok(part) };
    part.points = positions.map(|p| Point { position: position(p), ..Default::default() }).collect();
    if let Some(normals) = reader.read_normals() {
        part.points.iter_mut().zip(normals).for_each(|(point, n)| point.normal = direction(n));
    }
    if let Some(tangents) = reader.read_tangents() {
        for (point, [x, y, z, w]) in part.points.iter_mut().zip(tangents) {
            point.tangent = direction([x, y, z]).extend(-w);
        }
    }
    if let Some(uvs) = reader.read_tex_coords(0) {
        part.points.iter_mut().zip(uvs.into_f32()).for_each(|(point, uv)| point.uv = Vec2::from(uv));
    }
    if let Some(colors) = reader.read_colors(0) {
        part.points.iter_mut().zip(colors.into_rgba_f32()).for_each(|(point, c)| point.color = Vec4::from(c));
    }
    if let (Some(joints), Some(weights)) = (reader.read_joints(0), reader.read_weights(0)) {
        part.skin = joints
            .into_u16()
            .zip(weights.into_f32())
            .map(|(joints, weights)| {
                let sum: f32 = weights.iter().sum();
                Skin { joints, weights: if sum > 0.0 { weights.map(|w| w / sum) } else { [1.0, 0.0, 0.0, 0.0] } }
            })
            .collect();
        part.skin.resize(part.points.len(), Skin::default());
    }
    // Shape keys: one POSITION delta accessor per target, in target order.
    for (index, target) in primitive.morph_targets().enumerate() {
        let Some(accessor) = target.positions() else { continue };
        if accessor.data_type() != gltf::accessor::DataType::F32 {
            continue;
        }
        let deltas = match accessor.view() {
            Some(view) => {
                let stride = view.stride().unwrap_or(12);
                let data = &buffers[view.buffer().index()];
                (0..accessor.count())
                    .map(|i| {
                        let at = view.offset() + i * stride;
                        Vec3::from_slice(bytemuck::cast_slice::<u8, f32>(&data[at..at + 12]))
                    })
                    .collect()
            }
            None => Vec::new(),
        };
        part.morphs.push((format!("morph_{index}"), deltas));
    }
    if let Some(weights) = mesh.weights() {
        part.weights = weights.to_vec();
    }
    let count = part.points.len() as u32;
    let order: Vec<u32> = reader.read_indices().map_or_else(|| (0..count).collect(), |i| i.into_u32().collect());
    if order.iter().any(|i| *i >= count) {
        return Err("a triangle uses a point that does not exist".to_owned());
    }
    // Mirroring turned all triangles inside out, so the last two corners swap.
    let triangle = |a: usize, b: usize, c: usize| [order[a], order[c], order[b]];
    let n = order.len();
    part.indices = match primitive.mode() {
        Mode::Triangles => (0..n / 3).flat_map(|t| triangle(t * 3, t * 3 + 1, t * 3 + 2)).collect(),
        Mode::TriangleStrip => (2..n)
            .flat_map(|i| if i % 2 == 0 { triangle(i - 2, i - 1, i) } else { triangle(i - 1, i - 2, i) })
            .collect(),
        Mode::TriangleFan => (2..n).flat_map(|i| triangle(0, i - 1, i)).collect(),
        // Points and lines have no surface.
        _ => Vec::new(),
    };
    Ok(part)
}

/// All materials of the file, and a plain one at the end for parts without.
fn materials(
    name: &str,
    document: &gltf::Document,
    image: impl Fn(gltf::Image) -> Result<Vec<u8>, String>,
) -> Result<Vec<Arc<Material>>, String> {
    // Several materials often use the same images.
    let mut loaded: HashMap<(&str, [Option<usize>; 3]), Arc<Texture>> = HashMap::new();
    let mut picture = |kind: &'static str, of: [Option<gltf::Texture>; 3]| -> Result<Arc<Texture>, String> {
        let sources = of.map(|texture| texture.map(|texture| texture.source()));
        let key = (kind, sources.each_ref().map(|source| source.as_ref().map(gltf::Image::index)));
        if let Some(known) = loaded.get(&key) {
            return Ok(known.clone());
        }
        let title =
            |source: &gltf::Image| source.name().map_or_else(|| format!("image {}", source.index()), str::to_owned);
        let titles = sources.iter().flatten().map(title).collect::<Vec<_>>().join(", ");
        let [first, second, third] = sources.map(|source| source.map(&image).transpose());
        let (first, second, third) = (first?, second?, third?);
        let label = format!("{name}, {titles}");
        let picture = match (kind, &first) {
            ("colors", Some(file)) => Texture::colors(&label, file),
            ("normals", Some(file)) => Texture::normals(&label, file),
            _ => Texture::surface(&label, first.as_deref(), second.as_deref(), third.as_deref()),
        };
        let picture = picture.map_err(|e| format!("{titles}: {e}"))?;
        Ok(loaded.entry(key).or_insert(Arc::new(picture)).clone())
    };
    let mut materials = Vec::new();
    for material in document.materials() {
        let pbr = material.pbr_metallic_roughness();
        let mut set = TextureSet::default();
        let mut repeat = (1.0, 1.0);
        if let Some(info) = pbr.base_color_texture() {
            if let Some(transform) = info.texture_transform() {
                repeat = transform.scale().into();
            }
            set.color = Some(picture("colors", [Some(info.texture()), None, None])?);
        }
        if let Some(info) = material.normal_texture() {
            set.normal = Some(picture("normals", [Some(info.texture()), None, None])?);
        }
        if let Some(info) = material.emissive_texture() {
            set.emissive = Some(picture("colors", [Some(info.texture()), None, None])?);
        }
        // Occlusion, roughness and metalness often are in one image already.
        // Where there is no occlusion, its channel may hold anything.
        let shade = material.occlusion_texture().map(|info| info.texture());
        let rough = pbr.metallic_roughness_texture().map(|info| info.texture());
        let normal = material.normal_texture().map(|info| info.texture());
        if shade.is_some() || rough.is_some() || normal.is_some() {
            set.surface = Some(picture("surface", [shade, rough, normal])?);
        }
        let glow = Vec3::from(material.emissive_factor()) * material.emissive_strength().unwrap_or(1.0);
        let clear = material.transmission().map_or(0.0, |t| t.transmission_factor());
        let mut color = Vec4::from(pbr.base_color_factor());
        let blend = match material.alpha_mode() {
            gltf::material::AlphaMode::Mask => Blend::Masked,
            gltf::material::AlphaMode::Blend => Blend::Translucent,
            gltf::material::AlphaMode::Opaque if clear > 0.0 => {
                color.w *= 1.0 - clear * 0.9;
                Blend::Translucent
            }
            gltf::material::AlphaMode::Opaque => Blend::Opaque,
        };
        materials.push(Arc::new(Material {
            name: material.name().unwrap_or("unnamed").to_owned(),
            base_color: color,
            metallic: pbr.metallic_factor(),
            roughness: pbr.roughness_factor(),
            emissive: glow,
            normal_strength: material.normal_texture().map_or(1.0, |t| t.scale()),
            textures: set,
            blend,
            two_sided: material.double_sided(),
            mapping: Mapping::Uv { repeat },
            refraction: if clear > 0.0 { 1.5 } else { 1.0 },
            ..Default::default()
        }));
    }
    materials.push(Material::plain());
    Ok(materials)
}

fn clips(
    file: &str,
    document: &gltf::Document,
    buffers: &[Vec<u8>],
    place: &HashMap<usize, usize>,
    joints: &[Joint],
) -> Vec<Arc<Clip>> {
    let clip = |animation: gltf::Animation| {
        let mut tracks: Vec<JointTrack> = Vec::new();
        let mut duration = 0.0_f32;
        let mut morphs: Vec<MorphTrack> = Vec::new();
        for channel in animation.channels() {
            let reader = channel.reader(|buffer| Some(&buffers[buffer.index()]));
            let (Some(times), Some(values)) = (reader.read_inputs(), reader.read_outputs()) else { continue };
            let times: Vec<f32> = times.collect();
            duration = duration.max(times.last().copied().unwrap_or(0.0));
            // Morph weight channels animate the mesh's targets, not a joint:
            // one channel carries the whole weight vector per key, so index i
            // of every key belongs to morph i.
            if let ReadOutputs::MorphTargetWeights(weights) = values {
                let weights: Vec<f32> = weights.into_f32().collect();
                let stride = weights.len() / times.len().max(1);
                for (index, weight) in weights.iter().enumerate() {
                    let name = format!("morph_{}", index % stride.max(1));
                    let mut track_times = Vec::new();
                    let mut track_values = Vec::new();
                    for (key, chunk) in weights.chunks(stride.max(1)).enumerate() {
                        if let Some(value) = chunk.get(index % stride.max(1)) {
                            track_times.push(times[key.min(times.len() - 1)]);
                            track_values.push(*value);
                        }
                    }
                    if !track_values.is_empty() {
                        morphs.push(MorphTrack {
                            morph: name,
                            weight: Track { times: track_times, values: track_values, stepped: false },
                        });
                    }
                }
                continue;
            }
            let Some(&joint) = place.get(&channel.target().node().index()) else { continue };
            let name = &joints[joint].name;
            let index = tracks.iter().position(|t| t.joint == *name).unwrap_or_else(|| {
                tracks.push(JointTrack { joint: name.clone(), ..Default::default() });
                tracks.len() - 1
            });
            let track = &mut tracks[index];
            let how = channel.sampler().interpolation();
            match values {
                ReadOutputs::Translations(v) => track.translation = keys(times, v.map(position).collect(), how),
                ReadOutputs::Scales(v) => track.scale = keys(times, v.map(scale).collect(), how),
                ReadOutputs::Rotations(v) => {
                    let mut turns: Vec<Quat> =
                        v.into_f32().map(|[x, y, z, w]| Quat::from_vec4((-direction([x, y, z])).extend(w))).collect();
                    if how != Interpolation::CubicSpline {
                        turns.iter_mut().for_each(|q| *q = q.normalize());
                    }
                    track.rotation = keys(times, turns, how);
                    track.rotation.values.iter_mut().for_each(|q| *q = q.normalize());
                }
                ReadOutputs::MorphTargetWeights(_) => {}
            }
        }
        let name = animation.name().map_or_else(|| format!("{file} {}", animation.index()), str::to_owned);
        Arc::new(Clip { id: AssetId::new(), name, duration, tracks, morphs, events: Vec::new() })
    };
    document.animations().map(clip).collect()
}

/// Curves are turned into many short straight pieces.
fn keys<T>(times: Vec<f32>, values: Vec<T>, how: Interpolation) -> Track<T>
where
    T: Copy + std::ops::Mul<f32, Output = T> + std::ops::Add<Output = T>,
{
    if how != Interpolation::CubicSpline || values.len() < times.len() * 3 {
        let count = times.len().min(values.len());
        let (mut times, mut values) = (times, values);
        times.truncate(count);
        values.truncate(count);
        return Track { times, values, stepped: how == Interpolation::Step };
    }
    let mut track = Track { times: Vec::new(), values: Vec::new(), stepped: false };
    for (i, window) in times.windows(2).enumerate() {
        let span = window[1] - window[0];
        let steps = (span * 60.0).ceil().max(1.0) as usize;
        for step in 0..steps {
            let t = step as f32 / steps as f32;
            let (t2, t3) = (t * t, t * t * t);
            track.times.push(window[0] + t * span);
            track.values.push(
                values[i * 3 + 1] * (2.0 * t3 - 3.0 * t2 + 1.0)
                    + values[i * 3 + 2] * ((t3 - 2.0 * t2 + t) * span)
                    + values[i * 3 + 4] * (3.0 * t2 - 2.0 * t3)
                    + values[i * 3 + 3] * ((t3 - t2) * span),
            );
        }
    }
    if let Some(last) = times.last() {
        track.times.push(*last);
        track.values.push(values[(times.len() - 1) * 3 + 1]);
    }
    track
}

fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut count) = (0_u32, 0);
    for c in text.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=') {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        bits = bits << 6 | u32::from(value);
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    Some(out)
}

/// File names in glTF are written like web addresses.
fn percent_decode(text: &str) -> String {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&first, tail)) = rest.split_first() {
        let code = tail.get(..2).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        match code {
            Some(byte) if first == b'%' => {
                out.push(byte);
                rest = &tail[2..];
            }
            _ => {
                out.push(first);
                rest = tail;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axes_and_turns_convert_together() {
        // A model that looks along Z with its left hand at +X.
        assert_eq!(position([0.0, 0.0, 1.0]), vec3(100.0, 0.0, 0.0));
        assert_eq!(position([1.0, 0.0, 0.0]), vec3(0.0, -100.0, 0.0));
        assert_eq!(position([0.0, 1.0, 0.0]), vec3(0.0, 0.0, 100.0));
        // Turning a point and converting it, in either order.
        let turn = Quat::from_xyzw(0.2, -0.5, 0.3, 0.8).normalize();
        let point = vec3(0.3, 0.7, -0.4);
        let after = position((turn * point).to_array());
        assert!((rotation(turn.to_array()) * position(point.to_array())).distance(after) < 1e-3);
        let as_matrix = matrix(Mat4::from_rotation_translation(turn, vec3(1.0, 2.0, 3.0)).to_cols_array_2d());
        let moved = position((turn * point + vec3(1.0, 2.0, 3.0)).to_array());
        assert!(as_matrix.transform_point3(position(point.to_array())).distance(moved) < 1e-2);
    }

    #[test]
    fn morphs_ride_through_a_glb_round_trip() {
        let mut part = Geometry::default();
        part.points = vec![
            Point { position: vec3(0.0, 0.0, 0.0), ..Default::default() },
            Point { position: vec3(100.0, 0.0, 0.0), ..Default::default() },
            Point { position: vec3(0.0, 100.0, 0.0), ..Default::default() },
        ];
        part.indices = vec![0, 2, 1];
        part.morphs.push((
            "morph_0".to_string(),
            vec![vec3(10.0, 0.0, 0.0), vec3(0.0, 10.0, 0.0), vec3(0.0, 0.0, 0.0)],
        ));
        part.weights = vec![0.5];
        let mesh = Mesh::build("morphs", vec![part], vec![Material::plain()], None);
        assert_eq!(mesh.morphs.len(), 1, "the shape key survived the build");
        let file = crate::gltf_export::export(&mesh, &[]);
        let back = import("morphs", &file, None, |_| Ok(Vec::new())).expect("the export reads back");
        let mesh = back.mesh;
        assert_eq!(mesh.morphs.len(), 1, "the shape key survived the file: {:?}", mesh.morphs);
        assert_eq!(mesh.morphs[0].deltas.len(), 3);
        assert!((mesh.morphs[0].deltas[0].x - 10.0).abs() < 1e-2, "{:?}", mesh.morphs[0].deltas);
        assert!((mesh.weights[0] - 0.5).abs() < 1e-6, "{:?}", mesh.weights);
        let morphed = mesh.morphed(&[1.0]);
        // vertex[2] is the one at (100,0,0) that got delta (0,10,0) applied
        assert!((morphed.vertices[2].position.x - 100.0).abs() < 1e-2, "{:?}", morphed.vertices[2].position);
        assert!((morphed.vertices[2].position.y - 10.0).abs() < 1e-2, "{:?}", morphed.vertices[2].position);
        // vertex[0] is at (0,0,0) that got delta (10,0,0) applied
        assert!((morphed.vertices[0].position.x - 10.0).abs() < 1e-2, "{:?}", morphed.vertices[0].position);
    }

    #[test]
    fn embedded_data_and_escaped_names_are_understood() {
        assert_eq!(decode_base64("RmVycnVt").unwrap(), b"Ferrum");
        assert_eq!(decode_base64("RmU=").unwrap(), b"Fe");
        assert_eq!(percent_decode("my%20model%.bin"), "my model%.bin");
    }
}
