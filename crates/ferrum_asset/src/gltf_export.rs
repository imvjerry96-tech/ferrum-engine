//! Writes glTF files, so that models described in text can be opened and
//! worked on in any modelling program.

use ferrum_core::{Mat4, Quat, Vec3, Vec4};
use serde_json::{Value, json};

use crate::{Blend, Clip, Mapping, Mesh, Texture, mesh::unpack_unit};

fn direction(v: Vec3) -> [f32; 3] {
    [-v.y, v.z, v.x]
}

fn position(v: Vec3) -> [f32; 3] {
    direction(v / 100.0)
}

fn rotation(q: Quat) -> [f32; 4] {
    let [x, y, z] = direction(-Vec3::new(q.x, q.y, q.z));
    [x, y, z, q.w]
}

fn matrix(m: Mat4) -> [f32; 16] {
    let to_theirs = Mat4::from_cols(Vec4::Z, -Vec4::X, Vec4::Y, Vec4::W) * Mat4::from_scale(Vec3::splat(0.01));
    (to_theirs * m * to_theirs.inverse()).to_cols_array()
}

#[derive(Default)]
struct Writer {
    data: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Writer {
    fn view(&mut self, bytes: &[u8]) -> usize {
        self.data.resize(self.data.len().next_multiple_of(4), 0);
        self.views.push(json!({"buffer": 0, "byteOffset": self.data.len(), "byteLength": bytes.len()}));
        self.data.extend_from_slice(bytes);
        self.views.len() - 1
    }

    fn accessor<T: bytemuck::Pod>(&mut self, values: &[T], component: u32, kind: &str) -> usize {
        let view = self.view(bytemuck::cast_slice(values));
        let accessor = json!({"bufferView": view, "componentType": component, "count": values.len(), "type": kind});
        self.accessors.push(accessor);
        self.accessors.len() - 1
    }

    fn floats<const N: usize>(&mut self, values: &[[f32; N]]) -> usize
    where
        [f32; N]: bytemuck::Pod,
    {
        let kind = ["SCALAR", "VEC2", "VEC3", "VEC4"].get(N - 1).unwrap_or(&"MAT4");
        let index = self.accessor(values, 5126, kind);
        if N == 3 || N == 1 {
            // Positions and times must state their limits.
            let limit = |f: fn(f32, f32) -> f32| -> Vec<f32> {
                (0..N).map(|i| values.iter().map(|v| v[i]).reduce(f).unwrap_or(0.0)).collect()
            };
            self.accessors[index]["min"] = json!(limit(f32::min));
            self.accessors[index]["max"] = json!(limit(f32::max));
        }
        index
    }
}

/// A complete `.glb` file.
pub fn export(mesh: &Mesh, clips: &[std::sync::Arc<Clip>]) -> Vec<u8> {
    const FLOAT_INDEX: u32 = 5125;
    let mut out = Writer::default();

    let (mut images, mut textures) = (Vec::new(), Vec::new());
    let mut texture = |out: &mut Writer, texture: &Texture| -> Value {
        let view = out.view(&texture.encode_png());
        images.push(json!({"bufferView": view, "mimeType": "image/png", "name": texture.name}));
        textures.push(json!({"source": images.len() - 1}));
        json!({"index": textures.len() - 1})
    };
    let mut materials = Vec::new();
    for material in &mesh.materials {
        let mut pbr = json!({
            "baseColorFactor": material.base_color.to_array(),
            "metallicFactor": material.metallic,
            "roughnessFactor": material.roughness,
        });
        let mut entry = json!({"name": material.name, "doubleSided": material.two_sided});
        if let Some(color) = &material.textures.color {
            pbr["baseColorTexture"] = texture(&mut out, color);
            if let Mapping::Uv { repeat } = material.mapping
                && repeat != (1.0, 1.0)
            {
                pbr["baseColorTexture"]["extensions"] =
                    json!({"KHR_texture_transform": {"scale": [repeat.0, repeat.1]}});
            }
        }
        if let Some(surface) = &material.textures.surface {
            pbr["metallicRoughnessTexture"] = texture(&mut out, surface);
            entry["occlusionTexture"] = pbr["metallicRoughnessTexture"].clone();
        }
        if let Some(normal) = &material.textures.normal {
            entry["normalTexture"] = texture(&mut out, normal);
            entry["normalTexture"]["scale"] = json!(material.normal_strength);
        }
        if let Some(emissive) = &material.textures.emissive {
            entry["emissiveTexture"] = texture(&mut out, emissive);
        }
        let brightest = material.emissive.max_element().max(1.0);
        entry["emissiveFactor"] = json!((material.emissive / brightest).to_array());
        if brightest > 1.0 {
            entry["extensions"] = json!({"KHR_materials_emissive_strength": {"emissiveStrength": brightest}});
        }
        entry["alphaMode"] = json!(match material.blend {
            Blend::Opaque => "OPAQUE",
            Blend::Masked => "MASK",
            Blend::Translucent => "BLEND",
        });
        entry["pbrMetallicRoughness"] = pbr;
        materials.push(entry);
    }

    let vertices = &mesh.vertices;
    let mut attributes = json!({
        "POSITION": out.floats(&vertices.iter().map(|v| position(v.position)).collect::<Vec<_>>()),
        "NORMAL": out.floats(&vertices.iter().map(|v| direction(unpack_unit(v.normal))).collect::<Vec<_>>()),
        "TEXCOORD_0": out.floats(&vertices.iter().map(|v| v.uv.to_array()).collect::<Vec<_>>()),
    });
    let tangents: Vec<[f32; 4]> = vertices
        .iter()
        .map(|v| {
            let [x, y, z] = direction(unpack_unit(v.tangent & !(1 << 16)));
            [x, y, z, if v.tangent >> 16 & 1 == 1 { 1.0 } else { -1.0 }]
        })
        .collect();
    attributes["TANGENT"] = json!(out.floats(&tangents));
    if vertices.iter().any(|v| v.color != u32::MAX) {
        let colors: Vec<[u8; 4]> = vertices.iter().map(|v| v.color.to_le_bytes()).collect();
        let accessor = out.accessor(&colors, 5121, "VEC4");
        out.accessors[accessor]["normalized"] = json!(true);
        attributes["COLOR_0"] = json!(accessor);
    }
    if mesh.skeleton.is_some() && !mesh.skin.is_empty() {
        let joints: Vec<[u16; 4]> = mesh.skin.iter().map(|s| s.joints).collect();
        attributes["JOINTS_0"] = json!(out.accessor(&joints, 5123, "VEC4"));
        attributes["WEIGHTS_0"] = json!(out.floats(&mesh.skin.iter().map(|s| s.weights).collect::<Vec<_>>()));
    }
    let targets: Vec<usize> = mesh
        .morphs
        .iter()
        .map(|morph| out.floats(&morph.deltas.iter().map(|d| d.to_array()).collect::<Vec<_>>()))
        .collect();
    let mut primitives = Vec::new();
    for section in &mesh.sections {
        let range = section.first_index as usize..(section.first_index + section.index_count) as usize;
        let flipped: Vec<u32> = mesh.indices[range].chunks(3).flat_map(|t| [t[0], t[2], t[1]]).collect();
        let mut primitive = json!({
            "attributes": attributes,
            "indices": out.accessor(&flipped, FLOAT_INDEX, "SCALAR"),
        });
        if section.material < materials.len() {
            primitive["material"] = json!(section.material);
        }
        if !targets.is_empty() {
            primitive["targets"] = json!(targets.iter().map(|t| json!({"POSITION": t})).collect::<Vec<_>>());
            primitive["weights"] = json!(mesh.weights);
        }
        primitives.push(primitive);
    }

    // The first node holds the mesh, the joints follow.
    let mut nodes = vec![json!({"name": mesh.name, "mesh": 0})];
    let mut roots = vec![0];
    let mut skins = Vec::new();
    let mut animations = Vec::new();
    if let Some(skeleton) = &mesh.skeleton {
        nodes[0]["skin"] = json!(0);
        for (i, joint) in skeleton.joints.iter().enumerate() {
            let children: Vec<usize> =
                (0..skeleton.joints.len()).filter(|c| skeleton.joints[*c].parent == Some(i)).map(|c| c + 1).collect();
            let scale = joint.rest.scale;
            let mut node = json!({
                "name": joint.name,
                "translation": position(joint.rest.translation),
                "rotation": rotation(joint.rest.rotation),
                "scale": [scale.y, scale.z, scale.x],
            });
            if !children.is_empty() {
                node["children"] = json!(children);
            }
            nodes.push(node);
            if joint.parent.is_none() {
                roots.push(i + 1);
            }
        }
        let binds: Vec<[f32; 16]> = skeleton.joints.iter().map(|j| matrix(j.inverse_bind)).collect();
        let joints: Vec<usize> = (1..=skeleton.joints.len()).collect();
        skins.push(json!({"joints": joints, "inverseBindMatrices": out.floats(&binds)}));
        for clip in clips {
            let (mut channels, mut samplers) = (Vec::new(), Vec::new());
            let mut channel = |out: &mut Writer, joint: usize, path: &str, times: &[f32], output: usize, step: bool| {
                let input = out.floats(&times.iter().map(|t| [*t]).collect::<Vec<_>>());
                let interpolation = if step { "STEP" } else { "LINEAR" };
                samplers.push(json!({"input": input, "output": output, "interpolation": interpolation}));
                channels.push(json!({"sampler": samplers.len() - 1, "target": {"node": joint + 1, "path": path}}));
            };
            for track in &clip.tracks {
                let Some(joint) = skeleton.find(&track.joint) else { continue };
                if !track.translation.times.is_empty() {
                    let track = &track.translation;
                    let output = out.floats(&track.values.iter().map(|v| position(*v)).collect::<Vec<_>>());
                    channel(&mut out, joint, "translation", &track.times, output, track.stepped);
                }
                if !track.rotation.times.is_empty() {
                    let track = &track.rotation;
                    let output = out.floats(&track.values.iter().map(|q| rotation(*q)).collect::<Vec<_>>());
                    channel(&mut out, joint, "rotation", &track.times, output, track.stepped);
                }
                if !track.scale.times.is_empty() {
                    let track = &track.scale;
                    let output = out.floats(&track.values.iter().map(|v| [v.y, v.z, v.x]).collect::<Vec<_>>());
                    channel(&mut out, joint, "scale", &track.times, output, track.stepped);
                }
            }
            if !channels.is_empty() {
                animations.push(json!({"name": clip.name, "channels": channels, "samplers": samplers}));
            }
        }
    }

    // gltf-rs reads morph weights at mesh level; spec readers at primitive.
    let mut mesh_json = json!({"name": mesh.name, "primitives": primitives});
    if !mesh.weights.is_empty() {
        mesh_json["weights"] = json!(mesh.weights);
    }
    let mut document = json!({
        "asset": {"version": "2.0", "generator": "Ferrum"},
        "scene": 0,
        "scenes": [{"nodes": roots}],
        "nodes": nodes,
        "meshes": [mesh_json],
        "bufferViews": out.views,
        "accessors": out.accessors,
    });
    // Empty lists are not allowed.
    for (key, list) in [
        ("materials", materials),
        ("images", images),
        ("textures", textures),
        ("skins", skins),
        ("animations", animations),
    ] {
        if !list.is_empty() {
            document[key] = json!(list);
        }
    }
    let used: Vec<&str> = ["KHR_texture_transform", "KHR_materials_emissive_strength"]
        .into_iter()
        .filter(|name| document["materials"].to_string().contains(name))
        .collect();
    if !used.is_empty() {
        document["extensionsUsed"] = json!(used);
    }
    out.data.resize(out.data.len().next_multiple_of(4), 0);
    document["buffers"] = json!([{"byteLength": out.data.len()}]);

    let mut text = document.to_string().into_bytes();
    text.resize(text.len().next_multiple_of(4), b' ');
    let mut file = Vec::with_capacity(28 + text.len() + out.data.len());
    file.extend(b"glTF");
    for number in [2, 28 + text.len() + out.data.len(), text.len()] {
        file.extend((number as u32).to_le_bytes());
    }
    file.extend(b"JSON");
    file.extend(&text);
    file.extend((out.data.len() as u32).to_le_bytes());
    file.extend(b"BIN\0");
    file.extend(&out.data);
    file
}
