//! Looks for ways through yards that are drawn as text, and walks them.

use std::collections::HashMap;

use ferrum_core::{Quat, Rotator, Vec2, Vec3, vec3};
use ferrum_navigation::{Bystander, Path, Paths, Walker};
use ferrum_physics::{BodyDesc, BodyId, BodyKind, Figure, PhysicsScene, Room, Shape, Solid};

/// Of what one sign of a drawing stands for, in cm.
const FIELD: f32 = 100.0;

/// `#` is a wall, `.` is floor, a digit is floor that is so many times 25 cm
/// higher, and where there is nothing there is a hole. Letters are places on
/// the floor. X goes to the right and Y goes down.
struct Yard {
    scene: PhysicsScene,
    places: HashMap<char, Vec3>,
    paths: Paths,
    walker: Walker,
}

fn body(shape: Shape, kind: BodyKind, position: Vec3) -> BodyDesc {
    BodyDesc { shape, kind, position, rotation: Quat::IDENTITY, friction: 0.7, restitution: 0.0, owner: 1 }
}

impl Yard {
    fn empty() -> Self {
        let (scene, places) = (PhysicsScene::default(), HashMap::new());
        Self { scene, places, paths: Paths::default(), walker: Walker::default() }
    }

    fn new(drawing: &str) -> Self {
        let mut yard = Self::empty();
        let rows: Vec<&str> = drawing.lines().filter(|row| !row.trim().is_empty()).collect();
        let edge = rows.iter().map(|row| row.len() - row.trim_start().len()).min().unwrap();
        for (y, row) in rows.iter().enumerate() {
            for (x, sign) in row[edge..].chars().enumerate() {
                let corner = Vec2::new(x as f32, y as f32) * FIELD;
                let height = match sign {
                    ' ' => continue,
                    '#' => 300.0,
                    '1'..='9' => sign.to_digit(10).unwrap() as f32 * 25.0,
                    _ => 0.0,
                };
                yard.block(corner.extend(-50.0), (corner + FIELD).extend(height));
                if sign.is_alphabetic() {
                    yard.places.insert(sign, (corner + FIELD * 0.5).extend(0.0));
                }
            }
        }
        yard
    }

    fn add(&mut self, shape: Shape, kind: BodyKind, position: Vec3, rotation: Rotator) -> BodyId {
        self.scene.add_body(&BodyDesc { rotation: rotation.to_quat(), ..body(shape, kind, position) })
    }

    fn block(&mut self, low: Vec3, high: Vec3) -> BodyId {
        let shape = Shape::Box { half_extent: (high - low) * 0.5 };
        self.add(shape, BodyKind::Static, (low + high) * 0.5, Rotator::ZERO)
    }

    fn wait(&mut self, steps: usize) {
        for _ in 0..steps {
            self.scene.step(1.0 / 60.0);
        }
    }

    fn find(&mut self, from: Vec3, to: Vec3) -> Path {
        let path = self.paths.find(&mut self.scene, &self.walker, from, to).expect("one can stand at the beginning");
        self.check(&path);
        path
    }

    fn way(&mut self, from: char, to: char) -> Path {
        self.find(self.places[&from], self.places[&to])
    }

    /// Whether the way from the first place to the second one is this long.
    fn is_long(&mut self, from: char, to: char, metres: f32) {
        let path = self.way(from, to);
        assert!(path.is_whole, "{from} to {to} ends at {:?}", path.end());
        let length = path.length() / 100.0;
        assert!((length - metres).abs() < 0.6, "{from} to {to} is {length} m long: {:?}", path.points);
    }

    /// Goes along with a body that is a little thinner.
    fn check(&self, path: &Path) {
        let Walker { radius, half_height, step_height, .. } = self.walker;
        let figure = Figure::new(radius * 0.86, half_height - step_height * 0.5 - 2.0);
        let mut height = path.points[0].z;
        for pair in path.points.windows(2) {
            // Over a ledge first, and then down.
            let corner = pair[1].with_z(pair[0].z.max(pair[1].z));
            for (from, to) in [(pair[0], corner), (corner, pair[1])] {
                let steps = (from.distance(to) / 10.0).ceil() as usize;
                for step in 0..=steps {
                    let feet = from.lerp(to, step as f32 / steps.max(1) as f32);
                    let is_drop = pair[1].z < pair[0].z - step_height;
                    // Between corners it goes up and down as the ground does.
                    height = if is_drop { feet.z } else { self.ground(feet.with_z(height)) };
                    let middle = feet.with_z(height + half_height + step_height * 0.5);
                    let around = self.scene.surroundings(middle - 100.0, middle + 100.0);
                    let room = around.room(&figure, middle);
                    assert!(room != Room::Taken, "no room at {feet} on the way {:?}", path.points);
                }
            }
        }
    }

