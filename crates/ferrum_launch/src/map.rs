//! A level as text, seen from above: where somebody can walk, how high it is
//! there, what is in the way, and who is where. For whoever writes levels
//! without looking at images.

use std::{collections::BTreeMap, fmt::Write, str::FromStr};

use ferrum_engine::{ActorId, Transform, Vec2, Vec3, World, components::StaticMesh};
use rayon::prelude::*;

/// Which part of a level to show, in cm.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    /// `None` for everything there is.
    pub corners: Option<(Vec2, Vec2)>,
    /// Places above this height are left out, to see the floor below them.
    pub top: Option<f32>,
}

impl FromStr for Area {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let usage = || "--map wants `all`, or x,y,x,y in cm, and maybe one more number: the highest floor".to_owned();
        let (is_all, numbers) = match text.strip_prefix("all") {
            Some(rest) => (true, rest.strip_prefix(',').unwrap_or(rest)),
            None => (false, text),
        };
        let numbers = numbers.split(',').filter(|part| !part.is_empty()).map(|part| part.trim().parse::<f32>());
        let numbers: Vec<_> = numbers.collect::<Result<_, _>>().map_err(|_| usage())?;
        match (is_all, &numbers[..]) {
            (true, []) => Ok(Self::default()),
            (true, [top]) => Ok(Self { corners: None, top: Some(*top) }),
            (false, [x0, y0, x1, y1, top @ ..]) if top.len() < 2 && x0 != x1 && y0 != y1 => {
                let (a, b) = (Vec2::new(*x0, *y0), Vec2::new(*x1, *y1));
                Ok(Self { corners: Some((a.min(b), a.max(b))), top: top.first().copied() })
            }
            _ => Err(usage()),
        }
    }
}

/// How many characters there are at most, side by side and below each other.
const MOST: Vec2 = Vec2::new(120.0, 100.0);
const SIZES: [f32; 12] = [25.0, 50.0, 100.0, 200.0, 250.0, 500.0, 1000.0, 2000.0, 2500.0, 5000.0, 10_000.0, 20_000.0];
/// With characters that stand for more than this, walls between two of them
/// would not be seen. Then it only shows how high everything is.
const FINE: f32 = 100.0;
/// Places that somebody can walk to, before it is no use to look for more.
const MOST_PLACES: usize = 400_000;
/// From the ground to above the head of somebody, in cm.
const HEAD: f32 = 190.0;
/// What is not higher can be jumped onto.
const LOW: f32 = 150.0;
const STEP: f32 = 45.0;
/// So far from a wall somebody stands who walks along it.
const MARGIN: f32 = 60.0;
/// So many actors of a class are listed with their places.
const LISTED: usize = 24;
const LISTED_SCENERY: usize = 80;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ground {
    Nothing,
    /// Somebody can get there on foot.
    Open(f32),
    /// As high as the ground beside it, but there is no way.
    Cut,
    Low,
    High,
}

struct Grid {
    corner: Vec2,
    size: f32,
    count: [usize; 2],
    ground: Vec<Ground>,
}

impl Grid {
    fn new((low, high): (Vec2, Vec2)) -> Self {
        let wanted = ((high - low) / MOST).max_element();
        let size = SIZES.into_iter().find(|size| *size >= wanted).unwrap_or(wanted);
        let corner = (low / size).floor() * size;
        let count = ((high - corner) / size).ceil().max(Vec2::ONE);
        let count = [count.x as usize, count.y as usize];
        Self { corner, size, count, ground: vec![Ground::Nothing; count[0] * count[1]] }
    }

    fn index(&self, place: Vec2) -> Option<usize> {
        let cell = ((place - self.corner) / self.size).floor();
        let is_inside = cell.min_element() >= 0.0 && cell.x < self.count[0] as f32 && cell.y < self.count[1] as f32;
        is_inside.then(|| cell.y as usize * self.count[0] + cell.x as usize)
    }

