//! Characters that find their way through yards drawn as text.

use std::collections::HashMap;

use ferrum_engine::{
    Actor, ActorId, Ctx, Object, Rotator, Transform, Vec3, World,
    actors::StaticMeshActor,
    components::{Capsule, CharacterMovement, StaticMesh},
};

const DT: f32 = 1.0 / 60.0;

/// Remembers what it was told.
#[derive(Default, Object)]
struct Walker {
    arrived: usize,
    gave_up: usize,
}

impl Actor for Walker {
    fn construct(&mut self, ctx: &mut Ctx) {
        ctx.add("Capsule", Capsule::default());
        ctx.add("Movement", CharacterMovement::default());
    }

    fn arrived(&mut self, _: &mut Ctx) {
        self.arrived += 1;
    }

    fn gave_up(&mut self, _: &mut Ctx) {
        self.gave_up += 1;
    }
}

struct Yard {
    world: World,
    places: HashMap<char, Vec3>,
}

impl Yard {
    /// One sign for each square metre: `#` is a wall, `*` a crate that can be
    /// pushed, a digit is floor that is so many times 25 cm higher, and a space
    /// is a hole.
    fn new(drawing: &str) -> Self {
        let mut yard = Self { world: World::new(Default::default()), places: HashMap::new() };
        let rows: Vec<&str> = drawing.lines().filter(|row| !row.trim().is_empty()).collect();
        let edge = rows.iter().map(|row| row.len() - row.trim_start().len()).min().unwrap();
        for (y, row) in rows.iter().enumerate() {
            for (x, sign) in row[edge..].chars().enumerate() {
                let middle = Vec3::new(x as f32 + 0.5, y as f32 + 0.5, 0.0) * 100.0;
                let height = match sign {
                    ' ' => continue,
                    '#' => 300.0,
                    '1'..='9' => sign.to_digit(10).unwrap() as f32 * 25.0,
                    _ => 0.0,
                };
                yard.block(middle.with_z(height * 0.5 - 25.0), Vec3::new(100.0, 100.0, height + 50.0));
                match sign {
                    '*' => drop(yard.crate_at(middle, 80.0)),
                    'a'..='z' | 'A'..='Z' => drop(yard.places.insert(sign, middle)),
                    _ => {}
                }
            }
        }
        yard.world.begin_play();
        yard
    }

    fn block(&mut self, middle: Vec3, size: Vec3) -> ActorId {
        self.world.spawn(StaticMeshActor, Transform::new(middle, Rotator::ZERO, size / 100.0))
    }

    fn crate_at(&mut self, place: Vec3, size: f32) -> ActorId {
        let transform = Transform::new(place + Vec3::Z * size * 0.5, Rotator::ZERO, Vec3::splat(size / 100.0));
        let properties = [("Mesh.simulate_physics".to_owned(), ferrum_engine::Value::Bool(true))];
        self.world.spawn_class("StaticMeshActor", "Crate", transform, &properties).unwrap()
    }

    fn walker(&mut self, place: char) -> ActorId {
        self.world.spawn(Walker::default(), Transform::at(self.places[&place] + Vec3::Z * 98.0))
    }

    fn told(&self, id: ActorId) -> (usize, usize) {
        let walker = self.world.actor::<Walker>(id).unwrap();
        (walker.arrived, walker.gave_up)
    }

    fn at(&self, id: ActorId) -> Vec3 {
        self.world.actor_transform(id).translation
    }

    /// Goes on until nobody has anywhere to go, and says how long that took.
    fn wait_for(&mut self, walkers: &[ActorId], seconds: f32) -> f32 {
        for frame in 0..(seconds / DT) as usize {
            if walkers.iter().all(|id| !self.world.is_walking(*id)) {
                return frame as f32 * DT;
            }
            self.world.tick(DT);
        }
        let late: Vec<_> = walkers.iter().filter(|id| self.world.is_walking(**id)).map(|id| self.at(*id)).collect();
        panic!("still on the way after {seconds} s: {late:?}");
    }
}