    fn ground(&self, feet: Vec3) -> f32 {
        let step = Vec3::Z * self.walker.step_height;
        self.scene.line_trace(feet + step, feet - step, None).map_or(feet.z, |hit| hit.point.z)
    }
}

#[test]
fn a_way_goes_around_walls() {
    let mut yard = Yard::new(
        "
        ...............
        ...######......
        ........#......
        .A......#...B..
        ........#......
        ...######......
        ...............
        ",
    );
    // Out of the pocket, around its corner and back.
    yard.is_long('A', 'B', 14.1);
    let points = yard.way('A', 'B').points;
    assert!(points.len() <= 7, "too many corners: {points:?}");
    assert_eq!((points[0], *points.last().unwrap()), (yard.places[&'A'], yard.places[&'B']));

    // Straight ahead there are no corners at all.
    let (a, b) = (yard.places[&'A'], yard.places[&'A'] + vec3(500.0, 60.0, 0.0));
    assert_eq!(yard.find(a, b).points, [a, b]);
    assert!(yard.paths.is_straight(&mut yard.scene, &yard.walker, a, b));
    assert!(!yard.paths.is_straight(&mut yard.scene, &yard.walker, a, yard.places[&'B']));
}

#[test]
fn a_narrow_door_is_found_wherever_it_is() {
    for step in 0..20 {
        // The walker is 84 cm wide.
        for (width, is_open) in [(90.0, true), (80.0, false)] {
            let mut yard = Yard::empty();
            let door = step as f32 * 7.3 - 60.0;
            yard.block(vec3(-600.0, -600.0, -50.0), vec3(600.0, 600.0, 0.0));
            yard.block(vec3(-20.0, -600.0, 0.0), vec3(20.0, door, 300.0));
            yard.block(vec3(-20.0, door + width, 0.0), vec3(20.0, 600.0, 300.0));
            let path = yard.find(vec3(-400.0, 100.0, 0.0), vec3(400.0, -100.0, 0.0));
            assert_eq!(path.is_whole, is_open, "door of {width} cm at {door}: {:?}", path.points);
        }
    }
}

#[test]
fn steps_and_slopes_are_climbed_but_not_cliffs() {
    let mut yard = Yard::new(
        "
        A..12345678888
        .............B
        ..............
        ",
    );
    // B is at the foot of the last step.
    yard.is_long('A', 'B', 13.1);
    let top = vec3(1250.0, 50.0, 200.0);
    let path = yard.find(yard.places[&'A'], top);
    assert!(path.is_whole && path.end() == Some(top), "{:?}", path.points);

    // Ordinary stairs are too fine for a body to stand on one step alone.
    let mut yard = Yard::empty();
    yard.block(vec3(-500.0, -300.0, -50.0), vec3(1500.0, 300.0, 0.0));
    for step in 0..16 {
        let (x, z) = (step as f32 * 28.0, (step + 1) as f32 * 17.0);
        yard.block(vec3(x, -100.0, 0.0), vec3(x + 28.0, 100.0, z));
    }
    yard.block(vec3(448.0, -100.0, 0.0), vec3(800.0, 100.0, 272.0));
    let path = yard.find(vec3(-300.0, 0.0, 0.0), vec3(700.0, 0.0, 272.0));
    assert!(path.is_whole, "{:?}", path.points);

    for (pitch, is_way) in [(30.0, true), (43.0, true), (50.0, false)] {
        let mut yard = Yard::empty();
        yard.block(vec3(-800.0, -200.0, -50.0), vec3(0.0, 200.0, 0.0));
        let slope = Rotator::new(pitch, 0.0, 0.0);
        let (length, up) = (600.0, slope.to_quat() * Vec3::Z);
        let half_extent = vec3(length * 0.5, 200.0, 10.0);
        let middle = slope.forward() * length * 0.5 - up * 10.0;
        yard.add(Shape::Box { half_extent }, BodyKind::Static, middle, slope);
        let top = slope.forward() * length;
        yard.block(vec3(top.x, -200.0, top.z - 50.0), vec3(top.x + 400.0, 200.0, top.z));
        let path = yard.find(vec3(-300.0, 0.0, 0.0), top + Vec3::X * 200.0);
        assert_eq!(path.is_whole, is_way, "{pitch} degrees: {:?}", path.points);
    }
}