    /// The middle of a character.
    fn place(&self, index: usize) -> Vec2 {
        let cell = Vec2::new((index % self.count[0]) as f32, (index / self.count[0]) as f32);
        self.corner + (cell + 0.5) * self.size
    }

    /// Some points that are spread over a character.
    fn points(&self, index: usize, count: usize) -> impl Iterator<Item = Vec2> + use<> {
        let (middle, size) = (self.place(index), self.size);
        let along = move |i: usize| ((i as f32 + 0.5) / count as f32 - 0.5) * size;
        (0..count * count).map(move |i| middle + Vec2::new(along(i % count), along(i / count)))
    }

    fn beside(&self, index: usize) -> impl Iterator<Item = usize> + use<> {
        let [columns, rows] = self.count;
        let (x, y) = (index % columns, index / columns);
        let is_there = [x > 0, x + 1 < columns, y > 0, y + 1 < rows];
        let beside = [index.wrapping_sub(1), index + 1, index.wrapping_sub(columns), index + columns];
        is_there.into_iter().zip(beside).filter_map(|(is_there, index)| is_there.then_some(index))
    }

    fn heights(&self) -> impl Iterator<Item = f32> {
        self.ground.iter().filter_map(|ground| match ground {
            Ground::Open(height) => Some(*height),
            _ => None,
        })
    }
}

/// Draws a level as it is at this moment.
pub fn map(world: &mut World, area: &Area) -> String {
    if let Some((low, high)) = area.corners {
        let middle = (low + high) / 2.0;
        world.look_at_place(Some(middle.extend(world.ground_at(middle.x, middle.y).map_or(0.0, |ground| ground.0))));
        world.catch_up();
    }
    let players = world.pawns();
    let is_below = |place: &Vec3| area.top.is_none_or(|top| place.z <= top);
    let walker = players.first().copied().or_else(|| world.actors_of_class("PlayerStart").first().copied());
    let places = walker.map(|walker| world.places_everywhere(walker, MOST_PLACES)).unwrap_or_default();
    let start = places.first().map_or(0.0, |place| place.point.z);
    let marks = marks(world);
    let bounds = area.corners.unwrap_or_else(|| {
        let marked = marks.values().flat_map(|mark| &mark.actors).map(|id| world.actor_transform(*id).translation);
        let is_whole = !places.is_empty() && places.len() < MOST_PLACES;
        let scenery = scenery(world).into_iter().filter(|_| !is_whole);
        let scenery = scenery.flat_map(|(_, low, high)| [low, high]);
        let points = places.iter().map(|place| place.point).chain(marked).chain(scenery).map(Vec3::truncate);
        let low = points.clone().reduce(Vec2::min).unwrap_or_default();
        let high = points.reduce(Vec2::max).unwrap_or_default();
        // The walls belong to it.
        (low - 100.0, high + 100.0)
    });
    let mut grid = Grid::new(bounds);
    let is_fine = grid.size <= FINE && places.iter().any(|place| grid.index(place.point.truncate()).is_some());
    if is_fine {
        for place in places.iter().map(|place| place.point).filter(is_below) {
            if let Some(index) = grid.index(place.truncate()) {
                grid.ground[index] = match grid.ground[index] {
                    Ground::Open(height) => Ground::Open(height.max(place.z)),
                    _ => Ground::Open(place.z),
                };
            }
        }
        look_beside(world, &mut grid, &players);
    } else {
        look_from_above(world, &mut grid, area.top);
    }

    let base = if is_fine { start } else { grid.heights().fold(f32::INFINITY, f32::min) };
    let base = if base.is_finite() { base } else { 0.0 };
    let (low, high) = grid.heights().fold((base, base), |(low, high), z| (low.min(z), high.max(z)));
    let unit = SIZES.into_iter().find(|unit| (high - base).max(base - low) / unit < 9.5).unwrap_or(100_000.0);
    let signs: Vec<_> = grid.ground.iter().map(|ground| sign(*ground, base, unit)).collect();
    let mut rows: Vec<Vec<char>> = signs.chunks(grid.count[0]).map(<[char]>::to_vec).collect();
    // The rarest come last, so that nothing lies on top of them.
    let mut order: Vec<_> = marks.iter().collect();
    order.sort_by_key(|(letter, mark)| (**letter == '@', std::cmp::Reverse(mark.actors.len())));
    for (letter, id) in order.into_iter().flat_map(|(letter, mark)| mark.actors.iter().map(move |id| (*letter, *id))) {
        if let Some(index) = grid.index(world.actor_transform(id).translation.truncate()) {
            rows[index / grid.count[0]][index % grid.count[0]] = letter;
        }
    }

    let mut out = format!("{} after {:.1} s, seen from above\n", world.level_name(), world.time());
    let _ = writeln!(out, "x goes to the right and y down; one character is {} cm wide and high,", grid.size);
    let _ = writeln!(out, "and the numbers say where it begins");
    if is_fine {
        let _ = writeln!(out, ". ground at the height of the start, z {base:.0}, and all that one can walk to:");
    } else {
        let _ = writeln!(out, ". ground at the lowest height, z {base:.0}");
    }
    let _ = writeln!(out, "1-9 so many times {unit} cm higher, a-i lower");
    if is_fine {
        let _ = writeln!(out, ", ground out of reach   + an obstacle up to {LOW:.0} cm high   # a higher one");
    } else {
        let _ = writeln!(out, "# steeper than one can walk");
    }
    draw(&mut out, &grid, &rows, area.corners.is_some());
    list(&mut out, world, &marks, &grid);
    list_scenery(&mut out, world, area);
    out
}

