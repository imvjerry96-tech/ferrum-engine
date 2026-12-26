//! Renders small scenes on the real graphics card and checks what comes out.
//! Without a graphics card the tests pass without checking anything.

use std::{f32::consts::PI, sync::Arc};

use ferrum_asset::{Assets, Field, Geometry, Layers, Material, Mesh, Placed, Skin, Texture, shape, shapes::on_sphere};
use ferrum_core::{IVec2, Mat4, Rotator, Transform, Vec3, ivec2, vec3};
use ferrum_render::{
    Capture, Cone, DebugView, EffectInstance, FieldInstance, Gpu, Grid, Lamp, MeshInstance, RenderScene, Renderer, Sky,
    StillGroup, Sun, View,
};

/// The picture size the tests render at. A busy machine can halve it with
/// FERRUM_LOW_GPU so thirty-two devices fit on one card at once.
fn size() -> [u32; 2] {
    if std::env::var_os("FERRUM_LOW_GPU").is_some() {
        [320, 180]
    } else {
        [640, 360]
    }
}

fn renderer() -> Option<Renderer> {
    match Gpu::headless() {
        Ok(gpu) => Some(Renderer::new(gpu)),
        Err(error) => {
            eprintln!("skipped: {error}");
            None
        }
    }
}

fn mesh(id: u64, shape: &str, at: Vec3, scale: Vec3, color: Vec3) -> MeshInstance {
    MeshInstance::shape(id, shape, Transform::new(at, Rotator::ZERO, scale), color)
}

fn sun(direction: Vec3) -> Sun {
    Sun { direction, color: Vec3::splat(10.0), angle: 0.54, shadow_distance: 20_000.0, haze: 1.0 }
}

/// A floor and a few shapes under a clear afternoon sky.
fn scene() -> RenderScene {
    let mut floor = mesh(1, "Cube", vec3(0.0, 0.0, -50.0), vec3(40.0, 40.0, 1.0), Vec3::splat(0.4));
    floor.grid = Grid::World;
    let mut metal = mesh(4, "Sphere", vec3(450.0, 160.0, 75.0), Vec3::splat(1.5), vec3(0.9, 0.7, 0.4));
    (metal.metallic, metal.roughness) = (1.0, 0.15);
    RenderScene {
        view: View { location: vec3(0.0, 0.0, 170.0), rotation: Rotator::new(-12.0, 0.0, 0.0), field_of_view: 80.0 },
        meshes: vec![
            floor,
            mesh(2, "Cube", vec3(500.0, -150.0, 75.0), Vec3::splat(1.5), vec3(0.8, 0.15, 0.1)),
            mesh(3, "Capsule", vec3(400.0, 0.0, 100.0), Vec3::splat(2.0), vec3(0.2, 0.4, 0.8)),
            metal,
        ],
        sun: Some(sun(Rotator::new(-40.0, 60.0, 0.0).forward())),
        sky: Some(Sky {
            luminance: 1.0,
            fog_density: 0.02,
            fog_falloff: 0.2,
            fog_reach: Some(8000.0),
            fog_spread: 0.4,
            stars: 1.0,
            ground_albedo: Vec3::splat(0.3),
        }),
        ..Default::default()
    }
}

#[test]
fn a_still_camera_renders_its_shadows_once() {
    let Some(mut renderer) = renderer() else { return };
    let mut scene = scene();
    image(&mut renderer, &scene, 2);
    let after_two = renderer.shadow_passes();
    assert_eq!(after_two, 16, "the first frame pages every cascade");
    image(&mut renderer, &scene, 2);
    assert_eq!(renderer.shadow_passes(), after_two, "a still camera does not redraw its shadow maps");
    scene.view.location += vec3(1.0, 0.0, 0.0);
    image(&mut renderer, &scene, 1);
    assert_eq!(renderer.shadow_passes(), after_two, "a step inside a page keeps the pages");
    scene.view.location += vec3(3000.0, 0.0, 0.0);
    image(&mut renderer, &scene, 1);
    let moved = renderer.shadow_passes();
    assert!(moved > after_two && moved <= after_two + 16, "crossing a page redraws its pages");
}

fn image(renderer: &mut Renderer, scene: &RenderScene, frames: u32) -> Capture {
    for _ in 0..frames {
        renderer.render(scene, size());
    }
    renderer.capture()
}

/// Average colour of a square around a point given in fractions of the image.
fn sample(image: &Capture, x: f32, y: f32) -> Vec3 {
    let (cx, cy) = ((x * image.width as f32) as u32, (y * image.height as f32) as u32);
    let mut sum = Vec3::ZERO;
    for (dx, dy) in (0..5).flat_map(|dy| (0..5).map(move |dx| (dx, dy))) {
        let at = (((cy + dy - 2) * image.width + cx + dx - 2) * 4) as usize;
        sum += Vec3::from_array([0, 1, 2].map(|c| f32::from(image.rgba[at + c])));
    }
    sum / 25.0
}

/// How much two pictures differ: on average, and the share of values that are
/// clearly not the same. 255 is white.
fn difference(a: &Capture, b: &Capture) -> (f32, f32) {
    let gaps = || a.rgba.iter().zip(&b.rgba).map(|(a, b)| a.abs_diff(*b));
    let count = a.rgba.len() as f32;
    (gaps().map(f32::from).sum::<f32>() / count, gaps().filter(|gap| *gap > 12).count() as f32 / count)
}

/// Where a point of the scene ends up in the image.
fn locate(scene: &RenderScene, point: Vec3) -> (f32, f32) {
    let offset = point - scene.view.location;
    let r = scene.view.rotation;
    let width = (scene.view.field_of_view.to_radians() * 0.5).tan() * offset.dot(r.forward());
    let height = width * size()[1] as f32 / size()[0] as f32;
    (0.5 + 0.5 * offset.dot(r.right()) / width, 0.5 - 0.5 * offset.dot(r.up()) / height)
}

fn save(image: &Capture, name: &str) {
    if let Ok(folder) = std::env::var("FERRUM_SAVE_IMAGES") {
        let path = std::path::Path::new(&folder).join(name).with_extension("ppm");
        let mut text = format!("P6 {} {} 255\n", image.width, image.height).into_bytes();
        text.extend(image.rgba.chunks(4).flat_map(|p| &p[..3]));
        std::fs::write(path, text).expect("the image can be written");
    }
}

#[test]
fn draws_a_lit_scene_with_and_without_ray_tracing() {
    let Some(mut renderer) = renderer() else { return };
    let scene = scene();
    for rays in [true, false] {
        renderer.allow_ray_tracing = rays;
        renderer.cut();
        let picture = image(&mut renderer, &scene, 40);
        save(&picture, if rays { "lit.ppm" } else { "lit_without_rays.ppm" });

        let (x, y) = locate(&scene, vec3(425.0, -150.0, 75.0));
        let cube = sample(&picture, x, y);
        assert!(cube.x > 1.5 * cube.y && cube.x > 1.5 * cube.z, "the cube is red: {cube}");
        let sky = sample(&picture, 0.1, 0.05);
        assert!(sky.z > sky.x && sky.z > 80.0, "the sky is blue: {sky}");
        let (x, y) = locate(&scene, vec3(300.0, -200.0, 0.0));
        let floor = sample(&picture, x, y);
        assert!(floor.min_element() > 70.0 && floor.max_element() < 230.0, "the floor is well exposed: {floor}");
    }
}

#[test]
fn casts_shadows_away_from_the_sun() {
    let Some(mut renderer) = renderer() else { return };
    let mut scene = scene();
    scene.meshes.truncate(1);
    let (sunny, shaded) = (vec3(500.0, -100.0, 0.0), vec3(500.0, 100.0, 0.0));
    // The sun shines along +Y and down, so a block at y = 0 shades y > 0.
    scene.sun = Some(sun(vec3(0.0, 1.0, -1.0)));
    scene.meshes.push(mesh(2, "Cube", vec3(500.0, 0.0, 100.0), vec3(1.0, 1.0, 2.0), Vec3::splat(0.5)));
    let picture = image(&mut renderer, &scene, 30);
    save(&picture, "shadow.ppm");
    let brightness = |p| {
        let (x, y) = locate(&scene, p);
        sample(&picture, x, y).element_sum() / 3.0
    };
    assert!(brightness(sunny) > 1.4 * brightness(shaded), "{} and {}", brightness(sunny), brightness(shaded));
}

