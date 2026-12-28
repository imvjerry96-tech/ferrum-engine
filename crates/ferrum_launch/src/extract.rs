use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use ferrum_asset::Terrain as Landscape;
use ferrum_asset::{Effect, Material, Mesh, shape};
use ferrum_engine::{
    ActorId, ComponentId, Name, Quat, Transform, Vec3, World,
    components::{
        DirectionalLightComponent, Particles, PhysicsConstraintComponent, PointLightComponent, PostProcess,
        SkeletalMesh, SkyAtmosphereComponent, SpotLightComponent, StaticMesh, Terrain,
    },
};
use ferrum_render::{Cone, EffectInstance, FieldInstance, Grid, Lamp, MeshInstance, Post, RenderScene, Sky, Sun, View};

/// The mesh a SkeletalMesh draws: the file's, or the morph weights bent one.
/// Without a motion file the component never prepares, so the asset is the
/// fallback here — the same mesh the old path always read.
fn drawn(world: &World, mesh: &SkeletalMesh) -> Arc<Mesh> {
    mesh.drawn().unwrap_or_else(|| world.assets().mesh(mesh.mesh.as_str()).expect("the mesh asset exists"))
}

use crate::still::{Still, may_move};

/// Remembers what belongs to which name.
#[derive(Default)]
pub struct Looks {
    changes: u64,
    frame: u32,
    meshes: Known<Arc<Mesh>>,
    materials: Known<Option<Arc<Material>>>,
    effects: Known<Option<Arc<Effect>>>,
    terrains: Known<Option<Arc<Landscape>>>,
    still: Still,
    /// Whom the meshes of the last scene that are not in groups belong to.
    owners: Vec<ActorId>,
    /// Who gets a line around them, as in editors.
    pub outlined: HashSet<ActorId>,
}

/// Frames after which something that nobody has drawn is let go.
const PATIENCE: u32 = 120;

/// Things by name, with the frame that has used them last.
struct Known<T>(HashMap<Name, (T, u32)>);

impl<T> Default for Known<T> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<T: Clone> Known<T> {
    fn get(&mut self, name: Name, frame: u32, find: impl FnOnce() -> T) -> T {
        let (value, used) = self.0.entry(name).or_insert_with(|| (find(), frame));
        *used = frame;
        value.clone()
    }

    fn forget(&mut self, frame: u32) {
        self.0.retain(|_, (_, used)| frame - *used < PATIENCE);
    }
}

impl Looks {
    /// Whom the meshes of the last scene belong to, in the order of
    /// [`RenderScene::all_meshes`].
    pub fn owners(&self) -> Vec<ActorId> {
        let groups = self.still.groups().flat_map(|(_, owners)| owners);
        groups.chain(&self.owners).copied().collect()
    }

    fn next_frame(&mut self) {
        self.frame += 1;
        if self.frame.is_multiple_of(PATIENCE) {
            self.meshes.forget(self.frame);
            self.materials.forget(self.frame);
            self.effects.forget(self.frame);
            self.terrains.forget(self.frame);
        }
    }

    /// Missing models show up as cubes, and are reported once.
    fn mesh(&mut self, world: &World, name: Name) -> Arc<Mesh> {
        world.assets().pump_meshes(2);
        let find = || {
            match world.assets().mesh(name.as_str()) {
                Ok(mesh) => mesh,
                Err(error) => {
                    world.assets().request_mesh(name.as_str());
                    if !world.assets().mesh_pending(name.as_str()) {
                        ferrum_core::warn!("{error}");
                    }
                    shape("Cube").expect("cubes are built in")
                }
            }
        };
        self.meshes.get(name, self.frame, find)
    }

    fn material(&mut self, world: &World, name: Name) -> Option<Arc<Material>> {
        if name.as_str().is_empty() {
            return None;
        }
        let find = || world.assets().material(name.as_str()).inspect_err(|error| ferrum_core::warn!("{error}")).ok();
        self.materials.get(name, self.frame, find)
    }

    fn effect(&mut self, world: &World, name: Name) -> Option<Arc<Effect>> {
        if name.as_str().is_empty() {
            return None;
        }
        let find = || world.assets().effect(name.as_str()).inspect_err(|error| ferrum_core::warn!("{error}")).ok();
        self.effects.get(name, self.frame, find)
    }