/// Finds out what is between the places that one can walk to.
fn look_beside(world: &World, grid: &mut Grid, players: &[ActorId]) {
    let physics = &world.physics;
    let is_player = |owner: u64| players.iter().any(|id| id.to_bits() == owner);
    // How much higher than the ground beside it everything is, but not on the
    // roof above it. None where there is nothing.
    let rises = |grid: &Grid, index: usize, height: f32| -> Vec<Option<f32>> {
        let rise = |point: Vec2| {
            let (from, to) = (point.extend(height + HEAD), point.extend(height - 100_000.0));
            let hit = physics.line_trace(from, to, None).filter(|hit| !is_player(hit.owner))?;
            Some(if hit.started_inside { f32::INFINITY } else { hit.point.z - height })
        };
        grid.points(index, (grid.size / 10.0).ceil() as usize).map(rise).collect()
    };
    let obstacle = |rise: f32| if rise > LOW { Ground::High } else { Ground::Low };

    // Walls are often thinner than one character. Most of it may be free then,
    // on both sides.
    let looks = |index: usize| {
        let Ground::Open(height) = grid.ground[index] else { return grid.ground[index] };
        let rises = rises(grid, index, height);
        let high: Vec<_> = rises.iter().copied().flatten().filter(|rise| *rise > STEP).collect();
        let is_wall = high.len() * 4 >= rises.len();
        if is_wall { obstacle(high.into_iter().fold(0.0, f32::max)) } else { Ground::Open(height) }
    };
    let ground: Vec<_> = (0..grid.ground.len()).into_par_iter().map(looks).collect();

    let heights = grid.ground.iter().enumerate().filter_map(|(index, ground)| match ground {
        Ground::Open(height) => Some((index, *height)),
        _ => None,
    });
    let mut queue: Vec<_> = heights.map(|(index, height)| (index, height, MARGIN)).collect();
    grid.ground = ground;
    let mut is_known = vec![false; grid.ground.len()];
    queue.iter().for_each(|(index, ..)| is_known[*index] = true);
    let mut next = 0;
    while next < queue.len() {
        let (index, height, margin) = queue[next];
        next += 1;
        let is_open = matches!(grid.ground[index], Ground::Open(_));
        for index in grid.beside(index) {
            if std::mem::replace(&mut is_known[index], true) {
                continue;
            }
            let tallest = rises(grid, index, height).into_iter().flatten().reduce(f32::max);
            grid.ground[index] = match tallest {
                None => Ground::Nothing,
                Some(rise) if rise > STEP => obstacle(rise),
                // Nobody can stand right beside a wall.
                Some(rise) if rise > -STEP && is_open && margin > 0.0 => Ground::Open(height + rise),
                Some(_) => Ground::Cut,
            };
            queue.push((index, height, margin - grid.size));
        }
    }
}