#[test]
fn a_character_walks_around_walls_and_up_steps() {
    let mut yard = Yard::new(
        "
        ............
        .A..#...3333
        ....#...3333
        ....#...3333
        ....#...2222
        ........1111
        ............
        ",
    );
    let walker = yard.walker('A');
    let goal = Vec3::new(950.0, 230.0, 75.0);
    yard.world.walk_to(walker, goal, None);
    // 14 metres at 6 metres in a second.
    let time = yard.wait_for(&[walker], 6.0);
    assert_eq!(yard.told(walker), (1, 0));
    let end = yard.at(walker);
    assert!((end - goal).truncate().length() < 15.0 && (end.z - goal.z - 98.0).abs() < 2.0, "{end}");
    assert!(time > 2.0 && time < 4.0, "{time}");
    // It stands still there.
    for _ in 0..60 {
        yard.world.tick(DT);
    }
    assert!(yard.at(walker).distance(end) < 15.0);
}

#[test]
fn whoever_cannot_get_there_goes_close_and_says_so() {
    let mut yard = Yard::new(
        "
        ......  ...
        .A....  .B.
        ......  ...
        ",
    );
    let walker = yard.walker('A');
    yard.world.walk_to(walker, yard.places[&'B'], None);
    yard.wait_for(&[walker], 5.0);
    assert_eq!(yard.told(walker), (0, 1));
    assert!(yard.at(walker).x > 520.0 && yard.at(walker).z > 90.0, "{}", yard.at(walker));

    // Nobody is there any more.
    let other = yard.walker('B');
    yard.world.walk_to(walker, other, None);
    yard.world.destroy(other);
    yard.wait_for(&[walker], 1.0);
    assert_eq!(yard.told(walker), (0, 2));
}

#[test]
fn somebody_is_followed_wherever_they_go() {
    let mut yard = Yard::new(
        "
        A...#....
        ....#.C..
        ....#....
        .........
        B........
        ",
    );
    let (dog, person) = (yard.walker('A'), yard.walker('B'));
    yard.world.follow(dog, person, 200.0);
    yard.world.walk_to(person, yard.places[&'C'], None);
    yard.wait_for(&[person, dog], 6.0);
    assert_eq!((yard.told(person), yard.told(dog)), ((1, 0), (0, 0)));
    let distance = yard.at(dog).distance(yard.at(person));
    assert!(distance > 90.0 && distance < 220.0, "{distance}");

    yard.world.walk_to(person, yard.places[&'B'], None);
    yard.world.tick(DT);
    yard.wait_for(&[person, dog], 6.0);
    assert!(yard.at(dog).distance(yard.at(person)) < 285.0);
    yard.world.stop_walking(dog);
    yard.world.walk_to(person, yard.places[&'C'], None);
    yard.wait_for(&[person], 6.0);
    let (dog, person) = (yard.at(dog), yard.at(person));
    assert!(dog.distance(person) > 350.0, "{dog} {person}");
}

/// Whoever is followed can turn around in a narrow place.
#[test]
fn those_who_follow_make_room() {
    let mut yard = Yard::new(
        "
        ##############
        A.B..........C
        ..............
        ##############
        ",
    );
    let (dog, person) = (yard.walker('A'), yard.walker('B'));
    yard.world.follow(dog, person, 150.0);
    for _ in 0..60 {
        yard.world.tick(DT);
    }
    assert!(!yard.world.is_walking(dog));
    // Somebody at the controls walks right through it.
    let movement = yard.world.find_component::<CharacterMovement>(person).unwrap();
    for _ in 0..45 {
        yard.world.component_mut(movement).unwrap().add_input(-Vec3::X * 0.5);
        yard.world.tick(DT);
    }
    assert!(yard.at(person).x < 80.0, "the way is blocked: {} {}", yard.at(person), yard.at(dog));
    assert!(yard.at(dog).z > 90.0);
}