#[test]
fn a_lamp_shadows_without_ray_tracing() {
    let Some(mut renderer) = renderer() else { return };
    let mut scene = scene();
    scene.meshes.truncate(1);
    (scene.sun, scene.sky) = (None, None);
    renderer.allow_ray_tracing = false;
    let from = vec3(500.0, 0.0, 300.0);
    scene.lights =
        vec![Lamp { location: from, color: Vec3::splat(120.0), radius: 3000.0, size: 5.0, cone: None, haze: 1.0 }];
    // A block hangs between the lamp and one half of the floor.
    scene.meshes.push(mesh(9, "Cube", vec3(500.0, 60.0, 150.0), Vec3::splat(1.5), Vec3::splat(0.5)));
    renderer.cut();
    let shadowed = image(&mut renderer, &scene, 30);
    save(&shadowed, "lamp_shadow.ppm");
    scene.meshes.pop();
    renderer.cut();
    let open = image(&mut renderer, &scene, 30);
    let brightness = |picture: &Capture, point: Vec3| {
        let (x, y) = locate(&scene, point);
        sample(picture, x, y).element_sum() / 3.0
    };
    let (shaded, lit) = (vec3(500.0, 100.0, 0.0), vec3(500.0, -100.0, 0.0));
    // One picture: the floor the lamp reaches is much brighter than the floor
    // its block keeps in the dark.
    let (dark, bright) = (brightness(&shadowed, shaded), brightness(&shadowed, lit));
    assert!(bright > 1.4 * dark, "{bright} and {dark}");
    // And taking the block away lets the lamp light that same floor.
    let (open_shaded, block_shaded) = (brightness(&open, shaded), brightness(&shadowed, shaded));
    assert!(open_shaded > 1.4 * block_shaded, "{open_shaded} and {block_shaded}");
}

#[test]
fn lamps_light_up_dark_rooms() {
    let Some(mut renderer) = renderer() else { return };
    let mut scene = scene();
    (scene.sun, scene.sky) = (None, None);
    let dark = image(&mut renderer, &scene, 20);
    let at = locate(&scene, vec3(300.0, 0.0, 0.0));
    assert!(sample(&dark, at.0, at.1).max_element() < 3.0, "no light, no image");
    scene.lights = vec![Lamp {
        location: vec3(300.0, 0.0, 200.0),
        color: vec3(20.0, 14.0, 8.0),
        radius: 1000.0,
        size: 5.0,
        cone: None,
        haze: 1.0,
    }];
    let lit = image(&mut renderer, &scene, 20);
    save(&lit, "lamp.ppm");
    let floor = sample(&lit, at.0, at.1);
    assert!(floor.x > 60.0 && floor.x > floor.z * 1.2, "warm light on the floor: {floor}");
}

#[test]
fn spotlights_only_shine_into_their_cone() {
    let Some(mut renderer) = renderer() else { return };
    let mut scene = scene();
    scene.meshes.truncate(1);
    (scene.sun, scene.sky) = (None, None);
    let from = vec3(500.0, 0.0, 300.0);
    let mut lamp = Lamp { location: from, color: Vec3::splat(60.0), radius: 2000.0, size: 5.0, cone: None, haze: 1.0 };
    lamp.cone = Some(Cone { direction: Vec3::NEG_Z, inner: 20.0, outer: 30.0 });
    scene.lights = vec![lamp];
    let picture = image(&mut renderer, &scene, 30);
    save(&picture, "spot.ppm");
    let brightness = |degrees: f32| {
        let at = locate(&scene, vec3(from.x, from.z * degrees.to_radians().tan(), 0.0));
        sample(&picture, at.0, at.1).x
    };
    let [middle, inside, edge, outside, far] = [0.0, 15.0, 25.0, 35.0, 45.0].map(brightness);
    // Bounced light keeps the surroundings from being entirely black.
    assert!(inside > 100.0 && inside > middle * 0.85, "{middle} {inside}");
    assert!(edge < inside * 0.85 && edge > outside * 1.5, "the edge is soft: {inside} {edge} {outside}");
    assert!(outside < inside * 0.4 && far < inside * 0.4, "{inside} {outside} {far}");
}

#[test]
fn fog_shows_beams_of_light() {
    let Some(mut renderer) = renderer() else { return };
    // Nothing but fog in the dark, and a block in the middle of the beam.
    let mut scene = scene();
    scene.sun = None;
    let sky = scene.sky.as_mut().unwrap();
    (sky.luminance, sky.fog_density) = (0.0, 0.3);
    scene.meshes = vec![mesh(2, "Cube", vec3(700.0, 0.0, 150.0), Vec3::splat(1.5), Vec3::splat(0.5))];
    let cone = Some(Cone { direction: Vec3::Y, inner: 8.0, outer: 10.0 });
    let from = vec3(700.0, -500.0, 150.0);
    scene.lights = vec![Lamp { location: from, color: Vec3::splat(200.0), radius: 3000.0, size: 4.0, cone, haze: 1.0 }];
    let picture = image(&mut renderer, &scene, 40);
    save(&picture, "beam.ppm");
    let brightness = |scene: &RenderScene, picture: &Capture, y: f32, z: f32| {
        let at = locate(scene, vec3(from.x, y, z));
        sample(picture, at.0, at.1).element_sum() / 3.0
    };
    let (beam, above) = (brightness(&scene, &picture, -200.0, 150.0), brightness(&scene, &picture, -200.0, 280.0));
    let shaded = brightness(&scene, &picture, 250.0, 150.0);
    assert!(beam > 15.0 && above < beam * 0.25, "the beam {beam}, the dark {above}");
    assert!(shaded < beam * 0.25, "behind the block {shaded}, before it {beam}");
    // The same shadow without ray tracing, walked in screen space.
    renderer.allow_ray_tracing = false;
    renderer.cut();
    let without = image(&mut renderer, &scene, 40);
    let walked = brightness(&scene, &without, 250.0, 150.0);
    assert!(walked < beam * 0.25, "the same without ray tracing: {walked}");
    renderer.allow_ray_tracing = true;
    scene.lights[0].haze = 0.0;
    let picture = image(&mut renderer, &scene, 60);
    assert!(brightness(&scene, &picture, -200.0, 150.0) < 1.0, "not every lamp has to light the fog");
}

#[test]
fn fog_is_as_bright_with_beams_as_without() {
    let Some(mut renderer) = renderer() else { return };
    let mut scene = scene();
    let sky = scene.sky.as_mut().unwrap();
    sky.fog_density = 0.2;
    // Beams of the sun are what fog without them does not have.
    scene.sun.as_mut().unwrap().haze = 0.0;
    let with = image(&mut renderer, &scene, 40);
    save(&with, "fog_with.ppm");
    scene.sky.as_mut().unwrap().fog_reach = None;
    let without = image(&mut renderer, &scene, 40);
    save(&without, "fog_without.ppm");
    for point in [vec3(500.0, 300.0, 0.0), vec3(1500.0, -500.0, 0.0), vec3(1900.0, 600.0, 0.0)] {
        let at = locate(&scene, point);
        let (a, b) = (sample(&with, at.0, at.1), sample(&without, at.0, at.1));
        assert!((a - b).abs().max_element() < 4.0, "{point}: {a} and {b}");
    }
}

#[test]
fn the_sun_draws_shadows_into_fog() {
    let Some(mut renderer) = renderer() else { return };
    let mut scene = scene();
    scene.sky.as_mut().unwrap().fog_density = 0.3;
    // The sun is on the right, and a wall there keeps it from the lower half.
    scene.sun = Some(sun(vec3(0.0, -1.0, -0.02)));
    scene.meshes = vec![mesh(2, "Cube", vec3(1000.0, 3000.0, 0.0), vec3(60.0, 1.0, 8.0), Vec3::splat(0.5))];
    scene.view.rotation = Rotator::ZERO;
    scene.view.location = vec3(0.0, 0.0, 400.0);
    let picture = image(&mut renderer, &scene, 40);
    save(&picture, "shafts.ppm");
    let row = |y: f32| sample(&picture, 0.5, y).element_sum() / 3.0;
    let (above, below) = (row(0.25), row(0.75));
    assert!(above > below * 1.15, "in the sun {above}, in the shade {below}");
}

#[test]
fn stars_come_out_at_night() {
    let Some(mut renderer) = renderer() else { return };
    let mut scene = scene();
    scene.meshes.truncate(1);
    scene.view.rotation = Rotator::new(50.0, 0.0, 0.0);
    // How many pixels are much brighter than the one four to the left.
    let mut stars = |scene: &RenderScene, name: &str| {
        renderer.cut();
        let picture = image(&mut renderer, scene, 20);
        save(&picture, name);
        let green: Vec<_> = picture.rgba.iter().skip(1).step_by(4).map(|value| i32::from(*value)).collect();
        let rows = green.chunks(size()[0] as usize);
        rows.flat_map(|row| row.windows(5)).filter(|pixels| pixels[4] > pixels[0] + 25).count()
    };
    assert_eq!(stars(&scene, "stars_by_day.ppm"), 0);
    // The moon.
    (scene.sun.as_mut().unwrap().color, scene.post.exposure) = (vec3(0.6, 0.75, 1.0) * 0.3, 2.5);
    let count = stars(&scene, "stars.ppm");
    assert!((60..4000).contains(&count), "{count}");
    scene.sky.as_mut().unwrap().stars = 0.0;
    assert_eq!(stars(&scene, "no_stars.ppm"), 0);
}