#[test]
fn floors_lie_above_each_other() {
    // A bridge three metres above the ground, with a ramp at one end.
    let mut yard = Yard::empty();
    yard.block(vec3(-1000.0, -1000.0, -50.0), vec3(1000.0, 1000.0, 0.0));
    yard.block(vec3(-200.0, -150.0, 280.0), vec3(1000.0, 150.0, 300.0));
    let slope = Rotator::new(30.0, 0.0, 0.0);
    let half_extent = vec3(300.0, 150.0, 10.0);
    let middle = vec3(-200.0, 0.0, 300.0) - slope.forward() * 300.0 - slope.up() * 10.0;
    yard.add(Shape::Box { half_extent }, BodyKind::Static, middle, slope);

    let (below, above) = (vec3(500.0, 0.0, 0.0), vec3(500.0, 0.0, 300.0));
    let under = yard.find(vec3(500.0, -600.0, 0.0), vec3(500.0, 600.0, 0.0));
    assert_eq!(under.points.len(), 2, "right through below the bridge: {:?}", under.points);
    let up = yard.find(below, above);
    assert!(up.is_whole && up.length() > 2000.0, "all around and up the ramp: {:?}", up.points);
    assert_eq!(up.end(), Some(above));
    // The middle of somebody who stands there means the same.
    assert_eq!(yard.find(below, above + Vec3::Z * 96.0), up);
}

#[test]
fn a_ledge_is_a_way_down_but_not_up() {
    let mut yard = Yard::new(
        "
        666666.........
        6A6666....B....
        666666.........
        55.............
        44.............
        33.............
        22.............
        11.............
        ",
    );
    yard.places.get_mut(&'A').unwrap().z = 150.0;
    yard.block(vec3(100.0, 100.0, 0.0), vec3(200.0, 200.0, 150.0));
    let down = yard.way('A', 'B');
    assert!(down.is_whole && down.length() < 1100.0, "{:?}", down.points);
    let up = yard.way('B', 'A');
    assert!(up.is_whole && up.length() > 1500.0, "{:?}", up.points);

    // The steps at the side are 25 cm high, two at once would be too much.
    assert!(up.points.iter().any(|point| point.y > 740.0), "{:?}", up.points);

    // Some would rather go down a few steps before they jump, others never do.
    for (drop, least) in [(100.0, 1100.0), (0.0, 1500.0)] {
        yard.walker.drop = drop;
        let around = yard.way('A', 'B');
        assert!(around.is_whole && around.length() > least, "{:?}", around.points);
        let deepest = around.points.windows(2).filter(|pair| pair[0].distance(pair[1]) < 150.0);
        assert!(deepest.map(|pair| pair[0].z - pair[1].z).fold(0.0, f32::max) <= drop.max(45.0), "{:?}", around.points);
    }
}

#[test]
fn what_opens_and_closes_is_noticed() {
    let mut yard = Yard::new(
        "
        ....#....
        .A..#..B.
        ....G....
        ....#....
        ",
    );
    let gate = Shape::Box { half_extent: vec3(20.0, 50.0, 150.0) };
    let shut = yard.places[&'G'] + Vec3::Z * 150.0;
    let gate = yard.add(gate, BodyKind::Kinematic, shut, Rotator::ZERO);
    let path = yard.way('A', 'B');
    assert!(!path.is_whole && path.end().unwrap().x < 420.0, "{:?}", path.points);

    // It takes a second to go up.
    for step in 1..=60 {
        yard.scene.move_kinematic(gate, shut + Vec3::Z * 4.0 * step as f32, Quat::IDENTITY);
        yard.wait(1);
    }
    yard.wait(12);
    assert!(yard.way('A', 'B').is_whole);

    yard.scene.move_kinematic(gate, shut, Quat::IDENTITY);
    yard.wait(12);
    assert!(!yard.way('A', 'B').is_whole);
    yard.scene.remove_body(gate);
    assert!(yard.way('A', 'B').is_whole);

    // A wall comes and goes, and so does one that is moved at once.
    let wall = yard.block(vec3(300.0, 0.0, 0.0), vec3(320.0, 400.0, 200.0));
    assert!(!yard.way('A', 'B').is_whole);
    yard.scene.teleport(wall, vec3(310.0, 900.0, 100.0), Quat::IDENTITY);
    assert!(yard.way('A', 'B').is_whole);
}