/// For big levels, and for those that nobody walks in.
fn look_from_above(world: &World, grid: &mut Grid, top: Option<f32>) {
    let highest = scenery(world).into_iter().map(|(_, _, high)| high.z).fold(0.0, f32::max);
    let top = top.unwrap_or(highest + 100.0);
    for index in 0..grid.ground.len() {
        let hits = grid.points(index, 3).filter_map(|point| {
            let hit = world.physics.line_trace(point.extend(top), point.extend(-1e6), None)?;
            Some((hit.point.z, hit.normal.z < 0.7))
        });
        let mut hits: Vec<_> = hits.collect();
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        let steep = hits.iter().filter(|(_, is_steep)| *is_steep).count();
        grid.ground[index] = match hits.get(hits.len() / 2) {
            _ if hits.len() < 5 => Ground::Nothing,
            Some(_) if steep * 2 > hits.len() => Ground::High,
            Some((height, _)) => Ground::Open(*height),
            None => Ground::Nothing,
        };
    }
}

fn sign(ground: Ground, base: f32, unit: f32) -> char {
    match ground {
        Ground::Nothing => ' ',
        Ground::Cut => ',',
        Ground::Low => '+',
        Ground::High => '#',
        Ground::Open(height) => match ((height - base) / unit).round() as i32 {
            0 => '.',
            above @ 1.. => char::from(b'0' + above.min(9) as u8),
            below => char::from(b'a' - 1 + below.unsigned_abs().min(9) as u8),
        },
    }
}

const DECORATION: [&str; 7] =
    ["AmbientSound", "LabelActor", "ParticleActor", "PhysicsConstraint", "PointLight", "SpotLight", "StaticMeshActor"];

/// All actors that share a letter.
struct Mark {
    class: String,
    actors: Vec<ActorId>,
}

/// Everybody but the scenery, by letter.
fn marks(world: &World) -> BTreeMap<char, Mark> {
    let mut classes: BTreeMap<&str, Vec<ActorId>> = BTreeMap::new();
    let players = world.pawns();
    for id in world.actor_ids() {
        let class = world.actor_class(id);
        let has_place = class == "PlayerStart" || !world.is_present_everywhere(id);
        if has_place && !is_scenery(world, id) && !players.contains(&id) {
            classes.entry(class).or_default().push(id);
        }
    }
    let mut marks = BTreeMap::new();
    if !players.is_empty() {
        marks.insert('@', Mark { class: "players".to_owned(), actors: players });
    }
    let mut classes: Vec<_> = classes.into_iter().collect();
    // Whoever does something may choose a letter before what is only seen and
    // heard.
    classes.sort_by_key(|(class, actors)| (DECORATION.contains(class), actors.len()));
    for (class, actors) in classes {
        // What a script is called says more than where it is.
        let name = class.rsplit('/').next().unwrap_or(class).trim_end_matches(".rhai").to_ascii_uppercase();
        let mut letters = name.chars().chain('A'..='Z').filter(char::is_ascii_uppercase);
        let letter = letters.find(|letter| !marks.contains_key(letter)).unwrap_or('*');
        let mark = marks.entry(letter).or_insert_with(|| Mark { class: String::new(), actors: Vec::new() });
        mark.class = if mark.class.is_empty() { class.to_owned() } else { "various".to_owned() };
        mark.actors.extend(actors);
    }
    marks
}