#[test]
fn debug_views_show_the_raw_buffers() {
    let Some(mut renderer) = renderer() else { return };
    let scene = scene();
    renderer.debug_view = DebugView::BaseColor;
    let picture = image(&mut renderer, &scene, 2);
    let at = locate(&scene, vec3(425.0, -150.0, 75.0));
    // 0.8, 0.15, 0.1 converted to sRGB
    assert!(sample(&picture, at.0, at.1).distance(vec3(231.0, 108.0, 89.0)) < 4.0);

    renderer.debug_view = DebugView::Normal;
    let normals = image(&mut renderer, &scene, 2);
    // The cube's front faces -X, which is stored as (0, 0.5, 0.5).
    assert!(sample(&normals, at.0, at.1).distance(vec3(0.0, 188.0, 188.0)) < 4.0);
    for view in DebugView::ALL {
        renderer.debug_view = view;
        save(&image(&mut renderer, &scene, 20), &format!("view_{view:?}.ppm"));
    }
}

const BRICKS: &str = "
    size = 256
    b = bricks(4, 8, 0.06)
    height = b
    color = mix(#404040, #c03020, b)
    roughness = mix(0.9, 0.6, b)
";

#[test]
fn surfaces_show_their_textures() {
    let Some(mut renderer) = renderer() else { return };
    let assets = Assets::from_texts(&[
        ("textures/bricks.txt", BRICKS),
        ("materials/wall.ron", "(texture: Some(\"textures/bricks.txt\"), mapping: World(size: 200.0))"),
        (
            "materials/fence.ron",
            "(base_color: \"#20c040\", texture: Some(\"textures/fence.txt\"), blend: Masked, two_sided: true)",
        ),
        ("textures/fence.txt", "size = 64\ncolor = #ffffff\nopacity = fract(u * 2) > 0.5"),
        ("materials/half.ron", "(shader: Some(\"materials/half.wgsl\"), parameters: [0.0, 0.0, 1.0])"),
        (
            "materials/half.wgsl",
            "fn surface(s: Surface, place: Place) -> Surface {
                 var out = s;
                 out.color = select(vec3f(1.0, 0.0, 0.0), place.parameters[0].xyz, place.uv.x > 0.5);
                 return out;
             }",
        ),
    ]);
    let mut scene = scene();
    scene.meshes.truncate(1);
    let mut wall = mesh(2, "Cube", vec3(600.0, 0.0, 150.0), vec3(1.0, 9.0, 3.0), Vec3::ONE);
    wall.material = Some(assets.material("materials/wall.ron").unwrap());
    // Leaning a little, or the grid of pixels would hide mistakes at its edges.
    let mut fence = mesh(3, "Plane", vec3(400.0, -150.0, 100.0), Vec3::ONE, Vec3::ONE);
    fence.transform.rotation = Rotator::new(88.0, 0.0, 0.0).to_quat();
    fence.material = Some(assets.material("materials/fence.ron").unwrap());
    let mut half = mesh(4, "Cube", vec3(400.0, 150.0, 100.0), vec3(0.5, 1.0, 1.0), Vec3::ONE);
    half.material = Some(assets.material("materials/half.ron").unwrap());
    scene.meshes.extend([wall, fence, half]);
    save(&image(&mut renderer, &scene, 40), "textures.ppm");

    renderer.debug_view = DebugView::BaseColor;
    let picture = image(&mut renderer, &scene, 2);
    save(&picture, "textures_color.ppm");
    let color = |renderer: &Capture, at: Vec3| {
        let (x, y) = locate(&scene, at);
        sample(renderer, x, y)
    };
    let brick = color(&picture, vec3(550.0, 0.0, 240.0));
    assert!(brick.x > 1.5 * brick.y, "bricks are red: {brick}");
    let (post, gap) = (color(&picture, vec3(400.0, -150.0, 137.0)), color(&picture, vec3(400.0, -150.0, 112.0)));
    assert!(post.y > 1.5 * post.x && gap.x > gap.y, "the wall shows through the fence: {post} and {gap}");
    let halves = [130.0, 170.0].map(|y| color(&picture, vec3(375.0, y, 100.0)));
    // The picture is not mirrored either: blue is the right half.
    assert!(halves[0].x > 240.0 && halves[1].z > 240.0, "code of the material picks the colour: {halves:?}");
}

/// How much brightness changes from one pixel to the next: less when blurred.
fn sharpness(image: &Capture) -> f32 {
    let row = image.width as usize * 4;
    let steps = || image.rgba.iter().zip(&image.rgba[4..]).chain(image.rgba.iter().zip(&image.rgba[row..]));
    steps().map(|(a, b)| f32::from(a.abs_diff(*b))).sum::<f32>() / steps().count() as f32
}

/// Twice as large, with everything in between interpolated.
fn enlarged(image: &Capture) -> Capture {
    let at = |x: i32, y: i32, c: usize| {
        let (x, y) = (x.clamp(0, image.width as i32 - 1), y.clamp(0, image.height as i32 - 1));
        f32::from(image.rgba[(y as usize * image.width as usize + x as usize) * 4 + c])
    };
    let (width, height) = (image.width * 2, image.height * 2);
    let mut rgba = Vec::new();
    for (y, x) in (0..height).flat_map(|y| (0..width).map(move |x| (y, x))) {
        let place = [x, y].map(|n| n as f32 * 0.5 - 0.25);
        let [left, top] = place.map(|n| n.floor() as i32);
        let [right, below] = place.map(|n| n - n.floor());
        rgba.extend((0..4).map(|c| {
            let row = |y: i32| at(left, y, c) * (1.0 - right) + at(left + 1, y, c) * right;
            (row(top) * (1.0 - below) + row(top + 1) * below).round() as u8
        }));
    }
    Capture { width, height, rgba }
}