    fn terrain(&mut self, world: &World, name: Name) -> Option<Arc<Landscape>> {
        if name.as_str().is_empty() {
            return None;
        }
        let find = || world.assets().terrain(name.as_str()).inspect_err(|error| ferrum_core::warn!("{error}")).ok();
        self.terrains.get(name, self.frame, find)
    }
}

/// Describes a mesh without joints.
fn still_mesh(world: &World, looks: &mut Looks, id: ComponentId, owner: ActorId, mesh: &StaticMesh) -> MeshInstance {
    let material = looks.material(world, mesh.material);
    let model = looks.mesh(world, mesh.mesh);
    let bare = material.is_none() && shape(mesh.mesh.as_str()).is_some();
    let moves = may_move(world, owner, mesh);
    MeshInstance {
        material,
        color: mesh.tint.to_vec3() * if bare { mesh.color.to_vec3() } else { Vec3::ONE },
        metallic: mesh.metallic,
        roughness: mesh.roughness,
        emissive: mesh.emissive,
        grid: match (mesh.grid, moves) {
            (false, _) => Grid::None,
            (true, false) => Grid::World,
            (true, true) => Grid::Object,
        },
        moves,
        cast_shadow: mesh.cast_shadow,
        outlined: looks.outlined.contains(&owner),
        ..MeshInstance::new(id.to_bits(), model, world.component_transform(id))
    }
}