/// In a line, somebody runs in front and somebody comes along.
#[test]
fn whoever_follows_goes_as_fast_as_the_other_one() {
    let mut yard = Yard::new(
        "
        ..............................
        A.B..........................C
        ..............................
        ",
    );
    let (dog, person) = (yard.walker('A'), yard.walker('B'));
    let movement = yard.world.find_component::<CharacterMovement>(person).unwrap();
    yard.world.component_mut(movement).unwrap().max_walk_speed = 250.0;
    yard.world.follow(dog, person, 200.0);
    yard.world.walk_to(person, yard.places[&'C'], None);
    for frame in 0..800 {
        yard.world.tick(DT);
        if frame > 90 && yard.world.is_walking(person) {
            let (speed, distance) = (yard.world.actor_velocity(dog).length(), yard.at(dog).distance(yard.at(person)));
            assert!(speed > 190.0 && speed < 310.0, "frame {frame}: {speed} cm/s, {distance} cm");
            assert!(distance > 150.0 && distance < 260.0, "frame {frame}: {distance} cm");
        }
    }
    assert_eq!((yard.told(person), yard.world.is_walking(dog)), ((1, 0), false));
}

/// Nobody can stand inside of it, but beside it is good enough.
#[test]
fn a_house_is_reached_when_its_wall_is() {
    let mut yard = Yard::new(
        "
        ............
        ............
        .A..........
        ............
        ............
        ",
    );
    let walker = yard.walker('A');
    let house = yard.block(Vec3::new(850.0, 250.0, 150.0), Vec3::new(500.0, 300.0, 300.0));
    yard.world.walk_to(walker, house, None);
    yard.wait_for(&[walker], 5.0);
    assert_eq!(yard.told(walker), (1, 0));
    assert!(yard.at(walker).x > 520.0, "{}", yard.at(walker));
    // Its middle as a place is out of reach.
    yard.world.walk_to(walker, Vec3::new(850.0, 250.0, 0.0), None);
    yard.wait_for(&[walker], 5.0);
    assert_eq!(yard.told(walker), (1, 1));
}

#[test]
fn many_go_through_a_door_one_after_another() {
    let mut yard = Yard::new(
        "
        abcdefgh..#..........
        ijklmnop..#..........
        ..........#..........
        ....................Z
        ..........#..........
        qrstuvwx..#..........
        ABCDEFGH..#..........
        ",
    );
    let walkers: Vec<_> = ('a'..='x').chain('A'..='H').map(|place| yard.walker(place)).collect();
    for walker in &walkers {
        yard.world.walk_to(*walker, yard.places[&'Z'], None);
    }
    yard.wait_for(&walkers, 30.0);
    for walker in &walkers {
        assert_eq!(yard.told(*walker), (1, 0), "{}", yard.at(*walker));
        assert!(yard.at(*walker).x > 1100.0, "{}", yard.at(*walker));
    }
}

#[test]
fn two_pass_each_other_in_a_corridor() {
    let mut yard = Yard::new(
        "
        ###############
        ...............
        A.............B
        ...............
        ###############
        ",
    );
    let (one, other) = (yard.walker('A'), yard.walker('B'));
    yard.world.walk_to(one, yard.places[&'B'], None);
    yard.world.walk_to(other, yard.places[&'A'], None);
    let time = yard.wait_for(&[one, other], 6.0);
    assert_eq!((yard.told(one), yard.told(other)), ((1, 0), (1, 0)));
    assert!(time < 3.4, "they should not have to stop: {time}");
}

#[test]
fn a_crowd_meets_in_one_place() {
    let mut yard = Yard::new(
        "
        a...b...c
        ....#....
        ....#....
        d...X...e
        ...###...
        .........
        f...g...h
        ",
    );
    let walkers: Vec<_> = ('a'..='h').map(|place| yard.walker(place)).collect();
    for walker in &walkers {
        yard.world.walk_to(*walker, yard.places[&'X'], None);
    }
    yard.wait_for(&walkers, 14.0);
    for walker in &walkers {
        // Not everybody can stand in the same place, but all of them get close.
        assert_eq!(yard.told(*walker), (1, 0), "{}", yard.at(*walker));
        assert!(yard.at(*walker).distance(yard.places[&'X'] + Vec3::Z * 98.0) < 330.0, "{}", yard.at(*walker));
    }
}