#[test]
fn times_can_be_asked_for_without_waiting() {
    let Some(mut renderer) = renderer() else { return };
    let scene = scene();
    renderer.render(&scene, size());
    let passes = |times: &[(&'static str, f32)]| times.iter().map(|(pass, _)| *pass).collect::<Vec<_>>();
    let expected = passes(&renderer.gpu_times());
    if expected.is_empty() {
        return;
    }
    let mut lately = passes(renderer.gpu_times_lately());
    assert!(lately.is_empty(), "nobody has asked before");
    // A slow card may be busy with all the other tests.
    let asked = std::time::Instant::now();
    while lately.is_empty() && asked.elapsed().as_secs() < 60 {
        std::thread::sleep(std::time::Duration::from_millis(2));
        lately = passes(renderer.gpu_times_lately());
    }
    assert_eq!(lately, expected);
}

#[test]
fn half_the_pixels_make_nearly_the_same_image() {
    let Some(mut renderer) = renderer() else { return };
    let assets = Assets::from_texts(&[
        ("textures/bricks.txt", BRICKS),
        ("materials/wall.ron", "(texture: Some(\"textures/bricks.txt\"), mapping: World(size: 200.0))"),
    ]);
    let mut scene = scene();
    let mut wall = mesh(5, "Cube", vec3(900.0, 0.0, 150.0), vec3(1.0, 20.0, 3.0), Vec3::ONE);
    wall.material = Some(assets.material("materials/wall.ron").unwrap());
    scene.meshes.push(wall);
    // Thin, so that a single image with few pixels misses parts of them.
    let rail = |i: u32| {
        mesh(
            10 + u64::from(i),
            "Cylinder",
            vec3(700.0, i as f32 * 40.0 - 400.0, 90.0),
            vec3(0.03, 0.03, 1.8),
            Vec3::ONE,
        )
    };
    scene.meshes.extend((0..20).map(rail));
    // First at rest, then after going sideways for a while.
    for speed in [0.0, 3.0] {
        let mut film = |share: f32, size: [u32; 2], name: &str| {
            renderer.resolution = share;
            renderer.cut();
            let mut scene = scene.clone();
            for _ in 0..90 {
                scene.view.location.y += speed;
                renderer.render(&scene, size);
            }
            let picture = renderer.capture();
            save(&picture, &format!("resolution_{name}_{speed}.ppm"));
            picture
        };
        let half = size().map(|s| s / 2);
        let complete = film(1.0, size(), "complete");
        let filled_in = film(0.5, size(), "half");
        let simple = enlarged(&film(1.0, half, "small"));
        assert_eq!((renderer.drawn_size(size()), [filled_in.width, filled_in.height]), (size(), size()));
        renderer.resolution = 0.5;
        assert_eq!(renderer.drawn_size(size()), half);

        let (gap, simple_gap) = (difference(&complete, &filled_in).0, difference(&complete, &simple).0);
        assert!(gap < 0.65 * simple_gap, "going {speed}: off by {gap}, simply enlarged by {simple_gap}");
        let [sharp, simple_sharp] = [&filled_in, &simple].map(sharpness);
        assert!(sharp > 1.3 * simple_sharp, "going {speed}: {sharp}, simply enlarged {simple_sharp}");
    }
    // Large images get fewer pixels than they show, unless somebody wants more.
    renderer.resolution = 0.0;
    let sizes = [[1920, 1080], [3840, 2160], [7680, 4320]].map(|size| renderer.drawn_size(size));
    assert_eq!(sizes, [[1920, 1080], [2560, 1440], [3840, 2160]]);
}

/// Beams of 50 cm with dark gaps of 50 cm between them, 40 cm deep, seen from
/// the side. Returns how much of the dark ground is in sight.
fn dark_share(renderer: &mut Renderer, depth: f32, relief: Option<f32>) -> f32 {
    let beams = "size = 256\nrelief = 0.4\ntop = smoothstep(0.24, 0.26, abs(fract(u) - 0.5))\nheight = top\ncolor = rgb(top, top, top) + 0.02\nroughness = 1";
    let material = format!("(texture: \"textures/beams.txt\", mapping: Uv(repeat: (6, 6)), depth: {depth})");
    let relief = relief.map_or("None".to_owned(), |step| format!("{step:?}"));
    let part = format!("(shape: Sheet(size: (600, 600)), material: \"materials/beams.ron\", relief: {relief})");
    let assets = Assets::from_texts(&[
        ("textures/beams.txt", beams),
        ("materials/beams.ron", &material),
        ("models/ground.ron", &format!("(parts: [{part}])")),
    ]);
    let ground = assets.mesh("models/ground.ron").unwrap();
    let mut scene = scene();
    scene.view =
        View { location: vec3(-300.0, 0.0, 300.0), rotation: Rotator::new(-45.0, 0.0, 0.0), field_of_view: 40.0 };
    scene.sun = None;
    scene.meshes = vec![MeshInstance::new(9, ground, Transform::IDENTITY)];
    renderer.debug_view = DebugView::BaseColor;
    renderer.cut();
    let picture = image(renderer, &scene, 24);
    save(&picture, &format!("beams_{depth}_{relief}.ppm"));
    renderer.debug_view = DebugView::Lit;
    let row = size()[0] as usize * size()[1] as usize / 2;
    // A band of whole beams in the middle of the image.
    let shades = picture.rgba[(row - 60 * size()[0] as usize) * 4..(row + 60 * size()[0] as usize) * 4].as_chunks::<4>().0;
    shades.iter().filter(|pixel| pixel[0] < 128).count() as f32 / shades.len() as f32
}

#[test]
fn hollows_in_pictures_look_like_real_ones() {
    let Some(mut renderer) = renderer() else { return };
    // These ratios are tuned for the full-size picture.
    if std::env::var_os("FERRUM_LOW_GPU").is_some() {
        return;
    }
    let flat = dark_share(&mut renderer, 0.0, None);
    let deep = dark_share(&mut renderer, 1.0, None);
    let carved = dark_share(&mut renderer, 1.0, Some(2.0));
    assert!((0.3..0.6).contains(&flat), "without depth, about half of it is dark: {flat}");
    // Seen at 45 degrees, beams hide 40 cm of the ground behind them.
    assert!((0.03..0.25).contains(&deep), "{deep}");
    assert!((deep - carved).abs() < 0.05, "{deep} as a picture, {carved} with real triangles");
}

#[test]
fn layers_share_one_surface() {
    let Some(mut renderer) = renderer() else { return };
    let assets = Assets::from_texts(&[
        ("grass.ron", "(base_color: \"#20a030\", mapping: World(size: 100))"),
        ("stones.ron", "(base_color: \"#c02020\", texture: \"stones.txt\", mapping: World(size: 100))"),
        // Half of the ground stands out, the other half lies low.
        ("stones.txt", "size = 64\nheight = u > 0.5"),
    ]);
    // Grass alone, both alike, stones alone.
    let weights: Vec<u8> =
        (0..64).flat_map(|i| [[255, 0, 0, 0], [128, 128, 0, 0], [0, 255, 0, 0]][(i % 8) / 3]).collect();
    let materials = ["grass.ron", "stones.ron"].map(|name| assets.material(name).unwrap()).to_vec();
    let weights = Some(Arc::new(Texture::new("weights", false, 8, 8, weights)));
    let layers = Some(Layers { materials, weights: [weights, None], shape: None });
    let mut scene = scene();
    scene.meshes.truncate(1);
    let mut ground = mesh(2, "Plane", vec3(500.0, 0.0, 5.0), vec3(8.0, 8.0, 1.0), Vec3::ONE);
    ground.material = Some(Arc::new(Material { layers, ..Material::default() }));
    scene.meshes.push(ground);
    save(&image(&mut renderer, &scene, 20), "layers.ppm");
    renderer.debug_view = DebugView::BaseColor;
    let picture = image(&mut renderer, &scene, 4);
    save(&picture, "layers_color.ppm");
    let ends = [250.0, 850.0].map(|x| color_at(&picture, &scene, vec3(x, 10.0, 5.0)));
    assert!(ends[0].y > ends[0].x * 2.0 && ends[1].x > ends[1].y * 2.0, "one at each end: {ends:?}");
    let across: Vec<Vec3> =
        (0..20).map(|i| color_at(&picture, &scene, vec3(480.0, i as f32 * 5.0 - 40.0, 5.0))).collect();
    let green = across.iter().filter(|c| c.y > c.x * 1.5).count();
    let red = across.iter().filter(|c| c.x > c.y * 1.5).count();
    assert!(green > 3 && red > 3, "stones stick out of the grass in the middle: {across:?}");
}

/// One small block in every square metre.
fn blocks(reach: f32) -> Arc<Field> {
    let mut field = Field::new(shape("Cube").unwrap(), 400.0, [IVec2::splat(-20), IVec2::splat(20)], |square| {
        let place = |i: i32| (square * 4 + ivec2(i % 4, i / 4)).as_vec2() * 100.0;
        let at = |i| Transform::at(place(i).extend(15.0)).with_scale(Vec3::splat(0.3));
        (0..16).map(|i| Placed { place: at(i), tint: vec3(0.1, 0.7, 0.1) }).collect()
    });
    field.reach = reach;
    Arc::new(field)
}

#[test]
fn fields_are_there_where_the_camera_is() {
    let Some(mut renderer) = renderer() else { return };
    let mut scene = scene();
    scene.meshes.truncate(1);
    scene.view.location = vec3(-1500.0, 50.0, 250.0);
    let ground = image(&mut renderer, &scene, 3);
    let empty = renderer.clusters_drawn()[0];
    scene.fields =
        vec![FieldInstance { id: 9, field: blocks(f32::INFINITY), transform: Transform::IDENTITY, cast_shadow: true }];
    renderer.cut();
    let first = image(&mut renderer, &scene, 1);
    let all = renderer.clusters_drawn();
    let greener = |picture: &Capture| {
        let pixels = picture.rgba.chunks(4).zip(ground.rgba.chunks(4));
        pixels.filter(|(p, before)| p[1] > p[0].max(p[2]) + 20 && p[1].abs_diff(before[1]) > 5).count()
    };
    assert!(all[0] > empty + 1000 && all[1] > 1000 && greener(&first) > 20_000, "{all:?}, {}", greener(&first));
    save(&image(&mut renderer, &scene, 30), "field.ppm");

    // Those with a limited reach follow the camera, and shrink on the way out.
    scene.fields[0].field = blocks(800.0);
    renderer.cut();
    let near = image(&mut renderer, &scene, 30);
    save(&near, "field_near.ppm");
    let drawn = renderer.clusters_drawn()[0];
    assert!(drawn > empty + 20 && drawn < 200, "{drawn} of {} are within 8 metres", all[0]);
    scene.view.location.x += 2000.0;
    let moved = image(&mut renderer, &scene, 30);
    let after = renderer.clusters_drawn()[0];
    assert!(after > empty + 20 && after.abs_diff(drawn) < 40, "{after} are there after walking 20 metres, not {drawn}");
    let again = greener(&moved) as f32 / greener(&near) as f32;
    assert!((0.7..1.4).contains(&again), "it looks the same everywhere: {again}");

    // And gone when the field is.
    scene.fields.clear();
    image(&mut renderer, &scene, 2);
    assert!(renderer.clusters_drawn()[0] <= empty + 2);
}

#[test]
fn far_away_meshes_take_fewer_triangles() {
    let Some(mut renderer) = renderer() else { return };
    // Half a million triangles, with bumps.
    let mut ball = Geometry::default();
    ball.surface(700, 360, |p| {
        let n = on_sphere(p.x, p.y * PI);
        (n * (100.0 + 3.0 * (p.x * 30.0 * PI).sin() * (p.y * 60.0).sin()), n)
    });
    ball.points.iter_mut().for_each(|p| p.normal = Vec3::ZERO);
    let ball = Arc::new(Mesh::build("ball", vec![ball], vec![Material::plain()], None));
    assert!(ball.triangle_count() > 50_000);
    let mut scene = scene();
    scene.meshes.truncate(1);
    let mut drawn = Vec::new();
    for distance in [220.0, 1000.0, 5000.0, 50_000.0] {
        scene.meshes.truncate(1);
        let at = Transform::new(vec3(distance, 0.0, 150.0), Rotator::ZERO, Vec3::ONE);
        scene.meshes.push(MeshInstance { color: Vec3::splat(0.6), ..MeshInstance::new(2, ball.clone(), at) });
        renderer.cut();
        save(&image(&mut renderer, &scene, 10), &format!("detail_{distance}.ppm"));
        drawn.push(renderer.clusters_drawn()[0]);
    }
    assert!(drawn[0] > 100 && drawn[1] * 3 < drawn[0] && drawn[2] * 3 < drawn[1] && drawn[3] <= 3, "{drawn:?}");
}

#[test]
fn hidden_things_are_not_drawn() {
    let Some(mut renderer) = renderer() else { return };
    let mut scene = scene();
    scene.meshes.truncate(1);
    for i in 0..400 {
        let at = vec3(1500.0 + (i / 20) as f32 * 60.0, (i % 20) as f32 * 60.0 - 600.0, 50.0);
        scene.meshes.push(mesh(10 + i, "Cube", at, Vec3::splat(0.4), vec3(0.2, 0.6, 0.2)));
    }
    image(&mut renderer, &scene, 5);
    let open = renderer.clusters_drawn()[0];
    assert!(open > 300, "{open} of 400 are in view");
    scene.meshes.push(mesh(2, "Cube", vec3(600.0, 0.0, 300.0), vec3(1.0, 20.0, 8.0), Vec3::splat(0.5)));
    let walled = image(&mut renderer, &scene, 5);
    let behind_wall = renderer.clusters_drawn()[0];
    assert!(behind_wall < 30, "{behind_wall} clusters behind a wall");

    // When the wall goes away, everything has to be back at once.
    scene.meshes.pop();
    renderer.debug_view = DebugView::BaseColor;
    let after = image(&mut renderer, &scene, 1);
    renderer.cut();
    let fresh = image(&mut renderer, &scene, 1);
    let differences = after.rgba.iter().zip(&fresh.rgba).filter(|(a, b)| a.abs_diff(**b) > 40).count();
    assert!(differences < 2000, "{differences} values differ");
    save(&walled, "wall.ppm");
}

#[test]
fn skeletons_bend_meshes() {
    let Some(mut renderer) = renderer() else { return };
    let assets = Assets::from_texts(&[(
        "models/tube.ron",
        "(
            joints: [(name: \"root\"), (name: \"middle\", parent: \"root\", at: (0, 0, 100))],
            parts: [
                (shape: Capsule(radius: 15, height: 200), at: (0, 0, 100), bend: [\"root\", \"middle\"]),
            ],
        )",
    )]);
    let model = assets.model("models/tube.ron").unwrap();
    let skeleton = model.mesh.skeleton.clone().unwrap();
    let mut pose = skeleton.rest_pose();
    let mut scene = scene();
    scene.meshes.truncate(1);
    let at = Transform::new(vec3(500.0, 0.0, 0.0), Rotator::ZERO, Vec3::ONE);
    scene.meshes.push(MeshInstance { color: vec3(0.9, 0.1, 0.1), ..MeshInstance::new(2, model.mesh.clone(), at) });
    renderer.debug_view = DebugView::BaseColor;
    let is_there = |picture: &Capture, scene: &RenderScene, point: Vec3| {
        let (x, y) = locate(scene, point);
        let color = sample(picture, x, y);
        color.x > 2.0 * color.y
    };
    let (straight, sideways) = (vec3(500.0, 0.0, 180.0), vec3(500.0, 70.0, 100.0));
    scene.meshes[1].pose = skeleton.skinning(&pose);
    let picture = image(&mut renderer, &scene, 2);
    assert!(is_there(&picture, &scene, straight) && !is_there(&picture, &scene, sideways));

    let middle = skeleton.find("middle").unwrap();
    pose.0[middle].rotation = Rotator::new(0.0, 0.0, 90.0).to_quat();
    scene.meshes[1].pose = skeleton.skinning(&pose);
    let picture = image(&mut renderer, &scene, 2);
    save(&picture, "bent.ppm");
    assert!(!is_there(&picture, &scene, straight) && is_there(&picture, &scene, sideways));
    renderer.debug_view = DebugView::Lit;
    save(&image(&mut renderer, &scene, 30), "bent_lit.ppm");
}

/// A long ball with a joint in the middle, how it is bent there, and a statue
/// of what that looks like.
fn bending() -> (Arc<Mesh>, Vec<Mat4>, Arc<Mesh>) {
    let assets = Assets::from_texts(&[(
        "models/tube.ron",
        "(
            joints: [(name: \"root\"), (name: \"middle\", parent: \"root\", at: (0, 0, 100))],
            parts: [(shape: Capsule(radius: 15, height: 200), at: (0, 0, 100), bend: [\"root\", \"middle\"])],
        )",
    )]);
    let skeleton = assets.model("models/tube.ron").unwrap().mesh.skeleton.clone().unwrap();
    let mut pose = skeleton.rest_pose();
    pose.0[skeleton.find("middle").unwrap()].rotation = Rotator::new(0.0, 0.0, 80.0).to_quat();
    let pose = skeleton.skinning(&pose);

    let mut limb = Geometry::default();
    limb.surface(48, 64, |p| {
        let n = on_sphere(p.x, p.y * PI);
        (n * vec3(20.0, 20.0, 100.0) + Vec3::Z * 100.0, (n / vec3(20.0, 20.0, 100.0)).normalize())
    });
    let upper = |height: f32| ((height - 70.0) / 60.0).clamp(0.0, 1.0);
    let skin = |height: f32| Skin { joints: [0, 1, 0, 0], weights: [1.0 - upper(height), upper(height), 0.0, 0.0] };
    let mut statue = limb.clone();
    for point in &mut statue.points {
        let bend = pose[0] * (1.0 - upper(point.position.z)) + pose[1] * upper(point.position.z);
        point.position = bend.transform_point3(point.position);
        point.normal = bend.transform_vector3(point.normal).normalize();
        let tangent = bend.transform_vector3(point.tangent.truncate()).normalize_or_zero();
        point.tangent = tangent.extend(point.tangent.w);
    }
    limb.skin = limb.points.iter().map(|point| skin(point.position.z)).collect();
    let limb = Mesh::build("limb", vec![limb], vec![Material::plain()], Some(skeleton));
    let statue = Mesh::build("statue", vec![statue], vec![Material::plain()], None);
    (Arc::new(limb), pose, Arc::new(statue))
}

#[test]
fn bent_bodies_look_like_statues_of_them() {
    let (Some(mut one), Some(mut other)) = (renderer(), renderer()) else { return };
    // These ratios are tuned for the full-size picture.
    if std::env::var_os("FERRUM_LOW_GPU").is_some() {
        return;
    }
    let (limb, pose, statue) = bending();
    for rays in [true, false] {
        let mut scene = scene();
        // They throw shadows, and the ball of metal shows them once more.
        let places = [(500.0, -30.0), (400.0, 210.0), (640.0, 150.0)];
        let place = |(x, y): (f32, f32)| Transform::new(vec3(x, y, 0.0), Rotator::new(0.0, 30.0, 0.0), Vec3::ONE);
        scene.meshes.retain(|mesh| mesh.id != 3);
        let put = |scene: &RenderScene, mesh: &Arc<Mesh>, pose: &[Mat4]| {
            let mut scene = scene.clone();
            for (i, at) in places.into_iter().enumerate() {
                let item = MeshInstance::new(10 + i as u64, mesh.clone(), place(at));
                scene.meshes.push(MeshInstance { color: vec3(0.7, 0.2, 0.1), pose: pose.to_vec(), ..item });
            }
            scene
        };
        let images = [(&mut one, put(&scene, &limb, &pose)), (&mut other, put(&scene, &statue, &[]))];
        let [bent, solid] = images.map(|(renderer, scene)| {
            renderer.allow_ray_tracing = rays;
            renderer.cut();
            image(renderer, &scene, 24)
        });
        save(&bent, if rays { "body" } else { "body_without_rays" });
        save(&solid, if rays { "statue" } else { "statue_without_rays" });
        let (average, clearly) = difference(&bent, &solid);
        assert!(average < 0.3 && clearly < 0.003, "with rays: {rays}: {average}, {clearly} of all values");
    }
}

/// Bodies that walk by moving their joints leave the same traces in the image
/// as those that are moved as a whole.
#[test]
fn bent_bodies_know_where_they_were() {
    let (Some(mut one), Some(mut other)) = (renderer(), renderer()) else { return };
    let (limb, pose, _) = bending();
    let mut scene = scene();
    scene.meshes.truncate(1);
    let at = Transform::new(vec3(400.0, -200.0, 0.0), Rotator::ZERO, Vec3::ONE);
    let body = MeshInstance { color: vec3(0.7, 0.2, 0.1), moves: true, ..MeshInstance::new(2, limb, at) };
    scene.meshes.push(body);
    let mut images = [None, None];
    for step in 0..24 {
        let way = Vec3::Y * step as f32 * 9.0;
        for (i, renderer) in [&mut one, &mut other].into_iter().enumerate() {
            let body = scene.meshes.last_mut().unwrap();
            body.pose = pose.clone();
            body.transform = at;
            if i == 0 {
                body.pose.iter_mut().for_each(|joint| *joint = Mat4::from_translation(way) * *joint);
            } else {
                body.transform.translation += way;
            }
            images[i] = Some(image(renderer, &scene, 1));
        }
    }
    let [Some(walked), Some(carried)] = images else { unreachable!() };
    save(&walked, "walked");
    save(&carried, "carried");
    let (average, clearly) = difference(&walked, &carried);
    assert!(average < 0.2 && clearly < 0.002, "{average}, {clearly} of all values");
}

/// What stands still is described once, in groups. That must not change a thing.
#[test]
fn groups_look_like_their_parts() {
    let (Some(mut one), Some(mut other)) = (renderer(), renderer()) else { return };
    let assets = Assets::from_texts(&[(
        "red.ron",
        r##"(blend: Translucent, base_color: "#ff2010", opacity: 0.4, roughness: 0.05)"##,
    )]);
    let mut plain = scene();
    plain.meshes.push(MeshInstance {
        material: Some(assets.material("red.ron").unwrap()),
        ..mesh(5, "Cube", vec3(330.0, 90.0, 90.0), vec3(0.02, 1.0, 1.6), Vec3::ONE)
    });
    for rays in [true, false] {
        let mut grouped = plain.clone();
        let rest = grouped.meshes.split_off(1);
        let (first, second) = rest.split_at(2);
        grouped.still = [first, second].map(|part| Arc::new(StillGroup::new(part.to_vec()))).to_vec();
        assert_eq!(grouped.all_meshes().count(), plain.meshes.len());
        let mut compare = |plain: &RenderScene, grouped: &RenderScene, what: &str| {
            let images = [(&mut one, plain), (&mut other, grouped)].map(|(renderer, scene)| {
                renderer.allow_ray_tracing = rays;
                image(renderer, scene, 20)
            });
            save(&images[0], &format!("plain_{what}_{rays}"));
            save(&images[1], &format!("grouped_{what}_{rays}"));
            let (average, clearly) = difference(&images[0], &images[1]);
            assert!(average < 0.3 && clearly < 0.003, "{what}, rays {rays}: {average}, {clearly} of all values");
        };
        compare(&plain, &grouped, "first");

        // One of them changes, so there is a new group instead of the old one.
        let mut moved = plain.clone();
        moved.meshes[3].transform.translation.y -= 120.0;
        moved.meshes[3].color = vec3(0.2, 0.9, 0.3);
        grouped.still[1] = Arc::new(StillGroup::new(moved.meshes[3..].to_vec()));
        compare(&moved, &grouped, "changed");

        // And one group goes away.
        moved.meshes.drain(1..3);
        grouped.still.remove(0);
        compare(&moved, &grouped, "fewer");
    }
}

#[test]
fn mirrored_objects_are_not_inside_out() {
    let Some(mut renderer) = renderer() else { return };
    let mut scene = scene();
    scene.meshes.truncate(1);
    scene.meshes.push(mesh(2, "Cube", vec3(400.0, 0.0, 100.0), vec3(1.0, 1.0, -1.0), Vec3::splat(0.5)));
    renderer.debug_view = DebugView::Normal;
    let picture = image(&mut renderer, &scene, 2);
    let (x, y) = locate(&scene, vec3(350.0, 0.0, 100.0));
    assert!(sample(&picture, x, y).distance(vec3(0.0, 188.0, 188.0)) < 4.0);
}

fn color_at(picture: &Capture, scene: &RenderScene, point: Vec3) -> Vec3 {
    let (x, y) = locate(scene, point);
    sample(picture, x, y)
}

#[test]
fn light_takes_on_the_colour_of_glass() {
    let Some(mut renderer) = renderer() else { return };
    let assets = Assets::from_texts(&[
        ("red.ron", r##"(blend: Translucent, base_color: "#ff2010", opacity: 0.4, roughness: 0.05)"##),
        ("green.ron", r##"(blend: Translucent, base_color: "#10ff20", opacity: 0.4, roughness: 0.05)"##),
        ("lens.ron", "(blend: Translucent, opacity: 0.0, roughness: 0.0, refraction: 1.5)"),
        (
            "water.ron",
            r##"(blend: Translucent, base_color: "#30a0a0", opacity: 0, roughness: 0.05, refraction: 1.33,
                absorption: 200)"##,
        ),
    ]);
    let pane = |id, y: f32, x: f32, material: &str| MeshInstance {
        material: Some(assets.material(material).unwrap()),
        ..mesh(id, "Cube", vec3(x, y, 110.0), vec3(0.02, 1.2, 1.6), Vec3::ONE)
    };
    for rays in [true, false] {
        renderer.allow_ray_tracing = rays;
        renderer.cut();
        let mut scene = scene();
        scene.meshes.truncate(1);
        scene.meshes.push(mesh(2, "Cube", vec3(700.0, 0.0, 150.0), vec3(1.0, 12.0, 3.0), Vec3::splat(0.7)));
        scene.meshes.push(mesh(3, "Cube", vec3(500.0, 210.0, 50.0), vec3(1.0, 1.0, 1.0), Vec3::splat(0.7)));
        let bare = image(&mut renderer, &scene, 40);
        // Alone, behind one another in both orders, and behind something solid.
        scene.meshes.extend([
            pane(10, -130.0, 400.0, "red.ron"),
            pane(11, 0.0, 400.0, "red.ron"),
            pane(12, 0.0, 450.0, "green.ron"),
            pane(13, 260.0, 580.0, "red.ron"),
        ]);
        let picture = image(&mut renderer, &scene, 40);
        save(&picture, if rays { "glass.ppm" } else { "glass_without_rays.ppm" });
        let alone = color_at(&picture, &scene, vec3(400.0, -130.0, 120.0));
        let before = color_at(&bare, &scene, vec3(400.0, -130.0, 120.0));
        assert!(alone.x > 1.4 * alone.y && before.x < 1.1 * before.y, "red glass: {before} to {alone}");
        let both = color_at(&picture, &scene, vec3(400.0, 0.0, 120.0));
        assert!(both.x > 1.2 * both.y && both.x < alone.x - 8.0, "red in front of green: {both}, alone {alone}");
        let solid = vec3(450.0, 240.0, 70.0);
        assert!(color_at(&picture, &scene, solid).distance(color_at(&bare, &scene, solid)) < 6.0, "glass is behind");
        // The order of the list does not matter.
        scene.meshes.reverse();
        let again = image(&mut renderer, &scene, 40);
        assert!(color_at(&again, &scene, vec3(400.0, 0.0, 120.0)).distance(both) < 5.0);
    }

    renderer.allow_ray_tracing = true;
    renderer.cut();
    let mut scene = scene();
    scene.view = View { location: vec3(0.0, 0.0, 260.0), rotation: Rotator::new(-28.0, 0.0, 0.0), field_of_view: 80.0 };
    // A pool that gets deeper to the right, in a frame.
    scene.meshes = vec![
        mesh(1, "Cube", vec3(500.0, 0.0, -350.0), vec3(12.0, 12.0, 1.0), Vec3::splat(0.6)),
        mesh(2, "Cube", vec3(500.0, -350.0, -170.0), vec3(5.0, 5.0, 3.0), Vec3::splat(0.6)),
        mesh(3, "Cube", vec3(850.0, 0.0, -100.0), vec3(1.0, 12.0, 4.0), Vec3::splat(0.6)),
        MeshInstance {
            material: Some(assets.material("water.ron").unwrap()),
            ..mesh(4, "Cube", vec3(500.0, 0.0, -5.0), vec3(6.0, 10.0, 0.1), Vec3::ONE)
        },
        MeshInstance {
            material: Some(assets.material("lens.ron").unwrap()),
            ..mesh(5, "Sphere", vec3(420.0, 120.0, 80.0), Vec3::ONE, Vec3::ONE)
        },
    ];
    let picture = image(&mut renderer, &scene, 40);
    save(&picture, "water.ppm");
    let (shallow, deep) =
        (color_at(&picture, &scene, vec3(450.0, -200.0, 0.0)), color_at(&picture, &scene, vec3(450.0, 250.0, 0.0)));
    assert!(shallow.x > deep.x * 1.5 && deep.y > 1.3 * deep.x, "deep water is darker and green: {shallow}, {deep}");
}

/// An effect that has been going on for some time.
fn effect(assets: &Assets, id: u64, name: &str, at: Vec3, time: f64) -> EffectInstance {
    EffectInstance {
        id,
        effect: assets.effect(name).unwrap(),
        transform: Transform::new(at, Rotator::ZERO, Vec3::ONE),
        tint: Vec3::ONE,
        time,
        emitted: time,
        start: 0,
    }
}

/// Lets a scene with effects run on at 60 frames per second.
fn run(renderer: &mut Renderer, scene: &mut RenderScene, seconds: f32) {
    for _ in 0..(seconds * 60.0).round() as u32 {
        scene.time += 1.0 / 60.0;
        for item in &mut scene.effects {
            (item.time, item.emitted) = (item.time + 1.0 / 60.0, item.emitted + 1.0 / 60.0);
        }
        renderer.render(scene, size());
    }
}

/// How much greener than a grey world a spot is.
fn green(picture: &Capture, scene: &RenderScene, point: Vec3) -> f32 {
    let color = color_at(picture, scene, point);
    color.y - (color.x + color.z) * 0.5
}

#[test]
fn particles_fly_and_bounce_off_what_is_there() {
    let Some(mut renderer) = renderer() else { return };
    let assets = Assets::from_texts(&[
        (
            "up.ron",
            r##"(emitters: [(bursts: [(0, 40)], life: 10, speed: 300, size: 40, color: "#00ff00", opacity: 1,
                vary: 1)])"##,
        ),
        (
            "ball.ron",
            r##"(emitters: [(bursts: [(0, 40)], life: 10, gravity: 1, size: 40, color: "#00ff00",
                collide: Some((bounce: 0, friction: 1)))])"##,
        ),
    ]);
    for rays in [true, false] {
        renderer.allow_ray_tracing = rays;
        renderer.cut();
        let mut scene = scene();
        scene.meshes.truncate(1);
        scene.effects = vec![
            effect(&assets, 1, "up.ron", vec3(400.0, -120.0, 0.0), 0.0),
            effect(&assets, 2, "ball.ron", vec3(400.0, 120.0, 200.0), 0.0),
        ];
        // It takes a frame to know the depth without rays.
        renderer.render(&scene, size());
        run(&mut renderer, &mut scene, 0.5);
        let picture = renderer.capture();
        save(&picture, if rays { "particles.ppm" } else { "particles_without_rays.ppm" });
        let (start, half) = (vec3(400.0, -120.0, 10.0), vec3(400.0, -120.0, 150.0));
        assert!(green(&picture, &scene, half) > 60.0 && green(&picture, &scene, start) < 20.0, "on its way up");
        run(&mut renderer, &mut scene, 1.0);
        let picture = renderer.capture();
        save(&picture, if rays { "particles_later.ppm" } else { "particles_later_without_rays.ppm" });
        assert!(green(&picture, &scene, vec3(400.0, 120.0, 10.0)) > 60.0, "lies on the floor");
        assert!(green(&picture, &scene, half) < 20.0, "gone on");
    }
}

#[test]
fn the_same_time_gives_the_same_particles() {
    let Some(mut renderer) = renderer() else { return };
    let assets = Assets::from_texts(&[(
        "fountain.ron",
        r##"(emitters: [(rate: 400, life: (0.8, 1.2), speed: (300, 400), spread: 25, gravity: 0.8, drag: 0.4,
            size: 14, color: "#00ff00")])"##,
    )]);
    let mut scene = scene();
    scene.meshes.truncate(1);
    scene.effects = vec![effect(&assets, 1, "fountain.ron", vec3(400.0, 0.0, 0.0), 0.0)];
    run(&mut renderer, &mut scene, 3.0);
    // Time stands still, so nothing moves anymore.
    let watched = image(&mut renderer, &scene, 40);
    save(&watched, "fountain.ppm");
    let again = image(&mut renderer, &scene, 40);
    let differing = |a: &Capture, b: &Capture| {
        let far = |(a, b): (&u8, &u8)| a.abs_diff(*b) > 24;
        a.rgba.iter().zip(&b.rgba).filter(|pair| far((pair.0, pair.1))).count() as f32 / a.rgba.len() as f32
    };
    assert!(differing(&watched, &again) < 0.002, "{}", differing(&watched, &again));

    // Somebody who comes late sees about the same fountain.
    renderer.cut();
    scene.effects[0].id = 2;
    let late = image(&mut renderer, &scene, 40);
    save(&late, "fountain_late.ppm");
    let greens = |picture: &Capture| {
        let is_green = |p: &&[u8]| i32::from(p[1]) > i32::from(p[0]) + 40 && i32::from(p[1]) > i32::from(p[2]) + 40;
        picture.rgba.chunks(4).filter(is_green).count() as f32
    };
    let (a, b) = (greens(&watched), greens(&late));
    assert!(a > 500.0 && (a / b - 1.0).abs() < 0.25, "{a} and {b} green pixels");
}

#[test]
fn particles_and_glass_cover_each_other() {
    let Some(mut renderer) = renderer() else { return };
    let assets = Assets::from_texts(&[
        ("red.ron", r##"(blend: Translucent, base_color: "#ff0000", opacity: 1.0, roughness: 0.3)"##),
        ("dot.ron", r##"(emitters: [(bursts: [(0, 30)], life: 100, size: 50, color: "#00ff00", soft: 0)])"##),
        ("far.ron", r##"(emitters: [(bursts: [(0, 30)], life: 100, size: 50, color: "#0000ff", soft: 0)])"##),
    ]);
    let mut scene = scene();
    scene.meshes.truncate(1);
    // A pane that leans away, so that both effects are at the same distance.
    let mut pane = mesh(2, "Cube", vec3(400.0, 0.0, 100.0), vec3(0.02, 1.0, 1.6), Vec3::ONE);
    pane.material = Some(assets.material("red.ron").unwrap());
    scene.meshes.push(pane);
    scene.effects = vec![
        effect(&assets, 1, "far.ron", vec3(460.0, 0.0, 120.0), 1.0),
        effect(&assets, 2, "dot.ron", vec3(340.0, 0.0, 70.0), 1.0),
        // In front of the other, though it was added earlier.
        effect(&assets, 3, "dot.ron", vec3(380.0, 160.0, 70.0), 1.0),
        effect(&assets, 4, "far.ron", vec3(430.0, 170.0, 70.0), 1.0),
    ];
    let picture = image(&mut renderer, &scene, 30);
    save(&picture, "particles_glass.ppm");
    assert!(green(&picture, &scene, vec3(340.0, 0.0, 70.0)) > 60.0, "in front of the glass");
    let hidden = color_at(&picture, &scene, vec3(460.0, 0.0, 120.0));
    assert!(hidden.x > hidden.z, "behind the glass: {hidden}");
    assert!(green(&picture, &scene, vec3(380.0, 160.0, 70.0)) > 60.0, "the near one covers the far one");
}

#[test]
fn particles_can_be_real_objects() {
    let Some(mut renderer) = renderer() else { return };
    let assets = Assets::from_texts(&[
        (
            "chip.ron",
            r##"(materials: {"a": "chip_look.ron"}, parts: [(shape: Box(size: (20, 20, 20)), material: "a")])"##,
        ),
        ("chip_look.ron", r##"(base_color: "#ffffff")"##),
        (
            "chips.ron",
            r##"(emitters: [(bursts: [(0, 60)], life: 100, from: Box(100, 400, 0), look: Model("chip.ron"), size: 1.5,
                color: "#00ff00", spin: (0, 300))])"##,
        ),
    ]);
    let mut scene = scene();
    scene.meshes.truncate(1);
    scene.effects = vec![effect(&assets, 1, "chips.ron", vec3(500.0, 0.0, 120.0), 1.0)];
    renderer.debug_view = DebugView::BaseColor;
    let picture = image(&mut renderer, &scene, 2);
    save(&picture, "chips.ppm");
    let count = picture.rgba.chunks(4).filter(|p| p[1] > 200 && p[0] < 60 && p[2] < 60).count();
    let enough = 8000 * size()[0] as usize * size()[1] as usize / (640 * 360);
    assert!(count > enough, "{count} pixels show chips, wanted {enough}");
    renderer.debug_view = DebugView::Lit;
    save(&image(&mut renderer, &scene, 30), "chips_lit.ppm");
}

#[test]
fn many_particles_are_sorted() {
    let Some(mut renderer) = renderer() else { return };
    // Discs that hide each other: only the nearest colour may show.
    let near = r##"(emitters: [(bursts: [(0, 3000)], life: 100, from: Box(0, 600, 200), size: 60, color: "#00ff00",
        soft: 0)])"##;
    let assets = Assets::from_texts(&[("near.ron", near), ("far.ron", &near.replace("#00ff00", "#ff0000"))]);
    let mut scene = scene();
    scene.meshes.truncate(1);
    scene.effects = vec![
        effect(&assets, 1, "near.ron", vec3(400.0, 0.0, 200.0), 1.0),
        effect(&assets, 2, "far.ron", vec3(460.0, 0.0, 200.0), 1.0),
    ];
    let picture = image(&mut renderer, &scene, 5);
    save(&picture, "sorted.ppm");
    for y in [-200.0, -50.0, 60.0, 210.0] {
        let color = color_at(&picture, &scene, vec3(400.0, y, 200.0));
        assert!(color.y > 2.0 * color.x, "{color} at {y}");
    }
}