/// What only stands there: the floor, walls, terrain.
fn is_scenery(world: &World, id: ActorId) -> bool {
    let is_loose = || {
        let mesh = world.find_component::<StaticMesh>(id).and_then(|mesh| world.component(mesh));
        mesh.is_some_and(|mesh| mesh.simulate_physics)
    };
    match world.actor_class(id) {
        "TerrainActor" => true,
        "StaticMeshActor" => !is_loose(),
        _ => false,
    }
}

/// The scenery, with the corners of the boxes around it.
fn scenery(world: &World) -> Vec<(ActorId, Vec3, Vec3)> {
    let all = world.actor_ids().into_iter().filter(|id| is_scenery(world, *id));
    all.filter_map(|id| {
        let ((low, high), place) = (world.actor_bounds(id)?, world.actor_transform(id));
        let (low, high) = around(low, high, &place);
        Some((id, low, high))
    })
    .collect()
}

/// The box around another one that stands somewhere, maybe at an angle.
fn around(low: Vec3, high: Vec3, place: &Transform) -> (Vec3, Vec3) {
    let corner = |i: usize| {
        let pick = |axis: usize| if i >> axis & 1 == 0 { low[axis] } else { high[axis] };
        place.transform_point(Vec3::new(pick(0), pick(1), pick(2)))
    };
    let corners = || (0..8).map(corner);
    (corners().reduce(Vec3::min).unwrap_or_default(), corners().reduce(Vec3::max).unwrap_or_default())
}

fn draw(out: &mut String, grid: &Grid, rows: &[Vec<char>], with_edges: bool) {
    let [columns, _] = grid.count;
    let is_empty = |row: &Vec<char>| !with_edges && row.iter().all(|letter| *letter == ' ');
    let above = rows.iter().take_while(|row| is_empty(row)).count();
    let below = rows.iter().rev().take_while(|row| is_empty(row)).count();
    let mut numbers = " ".repeat(9);
    for column in (0..columns).step_by(10) {
        let x = format!("{:.0}", grid.corner.x + column as f32 * grid.size);
        numbers.push_str(&format!("|{x:<9}"));
    }
    let _ = writeln!(out, "{}", numbers.trim_end());
    for (index, row) in rows.iter().enumerate().take(rows.len() - below).skip(above) {
        let y = grid.corner.y + index as f32 * grid.size;
        let row: String = row.iter().collect();
        let _ = writeln!(out, "{y:>8.0} {}", row.trim_end());
    }
}

fn place(place: Vec3) -> String {
    // No minus zero.
    let [x, y, z] = place.to_array().map(|x| x.round() as i64);
    format!("({x}, {y}, {z})")
}

fn list(out: &mut String, world: &World, marks: &BTreeMap<char, Mark>, grid: &Grid) {
    for (letter, Mark { class, actors }) in marks {
        let at = |id: &ActorId| world.actor_transform(*id).translation;
        let here: Vec<_> = actors.iter().filter(|id| grid.index(at(id).truncate()).is_some()).collect();
        if here.is_empty() {
            continue;
        }
        let some = here.iter().take(LISTED).map(|id| format!("{} {}", world.actor_name(**id), place(at(id))));
        let more = if here.len() > LISTED { format!(", and {} more", here.len() - LISTED) } else { String::new() };
        let _ = writeln!(out, "{letter} {class}: {}{more}", some.collect::<Vec<_>>().join(", "));
    }
}