#[test]
fn what_is_known_is_not_looked_at_again() {
    let mut yard = Yard::new(
        "
        ..........
        .A......B.
        ..........
        ",
    );
    let work = |yard: &mut Yard| {
        let before = yard.paths.work();
        assert!(yard.way('A', 'B').is_whole);
        yard.paths.work() - before
    };
    // To look at the ground takes much longer than to find a way.
    let first = work(&mut yard);
    let usual = work(&mut yard);
    assert!(first > usual * 4, "{first} and {usual}");
    // That can be done before anybody goes there.
    yard.paths = Paths::default();
    let places = [yard.places[&'A'], yard.places[&'B']];
    yard.paths.prepare(&mut yard.scene, &yard.walker, &places, 800.0);
    assert_eq!(work(&mut yard), usual);

    // What changes some way off does not matter, only what is close.
    yard.block(vec3(1850.0, 0.0, 0.0), vec3(1900.0, 300.0, 100.0));
    assert_eq!(work(&mut yard), usual);
    yard.block(vec3(500.0, 0.0, 0.0), vec3(550.0, 50.0, 100.0));
    assert!(work(&mut yard) > usual * 4);
}

#[test]
fn loose_things_are_walked_around_if_there_is_room() {
    let drawing = "
        ..........
        .A......B.
        ..........
        ";
    let crate_at = |yard: &mut Yard, x: f32, y: f32, size: f32| {
        let shape = Shape::Box { half_extent: Vec3::splat(size) };
        let id = yard.add(shape, BodyKind::Dynamic { mass_kg: None }, vec3(x, y, size), Rotator::ZERO);
        yard.wait(120);
        id
    };
    let mut yard = Yard::new(drawing);
    crate_at(&mut yard, 500.0, 200.0, 40.0);
    let path = yard.way('A', 'B');
    assert!(path.is_whole && path.points.len() > 2, "{:?}", path.points);
    assert!(path.points.iter().all(|point| point.distance(vec3(500.0, 200.0, 0.0)) > 75.0), "{:?}", path.points);

    // Here it fills the whole width.
    let mut yard = Yard::new(drawing);
    let block = crate_at(&mut yard, 500.0, 150.0, 140.0);
    let path = yard.way('A', 'B');
    assert!(path.is_whole, "it can be pushed: {:?}", path.points);

    // It does not count while it moves.
    yard.scene.set_velocity(block, vec3(0.0, 0.0, 300.0));
    yard.wait(5);
    assert_eq!(yard.way('A', 'B').points.len(), 2);
}

#[test]
fn others_who_stand_around_are_walked_around() {
    let mut yard = Yard::new(
        "
        ..........
        .A...C..B.
        ..........
        ##########
        ",
    );
    let (a, b) = (yard.places[&'A'], yard.places[&'B']);
    let other = |point: Vec3| Bystander { point: point + Vec3::Z * 96.0, radius: 42.0 };
    let around = |yard: &mut Yard, others: &[Bystander]| {
        yard.paths.find_around(&mut yard.scene, &yard.walker, a, b, others).unwrap()
    };
    let (middle, side) = (yard.places[&'C'], yard.places[&'C'] + vec3(-60.0, 90.0, 0.0));
    for others in [vec![other(middle)], vec![other(middle), other(side)]] {
        let path = around(&mut yard, &others);
        assert!(path.is_whole && !path.is_crowded && path.points.len() > 2, "{:?}", path.points);
        for pair in path.points.windows(2) {
            for step in 0..=20 {
                let feet = pair[0].lerp(pair[1], step as f32 / 20.0);
                assert!(others.iter().all(|other| other.point.with_z(0.0).distance(feet) > 83.0), "{feet}");
            }
        }
    }
    // They stand in the whole width, on another floor, or right at the goal.
    let row = [other(middle - Vec3::Y * 100.0), other(middle), other(middle + Vec3::Y * 100.0)];
    let path = around(&mut yard, &row);
    assert!(path.is_whole && path.is_crowded, "{:?}", path.points);
    assert_eq!(around(&mut yard, &[other(middle + Vec3::Z * 300.0)]).points, [a, b]);
    assert_eq!(around(&mut yard, &[other(b + vec3(30.0, 0.0, 0.0))]).points, [a, b]);
    // One is there already.
    assert_eq!(yard.find(a, a + vec3(5.0, 0.0, 0.0)).points, [a, a + vec3(5.0, 0.0, 0.0)]);
}