/// Shows a widget over a scene, in the size of the test images.
fn interface(files: &[(&str, &str)]) -> ferrum_render::DrawList {
    let assets = Assets::from_texts(files);
    let mut ui = ferrum_ui::Ui::default();
    ui.set_size(size()[0], size()[1]);
    ui.show(files[0].0);
    ui.update(&assets, 1.0);
    ui.update(&assets, 1.0);
    ui.paint()
}

/// The colour of one pixel.
fn pixel(image: &Capture, x: u32, y: u32) -> [i32; 3] {
    let at = ((y * image.width + x) * 4) as usize;
    [0, 1, 2].map(|c| i32::from(image.rgba[at + c]))
}

fn assert_near(is: [i32; 3], should_be: [i32; 3], tolerance: i32, what: &str) {
    let far = is.iter().zip(&should_be).any(|(a, b)| (a - b).abs() > tolerance);
    assert!(!far, "{what}: {is:?} should be {should_be:?}");
}

#[test]
fn interfaces_show_the_colours_of_their_files() {
    let Some(mut renderer) = renderer() else { return };
    // The pixel samples below are tuned for the full-size picture.
    if std::env::var_os("FERRUM_LOW_GPU").is_some() {
        return;
    }
    // Three units are one pixel.
    let widget = r##"(root: (children: [
        (at: (0, 0), width: 300, height: 300, background: "#3366cc", radius: (150, 0, 0, 0)),
        (at: (1, 0), width: 300, height: 300, background: "#ff000080", border: (30, "#ffffff")),
        (at: (0, 1), width: 300, height: 300, background: (from: "#000", to: "#fff", angle: 0)),
        (at: (1, 1), width: 300, height: 300, icon: "M0 0 H12 V24 H0 Z", size: 300, color: "#00ff00"),
        (at: (0.5, 0.5), width: 300, height: 150, turn: 90, background: "#ffff00"),
    ]))"##;
    let mut scene = RenderScene { interface: interface(&[("ui/a.ron", widget)]), ..Default::default() };
    let image = image(&mut renderer, &scene, 2);
    save(&image, "interface_colors");
    let (right, bottom) = (size()[0] - 100, size()[1] - 100);
    assert_near(pixel(&image, 60, 60), [0x33, 0x66, 0xcc], 1, "a plain box");
    assert_near(pixel(&image, 2, 2), [0; 3], 1, "outside of the round corner");
    assert_near(pixel(&image, 98, 2), [0x33, 0x66, 0xcc], 1, "another corner is not round");
    assert_near(pixel(&image, 100, 50), [0; 3], 1, "edges are sharp");
    assert_near(pixel(&image, right + 50, 50), [128, 0, 0], 1, "half of red over black, as on the web");
    assert_near(pixel(&image, right + 5, 50), [255; 3], 1, "the border");
    assert_near(pixel(&image, 50, bottom + 50), [128; 3], 3, "halfway from black to white");
    assert_near(pixel(&image, 97, bottom + 50), [249; 3], 4, "nearly white");
    assert_near(pixel(&image, right + 25, bottom + 50), [0, 255, 0], 1, "the left half of the icon");
    assert_near(pixel(&image, right + 75, bottom + 50), [0; 3], 1, "the right half");
    assert_near(pixel(&image, size()[0] / 2, size()[1] / 2 + 40), [255, 255, 0], 1, "standing upright now");
    assert_near(pixel(&image, size()[0] / 2 + 40, size()[1] / 2), [0; 3], 1, "and no longer lying");

    // Whatever is gone is not drawn any more.
    scene.interface = Default::default();
    renderer.render(&scene, size());
    assert_eq!(pixel(&renderer.capture(), 60, 60), [0; 3]);
}