/// Says what the obstacles are called, if somebody looks closely.
fn list_scenery(out: &mut String, world: &World, area: &Area) {
    let mut all = scenery(world);
    let Some((from, to)) = area.corners else {
        let _ = writeln!(out, "{} pieces of scenery, which --map x,y,x,y names", all.len());
        return;
    };
    let top = area.top.unwrap_or(f32::INFINITY);
    all.retain(|(_, low, high)| low.truncate().cmplt(to).all() && high.truncate().cmpgt(from).all() && low.z < top);
    if all.is_empty() {
        return;
    }
    // The biggest ones are mostly the ground.
    all.sort_by(|a, b| (b.2 - b.1).truncate().length().total_cmp(&(a.2 - a.1).truncate().length()));
    let _ = writeln!(out, "Scenery, from corner to corner:");
    for (id, low, high) in all.iter().take(LISTED_SCENERY) {
        let mesh = world.property(*id, "Mesh.mesh").map_or(String::new(), |mesh| format!(" {mesh}"));
        let _ = writeln!(out, "  {}{mesh}: {} to {}", world.actor_name(*id), place(*low), place(*high));
    }
    if all.len() > LISTED_SCENERY {
        let _ = writeln!(out, "  and {} smaller ones", all.len() - LISTED_SCENERY);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ferrum_engine::{
        Actor, Assets, ClassRegistry, Ctx, LevelAsset, Object,
        components::{BoxTrigger, Capsule, CharacterMovement},
    };

    use super::*;

    #[derive(Default, Object)]
    struct Hero;

    impl Actor for Hero {
        fn construct(&mut self, ctx: &mut Ctx) {
            ctx.add("Capsule", Capsule { radius: 34.0, half_height: 90.0, collides: true });
            ctx.add("Movement", CharacterMovement::default());
        }
    }

    #[derive(Default, Object)]
    struct Coin;

    impl Actor for Coin {
        fn construct(&mut self, ctx: &mut Ctx) {
            ctx.add("Trigger", BoxTrigger { half_extent: Vec3::splat(20.0) });
        }
    }

    fn world(level: &str) -> World {
        let mut classes = ClassRegistry::default();
        classes.register::<Hero>();
        classes.register::<Coin>();
        let level = LevelAsset::parse(level).unwrap_or_else(|error| panic!("{error}"));
        let mut world = World::from_level(&level, classes, Arc::new(Assets::from_texts(&[]))).unwrap();
        world.begin_play();
        (0..60).for_each(|_| world.tick(1.0 / 60.0));
        world
    }

    /// Two rooms with a door between them, and a third one without.
    const ROOMS: &str = r#"(name: "Rooms", game_mode: (default_pawn: "Hero"), actors: [
        (class: "StaticMeshActor", name: "Floor", location: (100, 0, -50), scale: (13, 8, 1)),
        (class: "StaticMeshActor", name: "Roof", location: (100, 0, 350), scale: (13, 8, 0.2)),
        (class: "StaticMeshActor", name: "North", location: (100, -385, 150), scale: (13, 0.3, 3)),
        (class: "StaticMeshActor", name: "South", location: (100, 385, 150), scale: (13, 0.3, 3)),
        (class: "StaticMeshActor", name: "West", location: (-535, 0, 150), scale: (0.3, 8, 3)),
        (class: "StaticMeshActor", name: "East", location: (735, 0, 150), scale: (0.3, 8, 3)),
        (class: "StaticMeshActor", name: "DoorA", location: (0, -230, 150), scale: (0.3, 3.4, 3)),
        (class: "StaticMeshActor", name: "DoorB", location: (0, 230, 150), scale: (0.3, 3.4, 3)),
        (class: "StaticMeshActor", name: "Closed", location: (500, 0, 150), scale: (0.3, 8, 3)),
        (class: "StaticMeshActor", name: "Table", location: (250, -250, 40), scale: (1, 1, 0.8)),
        (class: "StaticMeshActor", name: "Podium", location: (250, 250, 20), scale: (2, 1, 0.4)),
        (class: "PlayerStart", location: (-300, 0, 95)),
        (class: "Coin", name: "CoinA", location: (-420, 220, 50)),
        (class: "Coin", name: "CoinB", location: (620, 0, 50)),
        (class: "PointLight", name: "Lamp", location: (250, 0, 250)),
        (class: "DirectionalLight", name: "Sun"),
    ])"#;

    /// The line that begins with this number, without it.
    fn row(text: &str, y: i32) -> &str {
        let start = format!("{y:>8} ");
        text.lines().find_map(|line| line.strip_prefix(&start)).unwrap_or_else(|| panic!("no {y} in\n{text}"))
    }

    #[test]
    fn rooms_look_like_rooms() {
        let mut world = world(ROOMS);
        let text = map(&mut world, &Area::default());
        assert!(text.contains("one character is 25 cm wide"), "{text}");
        assert!(text.contains("\n         |-600     |-350     |-100     |150      |400      |650\n"), "{text}");
        for (y, expected) in [
            (-400, "  ###################################################"),
            (-300, "  ##...................##.......++++.......##,,,,,,,#"),
            (-75, "  ##...................##..................##,,,,,,,#"),
            // The door, and a coin that nobody gets to.
            (-50, "  ##.......................................##,,,,,,,#"),
            (0, "  ##........@.....................O........##,,,C,,,#"),
            (50, "  ##...................##..................##,,,,,,,#"),
            (200, "  ##...C...............##....1222222221....##,,,,,,,#"),
        ] {
            assert_eq!(row(&text, y), expected, "{text}");
        }
        for expected in [
            "@ players: Player (-300, 0, 92)\n",
            "C Coin: CoinA (-420, 220, 50), CoinB (620, 0, 50)\n",
            "P PlayerStart: ",
            "11 pieces of scenery",
        ] {
            assert!(text.contains(expected), "{expected} is not in\n{text}");
        }
        assert!(!text.contains("Sun") && !text.contains("Table"), "{text}");

        // Whoever looks closely learns what the things in the way are called.
        let area = Area { corners: Some((Vec2::new(150.0, -350.0), Vec2::new(400.0, -150.0))), top: Some(300.0) };
        let text = map(&mut world, &area);
        assert_eq!(row(&text, -300), "..++++....");
        assert!(text.contains("  Table \"Cube\": (200, -300, 0) to (300, -200, 80)\n"), "{text}");
        assert!(!text.contains("Roof") && !text.contains("DoorA") && !text.contains("Coin"), "{text}");
    }

    #[test]
    fn lower_floors_can_be_seen_as_well() {
        let level = r#"(name: "Bridge", game_mode: (default_pawn: "Hero"), actors: [
            (class: "StaticMeshActor", name: "Floor", location: (0, 0, -50), scale: (20, 10, 1)),
            (class: "StaticMeshActor", name: "Bridge", location: (400, 0, 290), scale: (6, 3, 0.2)),
            (class: "StaticMeshActor", name: "Ramp", location: (-200, 0, 142), scale: (6.71, 3, 0.2), rotation: (26.565, 0, 0)),
            (class: "PlayerStart", location: (-700, 0, 95)),
        ])"#;
        let mut world = world(level);
        let text = map(&mut world, &Area::default());
        let high = row(&text, 0);
        assert!(text.contains("one character is 25 cm") && text.contains("many times 50 cm higher"), "{text}");
        assert!(high.contains("..11111222233344445555666666666"), "up the ramp: {high}");
        let text = map(&mut world, &Area { corners: None, top: Some(100.0) });
        let (ramp, below) = row(&text, 0).rsplit_once('#').unwrap();
        assert!(ramp.contains("11122") && below == ".".repeat(43), "{text}");
    }

    #[test]
    fn what_nobody_walks_in_is_seen_from_above() {
        let level = r#"(name: "Hills", actors: [
            (class: "StaticMeshActor", name: "Low", location: (0, 0, 0), scale: (100, 100, 1)),
            (class: "StaticMeshActor", name: "High", location: (10000, 0, 200), scale: (100, 50, 5)),
        ])"#;
        let text = map(&mut world(level), &Area::default());
        assert!(text.contains("lowest height, z 50"), "{text}");
        let (outside, inside) = (row(&text, -4000), row(&text, 0));
        assert!(outside.trim_end().ends_with(".."), "{outside}");
        assert!(inside.starts_with(" .") && inside.contains(".88") && inside.trim_end().ends_with("88"), "{inside}");
    }
}