#[test]
fn crates_are_walked_around_and_pushed_only_if_they_must_be() {
    let mut yard = Yard::new(
        "
        ........
        .A.*..B.
        ........
        ",
    );
    let walker = yard.walker('A');
    for _ in 0..90 {
        yard.world.tick(DT);
    }
    let stones: Vec<_> = yard.world.actors_of_class("StaticMeshActor");
    let block = *stones.iter().find(|id| yard.world.actor_name(**id).starts_with("Crate")).unwrap();
    let before = yard.at(block);
    yard.world.walk_to(walker, yard.places[&'B'], None);
    yard.wait_for(&[walker], 5.0);
    assert_eq!(yard.told(walker), (1, 0));
    assert!(yard.at(block).distance(before) < 5.0, "it was pushed to {}", yard.at(block));

    let mut yard = Yard::new(
        "
        ########
        A..*...B
        ########
        ",
    );
    let walker = yard.walker('A');
    for _ in 0..90 {
        yard.world.tick(DT);
    }
    yard.world.walk_to(walker, yard.places[&'B'], Some(200.0));
    yard.wait_for(&[walker], 12.0);
    assert_eq!(yard.told(walker), (1, 0), "{}", yard.at(walker));
}

#[test]
fn a_way_that_is_closed_is_given_up_for_another_one() {
    let mut yard = Yard::new(
        "
        ....#....
        ....#....
        .A.....B.
        ....#....
        ....#....
        ....#....
        ....#....
        .........
        ",
    );
    let walker = yard.walker('A');
    yard.world.walk_to(walker, yard.places[&'B'], None);
    for _ in 0..12 {
        yard.world.tick(DT);
    }
    // The passage is closed right in front of it.
    yard.block(Vec3::new(450.0, 250.0, 150.0), Vec3::new(40.0, 100.0, 300.0));
    let time = yard.wait_for(&[walker], 8.0);
    assert_eq!(yard.told(walker), (1, 0));
    assert!(time > 2.0 && time < 4.5, "{time}");
}

#[test]
fn places_to_go_and_what_can_be_seen() {
    let mut yard = Yard::new(
        "
        .......#...
        .A.....#.B.
        .......#...
        ...........
        ",
    );
    let (one, other) = (yard.walker('A'), yard.walker('B'));
    for _ in 0..10 {
        yard.world.tick(DT);
    }
    assert!(!yard.world.sees(one, other, 360.0), "a wall is in between");
    for _ in 0..20 {
        let place = yard.world.random_place(one, 500.0).unwrap();
        let distance = place.distance(yard.places[&'A']);
        assert!(distance > 60.0 && distance <= 500.0, "{place}");
    }
    // Away from the other one, and not into a corner on its side.
    let place = yard.world.place_away_from(one, yard.at(other), 900.0, None).unwrap();
    assert!(place.x < 100.0, "{place}");
    let home = yard.at(one);
    let place = yard.world.place_away_from(one, yard.at(other), 900.0, Some((home, 150.0))).unwrap();
    assert!(place.distance(home) <= 150.0, "{place}");
    assert_eq!(yard.world.place_away_from(one, yard.at(other), 100.0, Some((home + Vec3::Y * 9000.0, 50.0))), None);

    yard.world.teleport(other, Transform::at(Vec3::new(550.0, 350.0, 98.0)));
    yard.world.tick(DT);
    assert!(yard.world.sees(one, other, 120.0));
    assert!(!yard.world.sees(other, one, 120.0), "it looks the other way");
    assert!(yard.world.find_path(one, yard.places[&'B']).unwrap().is_whole);
}

/// Nobody has a visible body here, but it makes sure that the crates are solid.
#[test]
fn crates_have_a_mesh() {
    let mut yard = Yard::new("o");
    let stone = yard.crate_at(Vec3::ZERO, 50.0);
    assert!(yard.world.find_component::<StaticMesh>(stone).is_some());
}