#[test]
fn letters_are_sharp_and_shadows_soft() {
    let Some(mut renderer) = renderer() else { return };
    // The pixel samples below are tuned for the full-size picture.
    if std::env::var_os("FERRUM_LOW_GPU").is_some() {
        return;
    }
    let widget = r##"(root: (background: "#808080", children: [
        (at: (0.5, 0.1), text: "HÉ|", size: 120, weight: 700, color: "#ffffff"),
        (at: (0.5, 0.8), width: 300, height: 300, background: "#ffffff20", shadow: (blur: 90, color: "#000000")),
    ]))"##;
    let scene = RenderScene { interface: interface(&[("ui/a.ron", widget)]), ..Default::default() };
    let image = image(&mut renderer, &scene, 2);
    save(&image, "interface_letters");
    let row = |y: u32| (0..size()[0]).map(|x| pixel(&image, x, y)[0]).collect::<Vec<_>>();
    let bright = (20..80).map(|y| row(y).iter().filter(|x| **x > 250).count()).max().unwrap();
    let between = (20..80).map(|y| row(y).iter().filter(|x| (135..245).contains(*x)).count()).min().unwrap();
    assert!(bright > 20 && between < 14, "{bright} white pixels in a row, {between} neither white nor grey");

    // The box is 100 pixels wide and high. Its shadow gets lighter outwards.
    let middle = (size()[1] - 100) * 8 / 10 + 50;
    let line = row(middle);
    let (left, inside) = ((size()[0] / 2 - 50) as usize, line[size()[0] as usize / 2]);
    assert_eq!(inside, 144, "nothing of the shadow is seen through the box");
    assert!(line[left - 60..left - 1].is_sorted_by(|a, b| a + 1 >= *b), "{:?}", &line[left - 60..left]);
    assert!((60..75).contains(&line[left - 2]), "at the edge it is half as dark: {}", line[left - 2]);
    assert!(line[left - 50] >= 127, "and ends where it should: {}", line[left - 50]);
}