/// Describes the current state of a world to the renderer.
pub fn extract(world: &World, looks: &mut Looks) -> RenderScene {
    let changes = world.assets().changes();
    if looks.changes != changes {
        *looks = Looks { changes, outlined: std::mem::take(&mut looks.outlined), ..Looks::default() };
    }
    looks.next_frame();
    looks.owners.clear();
    let camera = world.camera_view();
    let mut meshes = Vec::new();
    let mut still = std::mem::take(&mut looks.still);
    let (frame, outlined) = (looks.frame, std::mem::take(&mut looks.outlined));
    still.update(world, frame, &outlined, &mut |id, owner, mesh| {
        mesh.visible.then(|| still_mesh(world, looks, id, owner, mesh))
    });
    looks.outlined = outlined;
    for id in still.lively() {
        let mesh = world.component(id.cast::<StaticMesh>()).filter(|mesh| mesh.visible);
        let (Some(owner), Some(mesh)) = (world.component_owner(id), mesh) else { continue };
        looks.owners.push(owner);
        meshes.push(still_mesh(world, looks, id, owner, mesh));
    }
    looks.still = still;
    for (id, owner, mesh) in world.components_of_type::<SkeletalMesh>().filter(|(.., mesh)| mesh.visible) {
        looks.owners.push(owner);
        meshes.push(MeshInstance {
            outlined: looks.outlined.contains(&owner),
            material: looks.material(world, mesh.material),
            color: mesh.tint.to_vec3(),
            emissive: mesh.emissive,
            moves: true,
            cast_shadow: mesh.cast_shadow,
            pose: mesh.skinning().to_vec(),
            ..MeshInstance::new(id.to_bits(), drawn(world, mesh), world.component_transform(id))
        });
    }
    let mut fields = Vec::new();
    for (id, owner, terrain) in world.components_of_type::<Terrain>() {
        let Some(land) = looks.terrain(world, terrain.terrain) else { continue };
        let (transform, cast_shadow) = (world.component_transform(id), terrain.cast_shadow);
        // Every piece needs a number that stays the same from frame to frame.
        let number = |part: usize| id.to_bits().wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(part as u64 + 1);
        for (i, tile) in land.tiles.iter().enumerate() {
            looks.owners.push(owner);
            let tile = MeshInstance::new(number(i), tile.clone(), transform);
            meshes.push(MeshInstance { cast_shadow, outlined: looks.outlined.contains(&owner), ..tile });
        }
        for (i, plant) in land.plants.iter().enumerate() {
            fields.push(FieldInstance { id: number(i), field: plant.field.clone(), transform, cast_shadow });
        }
    }
    for (id, owner, joint) in world.components_of_type::<PhysicsConstraintComponent>() {
        let Some((ends, length)) = world.joint_line(id).filter(|_| joint.visible && joint.thickness > 0.0) else {
            continue;
        };
        let (thickness, points) = (joint.thickness, joint.shape(ends, length));
        let number = |part: usize| id.to_bits().wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(part as u64 + 1);
        let ways: Vec<_> = points.windows(2).map(|pair| (pair[1] - pair[0]).normalize_or(Vec3::Z)).collect();
        // How much longer the pieces have to be so that there is no gap on the
        // outside of a bend: half the thickness times the tangent of half the
        // angle.
        let bend = |i: usize| match i.checked_sub(1).and_then(|before| Some((ways[before], *ways.get(i)?))) {
            Some((a, b)) => thickness * 0.5 * ((1.0 - a.dot(b)) / (1.0 + a.dot(b)).max(0.05)).max(0.0).sqrt(),
            None => 0.0,
        };
        for (i, pair) in points.windows(2).enumerate() {
            let (from, to) = (pair[0] - ways[i] * bend(i), pair[1] + ways[i] * bend(i + 1));
            let piece = Transform {
                translation: (from + to) / 2.0,
                rotation: Quat::from_rotation_arc(Vec3::Z, ways[i]),
                // Cylinders are 1 m wide and high.
                scale: Vec3::new(thickness, thickness, from.distance(to)) / 100.0,
            };
            looks.owners.push(owner);
            meshes.push(MeshInstance {
                material: looks.material(world, joint.material),
                color: joint.color.to_vec3(),
                roughness: 0.85,
                moves: true,
                outlined: looks.outlined.contains(&owner),
                ..MeshInstance::new(number(i), looks.mesh(world, "Cylinder".into()), piece)
            });
        }
    }
    let effects = world.components_of_type::<Particles>().filter(|(.., particles)| particles.visible);
    let effects = effects.filter_map(|(id, _, particles)| {
        Some(EffectInstance {
            id: id.to_bits(),
            effect: looks.effect(world, particles.effect)?,
            transform: world.component_transform(id),
            tint: particles.tint.to_vec3(),
            time: particles.time(),
            emitted: particles.emitted(),
            start: particles.starts(),
        })
    });
    let effects = effects.collect();
    let bulbs = world.components_of_type::<PointLightComponent>().filter(|(.., light)| light.visible);
    let bulbs = bulbs.map(|(id, _, light)| Lamp {
        location: world.component_transform(id).translation,
        color: light.color.to_vec3() * light.intensity,
        radius: light.attenuation_radius,
        size: light.source_radius,
        cone: None,
        haze: light.volumetric_scattering_intensity,
    });
    let spots = world.components_of_type::<SpotLightComponent>().filter(|(.., light)| light.visible);
    let spots = spots.map(|(id, _, light)| {
        let place = world.component_transform(id);
        let (inner, outer) = (light.inner_cone_angle, light.outer_cone_angle);
        Lamp {
            location: place.translation,
            color: light.color.to_vec3() * light.intensity,
            radius: light.attenuation_radius,
            size: light.source_radius,
            cone: Some(Cone { direction: place.forward(), inner, outer }),
            haze: light.volumetric_scattering_intensity,
        }
    });
    // Those that are turned off need no work.
    let lights = bulbs.chain(spots).filter(|lamp| lamp.color.max_element() > 0.0);
    RenderScene {
        view: View { location: camera.location, rotation: camera.rotation, field_of_view: camera.field_of_view },
        time: world.time() as f32,
        still: looks.still.groups().map(|(group, _)| group.clone()).collect(),
        meshes,
        fields,
        effects,
        lights: lights.collect(),
        sun: world.components_of_type::<DirectionalLightComponent>().next().map(|(id, _, light)| Sun {
            direction: world.component_transform(id).forward(),
            color: light.color.to_vec3() * light.intensity,
            angle: light.source_angle,
            shadow_distance: light.shadow_distance,
            haze: light.volumetric_scattering_intensity,
        }),
        sky: world.components_of_type::<SkyAtmosphereComponent>().next().map(|(_, _, sky)| Sky {
            luminance: sky.luminance,
            fog_density: sky.fog_density,
            fog_falloff: sky.fog_height_falloff,
            fog_reach: sky.volumetric_fog.then_some(sky.volumetric_fog_distance),
            stars: sky.stars,
            fog_spread: sky.fog_scattering_distribution,
            ground_albedo: sky.ground_albedo.to_vec3(),
        }),
        post: world.components_of_type::<PostProcess>().next().map_or_else(Post::default, |(_, _, post)| Post {
            exposure: post.exposure_compensation,
            bloom: post.bloom_intensity,
            ambient_occlusion: post.ambient_occlusion,
            ray_tracing: post.ray_traced_gi,
            crimson: post.crimson,
        }),
        interface: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use ferrum_engine::{Assets, ClassRegistry, LevelAsset, Transform, Vec3};

    use super::*;

    /// Frames after which everything that does nothing is known to do nothing.
    const CALM_AND_MORE: u32 = 42;

    /// Names of the actors in each group, and of all other meshes.
    fn sorted_out(world: &World, looks: &Looks) -> (Vec<Vec<String>>, Vec<String>) {
        let names = |actors: &[ActorId]| actors.iter().map(|id| world.actor_name(*id).to_owned()).collect();
        (looks.still.groups().map(|(_, owners)| names(owners)).collect(), names(&looks.owners))
    }

    #[test]
    fn things_that_stand_still_are_described_once() {
        let level = r#"(name: "Yard", actors: [
            (class: "StaticMeshActor", name: "Floor", scale: (20, 20, 1)),
            (class: "StaticMeshActor", name: "Wall", location: (500, 0, 100)),
            (class: "StaticMeshActor", name: "Tower", location: (9000, 0, 100)),
            (class: "StaticMeshActor", name: "Door", location: (300, 0, 100), properties: {"Mesh.movable": true}),
            (class: "StaticMeshActor", name: "Crate", location: (700, 50, 200), scale: (0.5, 0.5, 0.5),
                properties: {"Mesh.simulate_physics": true}),
        ])"#;
        let level = LevelAsset::parse(level).unwrap();
        let load = || World::from_level(&level, ClassRegistry::default(), Arc::default()).unwrap();
        let mut world = load();
        world.begin_play();
        let mut looks = Looks::default();
        // Every frame, all meshes have to be in the scene, as they are now.
        let step = |world: &mut World, looks: &mut Looks, frames: u32| {
            for _ in 0..frames {
                world.tick(1.0 / 60.0);
                let scene = extract(world, looks);
                let mut seen: Vec<_> = scene.all_meshes().map(|mesh| (mesh.id, mesh.transform)).collect();
                let all = world.components_of_type::<StaticMesh>();
                let mut real: Vec<_> = all.map(|(id, ..)| (id.to_bits(), world.component_transform(id))).collect();
                seen.sort_by_key(|(id, _)| *id);
                real.sort_by_key(|(id, _)| *id);
                assert_eq!(seen, real);
                assert_eq!(looks.owners().len(), real.len());
            }
            sorted_out(world, looks)
        };
        let words = |names: &[&str]| -> Vec<String> { names.iter().map(|name| name.to_string()).collect() };
        let (near, far) = (words(&["Floor", "Wall"]), words(&["Tower"]));
        assert_eq!(step(&mut world, &mut looks, 2), (vec![near, far.clone()], words(&["Door", "Crate"])));

        // Others have to prove that they do nothing. The crate needs a while to fall.
        let (_, moving) = step(&mut world, &mut looks, CALM_AND_MORE);
        assert_eq!(moving, words(&["Crate"]));
        let (groups, moving) = step(&mut world, &mut looks, 300);
        assert_eq!((groups[0].len(), moving.len()), (4, 0), "{groups:?}, {moving:?}");
        let groups = |looks: &Looks| looks.still.groups().map(|(group, _)| Arc::as_ptr(group)).collect::<Vec<_>>();
        let before = groups(&looks);
        step(&mut world, &mut looks, 100);
        assert_eq!(groups(&looks), before, "nobody has touched anything");

        // Whatever changes leaves its group at once, and comes back later.
        let wall = world.find_actor("Wall").unwrap();
        let part = world.component_named(wall, "Mesh").unwrap();
        world.component_mut::<StaticMesh>(part.cast()).unwrap().emissive = 3.0;
        let (_, moving) = step(&mut world, &mut looks, 1);
        assert_eq!(moving, words(&["Wall"]));
        assert_eq!(groups(&looks)[1], before[1], "the tower is not concerned");
        assert!(extract(&world, &mut looks).meshes[0].emissive == 3.0);
        assert!(step(&mut world, &mut looks, CALM_AND_MORE).1.is_empty());
        let bright = |scene: RenderScene| scene.all_meshes().filter(|mesh| mesh.emissive == 3.0).count();
        assert_eq!(bright(extract(&world, &mut looks)), 1);

        // Parts follow what they are attached to.
        let door = world.find_actor("Door").unwrap();
        let handle = Transform { translation: Vec3::new(0.0, 60.0, 0.0), ..Transform::IDENTITY };
        world.add_component_of(door, "StaticMesh", "Handle", None, handle, &[]).unwrap();
        assert!(step(&mut world, &mut looks, 2 * CALM_AND_MORE).1.is_empty());
        let open = Transform { translation: Vec3::new(300.0, 0.0, 400.0), ..Transform::IDENTITY };
        world.set_actor_transform(door, open);
        assert_eq!(step(&mut world, &mut looks, 1).1, words(&["Door", "Door"]));

        // Those with a line around them are never in groups.
        looks.outlined = HashSet::from([wall]);
        assert!(step(&mut world, &mut looks, 60).1.contains(&"Wall".to_owned()));
        assert_eq!(extract(&world, &mut looks).meshes.iter().filter(|mesh| mesh.outlined).count(), 1);
        looks.outlined.clear();

        // Gone is gone, also from groups, and another world has nothing to do with this one.
        world.destroy(world.find_actor("Tower").unwrap());
        let (groups, _) = step(&mut world, &mut looks, 2);
        assert!(!groups.concat().contains(&"Tower".to_owned()), "{groups:?}");
        let mut other = load();
        assert_eq!(step(&mut other, &mut looks, 1).0[1], far);
    }

    #[test]
    fn a_landscape_can_be_seen_and_stood_on() {
        let assets = Assets::from_texts(&[
            (
                "hill.ron",
                r#"(size: (40, 40), formulas: "hill.txt", layers: [(material: "grass.ron")],
                plants: [(model: "Cube", spacing: 4, where: "right", trunk: (30, 300))])"#,
            ),
            ("hill.txt", "height = 3 + 0.1 * x\nright = x > 5"),
            ("grass.ron", "(mapping: World(size: 100))"),
        ]);
        let level = r#"(name: "Hill", actors: [
            (class: "TerrainActor", name: "Land", location: (1000, 0, 50), properties: {"Terrain.terrain": "hill.ron"}),
            (class: "StaticMeshActor", name: "Post", location: (300, 20, 50), on_ground: true),
        ])"#;
        let nowhere = LevelAsset::parse(&level.replace("(300, 20, 50)", "(-3000, 20, 50)")).unwrap();
        let error = World::from_level(&nowhere, ClassRegistry::default(), Arc::default()).map(|_| ()).unwrap_err();
        assert!(error.to_string().contains("`Post`: on_ground needs a TerrainActor"), "{error}");
        let level = LevelAsset::parse(level).unwrap();
        let world = World::from_level(&level, ClassRegistry::default(), Arc::new(assets)).unwrap();
        let down = |x: f32| world.physics.line_trace(Vec3::new(x, 11.0, 5000.0), Vec3::new(x, 11.0, -5000.0), None);
        // Ten metres to the left of its middle, where nothing grows.
        let hit = down(3.0).unwrap();
        assert!((hit.point.z - 250.3).abs() < 1.0, "{hit:?}");
        assert!(down(-1500.0).is_none(), "it ends after 20 metres");

        let scene = extract(&world, &mut Looks::default());
        assert_eq!((scene.all_meshes().count(), scene.fields.len()), (2, 1));
        assert_eq!(scene.all_meshes().filter(|m| m.mesh.materials.iter().any(|m| m.layers.is_some())).count(), 1);
        let field = &scene.fields[0].field;
        let trees: Vec<_> = field.all_squares().flat_map(|square| field.copies(square)).collect();
        assert!((25..45).contains(&trees.len()), "{} trees on 15 by 40 metres", trees.len());
        // What is placed on the ground stays there when the level is saved.
        let (height, normal) = world.ground_at(3.0, 11.0).unwrap();
        assert!((height - hit.point.z).abs() < 0.1 && normal.distance(hit.normal) < 0.01, "{height} {normal}");
        let post = world.actor_transform(world.find_actor("Post").unwrap()).translation;
        assert!((post.z - (250.0 + 30.0 + 50.0)).abs() < 0.1, "{post}");
        let saved = world.save_level();
        assert!(saved.contains(r#"name: "Post", on_ground: true, location: (300.0, 20.0, 50.0)"#), "{saved}");

        let foot = trees[0].place.translation + scene.fields[0].transform.translation;
        let side =
            world.physics.line_trace(foot + Vec3::new(-150.0, 0.0, 150.0), foot + Vec3::Z * 150.0, None).unwrap();
        assert!(side.distance > 100.0 && side.distance < 130.0, "a trunk is in the way: {side:?}");
    }
}