#[test]
fn a_place_out_of_reach_is_approached() {
    let mut yard = Yard::new(
        "
        ........  ...
        .A......  .B.
        ........  ...
        ",
    );
    let path = yard.way('A', 'B');
    let end = path.end().unwrap();
    assert!(!path.is_whole && end.x > 750.0 && (end.y - 150.0).abs() < 60.0, "{:?}", path.points);
    // Nobody can stand where there is nothing.
    let nowhere = vec3(-900.0, 0.0, 0.0);
    assert_eq!(yard.paths.find(&mut yard.scene, &yard.walker, nowhere, end), None);
}

#[test]
fn places_around_are_known_by_how_far_they_are_to_walk() {
    let mut yard = Yard::new(
        "
        .....#....
        .A...#.B..
        .....#....
        ..........
        ",
    );
    let (from, behind) = (yard.places[&'A'], yard.places[&'B']);
    let places = yard.paths.around(&mut yard.scene, &yard.walker, from, 700.0);
    assert!(places.is_sorted_by(|a, b| a.distance <= b.distance));
    assert!(places.iter().all(|place| place.distance <= 700.0 && place.distance >= place.point.distance(from) - 40.0));
    assert!(places.len() > 200, "{}", places.len());
    // It is only six metres as the crow flies.
    assert!(places.iter().all(|place| place.point.distance(behind) > 40.0));
    let farther = yard.paths.around(&mut yard.scene, &yard.walker, from, 900.0);
    assert!(farther.iter().any(|place| place.point.distance(behind) < 40.0));
}

#[test]
fn hills_that_are_too_steep_are_walked_around() {
    let side = 101;
    let place = |i: usize| (i as f32 / (side - 1) as f32 - 0.5) * 6000.0;
    let height = |x: f32, y: f32| 900.0 * (-(x * x + y * y) / 600.0_f32.powi(2)).exp() + 20.0 * (x * 0.004).sin();
    let heights: Vec<f32> = (0..side).flat_map(|y| (0..side).map(move |x| height(place(x), place(y)))).collect();
    let mut yard = Yard::empty();
    let ground = Solid::ground(&heights, [side, side], [6000.0, 6000.0], &[]).unwrap();
    yard.add(Shape::Solid(ground), BodyKind::Static, Vec3::ZERO, Rotator::ZERO);
    let at = |x: f32, y: f32| vec3(x, y, height(x, y));
    let path = yard.paths.find(&mut yard.scene, &yard.walker, at(-2000.0, 0.0), at(2000.0, 50.0)).unwrap();
    assert!(path.is_whole, "{:?}", path.points);
    // Straight over the top it would be 40 metres.
    let nearest = path.points.iter().map(|point| point.truncate().length()).fold(f32::MAX, f32::min);
    assert!(path.length() > 4050.0 && path.length() < 4700.0 && nearest > 500.0, "{nearest}: {}", path.length());
}

#[test]
fn small_ones_go_where_big_ones_cannot() {
    let mut yard = Yard::new(
        "
        ..#..
        .A#B.
        ..#..
        ",
    );
    yard.walker = Walker { radius: 15.0, half_height: 20.0, step_height: 10.0, ..Walker::default() };
    assert!(!yard.way('A', 'B').is_whole);
    // A hole in a wall, like that of a mouse.
    let mut yard = Yard::empty();
    yard.block(vec3(0.0, 0.0, -50.0), vec3(500.0, 300.0, 0.0));
    yard.block(vec3(200.0, 0.0, 50.0), vec3(300.0, 300.0, 300.0));
    let (a, b) = (vec3(100.0, 150.0, 0.0), vec3(400.0, 150.0, 0.0));
    assert!(!yard.find(a, b).is_whole);
    yard.walker = Walker { radius: 15.0, half_height: 20.0, step_height: 10.0, ..Walker::default() };
    assert_eq!(yard.find(a, b).points, [a, b]);
}