#[test]
fn frosted_glass_shows_the_scene_out_of_focus() {
    let Some(mut renderer) = renderer() else { return };
    let widget = r#"(root: (children: [(at: (0, 0), width: "100%", height: "50%", blur: 1)]))"#;
    let mut scene = scene();
    // Bars that are easy to see, or not.
    scene.meshes = (0..40)
        .map(|i| mesh(i, "Cube", vec3(300.0, i as f32 * 40.0 - 800.0, 170.0), vec3(0.1, 0.1, 9.0), Vec3::splat(0.8)))
        .collect();
    scene.view.rotation = Rotator::ZERO;
    let plain = image(&mut renderer, &scene, 24);
    scene.interface = interface(&[("ui/a.ron", widget)]);
    let frosted = image(&mut renderer, &scene, 24);
    save(&frosted, "interface_glass");
    let steepest = |image: &Capture, y: u32| {
        (100..540).map(|x| (pixel(image, x, y)[1] - pixel(image, x + 1, y)[1]).abs()).max().unwrap()
    };
    let average = |image: &Capture, y: u32| (100..540).map(|x| pixel(image, x, y)[1]).sum::<i32>() as f32 / 440.0;
    let (y, below) = (size()[1] / 4, size()[1] * 3 / 4);
    let edges = [(&plain, y), (&frosted, y), (&plain, below), (&frosted, below)].map(|(image, y)| steepest(image, y));
    assert!(edges[1] * 5 < edges[0] && edges[3] > 40, "only half of it loses its edges: {edges:?}");
    let brightness = average(&frosted, y) / average(&plain, y);
    assert!((0.85..1.25).contains(&brightness), "the light stays about the same: {brightness}");
}

/// How orange the line above the top of a cube is.
fn line_above(renderer: &mut Renderer, cube: MeshInstance, others: &[MeshInstance]) -> f32 {
    let top = cube.transform.translation + Vec3::Z * 50.0;
    let mut scene = RenderScene { sun: Some(sun(Vec3::new(1.0, 0.3, -1.0))), ..RenderScene::default() };
    scene.meshes.push(cube);
    scene.meshes.extend(others.iter().cloned());
    let picture = image(renderer, &scene, 4);
    let (x, y) = locate(&scene, top - Vec3::X * 50.0);
    let height = picture.height as f32;
    let best = (0..12).map(|i| sample(&picture, x, y - i as f32 / height)).map(|c| (c.x - c.z) / 255.0);
    best.fold(f32::MIN, f32::max)
}

#[test]
fn chosen_objects_have_a_line_around_them() {
    let Some(mut renderer) = renderer() else { return };
    let cube = mesh(1, "Cube", Vec3::new(400.0, 0.0, 0.0), Vec3::ONE, Vec3::splat(0.2));
    let chosen = MeshInstance { outlined: true, ..cube.clone() };
    let wall = mesh(2, "Cube", Vec3::new(200.0, 0.0, 0.0), Vec3::new(0.1, 8.0, 8.0), Vec3::splat(0.2));
    let plain = line_above(&mut renderer, cube, &[]);
    let bright = line_above(&mut renderer, chosen.clone(), &[]);
    let hidden = line_above(&mut renderer, chosen, &[wall]);
    assert!(plain < 0.02 && bright > 0.1, "{plain} without the line, {bright} with it");
    assert!(hidden > 0.03 && hidden < bright * 0.7, "{hidden} behind the wall, {bright} in front");

    // Nothing is left of the line once the object is out of sight.
    let behind = MeshInstance { outlined: true, ..mesh(1, "Cube", vec3(-400.0, 0.0, 0.0), Vec3::ONE, Vec3::ONE) };
    let scene = RenderScene { meshes: vec![behind], ..RenderScene::default() };
    let picture = image(&mut renderer, &scene, 2);
    assert!(picture.rgba.as_chunks::<4>().0.iter().all(|[r, _, b, _]| *r <= b.saturating_add(4)));
}
