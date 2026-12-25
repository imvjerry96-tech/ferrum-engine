use std::{collections::HashMap, f32::consts::PI};

use ferrum_asset::{Room, sound::decibels};
use ferrum_audio::{Listener, SoundInstance, SoundScene, Volumes};
use ferrum_engine::{ActorId, SoundPlace, Vec3, World, components::Speaker};

/// Directions in which the surroundings are explored, a few per frame.
const DIRECTIONS: usize = 96;
const PER_FRAME: usize = 6;
/// Further away, walls do not count as such, in cm.
const HORIZON: f32 = 6000.0;
/// Rays per frame that look for what is between a sound and the listener.
const LOOKS: usize = 24;
/// A sound inside a barrel is not blocked by that barrel, in cm.
const SKIN: f32 = 60.0;

/// Remembers what was found out about the surroundings.
#[derive(Default)]
pub struct Hearing {
    /// Distance and dullness of what is there. Without walls there is no echo.
    walls: Vec<Option<(f32, f32)>>,
    next: usize,
    blocked: HashMap<u64, Blocked>,
    pub volumes: Volumes,
}

#[derive(Default)]
struct Blocked {
    share: f32,
    looks: u32,
    in_use: bool,
}

/// Which part of a sound is swallowed instead of thrown back.
fn swallowed(surface: &str) -> f32 {
    match surface {
        "metal" | "water" | "glass" => 0.05,
        "stone" => 0.09,
        "wood" => 0.16,
        "earth" | "gravel" | "sand" => 0.45,
        "grass" | "leaves" | "cloth" | "snow" => 0.6,
        _ => 0.15,
    }
}

/// Spread evenly over a sphere, along a spiral. Every second one is the
/// opposite of the one before.
fn direction(i: usize) -> Vec3 {
    let (step, side) = ((i / 2) as f32, if i.is_multiple_of(2) { 1.0 } else { -1.0 });
    let z = 1.0 - (2.0 * step + 1.0) / DIRECTIONS as f32;
    let turn = step * PI * (3.0 - 5.0_f32.sqrt());
    let around = (1.0 - z * z).sqrt();
    Vec3::new(around * turn.cos(), around * turn.sin(), z) * side
}

impl Hearing {
    /// Describes everything that can be heard right now.
    pub fn hear(&mut self, world: &World) -> SoundScene {
        let camera = world.camera_view();
        let pawn = world.player.pawn;
        // The view is behind the player, but the player's own steps should
        // sound close.
        let mut location = camera.location;
        if let Some(pawn) = pawn {
            let offset = world.actor_transform(pawn).translation - location;
            if offset.length() < 1500.0 {
                location += offset * 0.6;
            }
        }
        self.explore(world, location, pawn);

        self.blocked.values_mut().for_each(|blocked| blocked.in_use = false);
        let mut sounds = Vec::new();
        for playing in world.sounds() {
            let place = world.sound_location(playing.place);
            let mut instance =
                SoundInstance::new(playing.id.number(), playing.sound.clone(), place.unwrap_or(location));
            instance.volume = decibels(playing.volume);
            instance.pitch = playing.pitch;
            instance.seed = playing.seed;
            if let SoundPlace::Everywhere = playing.place {
                // Nothing is in the way of something that has no place.
                instance.location = location;
            }
            sounds.push(instance);
        }
        for (id, _, speaker) in world.components_of_type::<Speaker>().filter(|(.., speaker)| speaker.active) {
            // Problems were reported when the level was loaded.
            let Ok(sound) = world.assets().sound(speaker.sound.as_str()) else { continue };
            let place = world.component_transform(id).translation;
            let number = mix(id.to_bits(), u64::from(speaker.starts()));
            let mut instance = SoundInstance::new(number, sound, place);
            instance.volume = decibels(speaker.volume);
            instance.pitch = speaker.pitch;
            instance.intensity = speaker.intensity;
            instance.fade = speaker.fade;
            sounds.push(instance);
        }
        self.look(world, location, pawn, &mut sounds);

        let music = &world.music;
        if let Ok(song) = world.assets().sound(music.song.as_str()) {
            let number = music.song.as_str().bytes().fold(7, |all, byte| mix(all, u64::from(byte)));
            let mut instance = SoundInstance::new(number, song, location);
            instance.volume = decibels(music.volume);
            instance.intensity = music.intensity;
            instance.fade = music.fade;
            sounds.push(instance);
        }
        SoundScene {
            listener: Listener::new(location, camera.rotation.to_quat()),
            sounds,
            room: self.room(),
            volumes: self.volumes,
            paused: false,
        }
    }

    /// Feels for walls in a few directions.
    fn explore(&mut self, world: &World, from: Vec3, pawn: Option<ActorId>) {
        // The first time, all at once.
        let count = if self.walls.is_empty() { DIRECTIONS } else { PER_FRAME };
        self.walls.resize(DIRECTIONS, None);
        for _ in 0..count {
            // Neighbours in the spiral are close together, so it jumps.
            self.next = (self.next + 37) % DIRECTIONS;
            let end = from + direction(self.next) * HORIZON;
            let hit = world.physics.line_trace(from, end, pawn.map(ActorId::to_bits));
            self.walls[self.next] = hit.map(|hit| (hit.distance / 100.0, swallowed(world.surface_at(&hit).as_str())));
        }
    }

    /// What the walls do to sounds, after Wallace Sabine and Carl Eyring.
    fn room(&self) -> Room {
        let walls: Vec<(f32, f32)> = self.walls.iter().flatten().copied().collect();
        if walls.is_empty() {
            return Room::NONE;
        }
        let count = walls.len() as f32;
        // Sounds only stay between walls that face each other. Bare ground
        // throws them back once, and then they are gone.
        let pairs = self.walls.as_chunks::<2>().0;
        let closed = pairs.iter().filter(|[one, other]| one.is_some() && other.is_some()).count();
        let closed = closed as f32 / pairs.len() as f32;
        let distance = walls.iter().map(|(distance, _)| distance).sum::<f32>() / count;
        let dull = walls.iter().map(|(_, dull)| dull).sum::<f32>() / count;
        // Whatever leaves through an opening never comes back.
        let lost = (1.0 - closed * (1.0 - dull)).clamp(0.02, 0.98);
        let seconds = 0.053 * distance / -(1.0 - lost).ln();
        // The power that a sound fills the room with, compared to the direct way.
        let level = 2.0 / distance.max(1.0) * ((1.0 - lost) / lost).sqrt();
        Room {
            seconds: seconds.clamp(0.15, 6.0),
            brightness: (0.75 - dull).clamp(0.25, 0.7),
            size: distance,
            level: (level * 0.5).min(0.7),
        }
    }

    /// Finds out how much is between the listener and every sound.
    fn look(&mut self, world: &World, from: Vec3, pawn: Option<ActorId>, sounds: &mut [SoundInstance]) {
        let mut waiting: Vec<(u32, usize)> = Vec::new();
        for (i, instance) in sounds.iter().enumerate() {
            let sound = &instance.sound;
            let distance = instance.location.distance(from);
            if sound.everywhere || !sound.blocked || distance > sound.far {
                continue;
            }
            let blocked = self.blocked.entry(instance.id).or_default();
            blocked.in_use = true;
            waiting.push((blocked.looks, i));
        }
        self.blocked.retain(|_, blocked| blocked.in_use);
        waiting.sort_unstable();
        for (looks, i) in waiting.iter().take(LOOKS) {
            let instance = &sounds[*i];
            let Some(blocked) = self.blocked.get_mut(&instance.id) else { continue };
            // The first time has to be right at once. Later, every look counts
            // a little, which makes for soft transitions around corners.
            let (count, weight) = if *looks == 0 { (5, 0.2) } else { (1, 0.12) };
            let mut share = if *looks == 0 { 0.0 } else { blocked.share * (1.0 - weight) };
            for k in 0..count {
                let turn = (blocked.looks + k) as f32 * 2.4;
                let height = ((blocked.looks + k) as f32 * 0.754_877_7).fract() - 0.3;
                let to = instance.location + Vec3::new(turn.cos() * 45.0, turn.sin() * 45.0, height * 70.0);
                let distance = to.distance(from);
                let hit = world.physics.line_trace(from, to, pawn.map(ActorId::to_bits));
                share += weight * f32::from(hit.is_some_and(|hit| hit.distance < distance - SKIN));
            }
            blocked.share = share;
            // Those that waited longest come first. New ones have waited longest.
            blocked.looks += count;
        }
        for instance in sounds {
            instance.blocked = self.blocked.get(&instance.id).map_or(0.0, |blocked| blocked.share);
        }
    }
}

/// One well mixed number out of two.
fn mix(a: u64, b: u64) -> u64 {
    let x = (a ^ b.wrapping_mul(0x9E37_79B9_7F4A_7C15)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    // Numbers of sounds that the game starts are small, these never are.
    (x ^ (x >> 29)) | 1 << 63
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ferrum_engine::{Assets, ClassRegistry, LevelAsset};

    use super::*;

    fn world(actors: &str) -> World {
        let sounds = [
            ("hum.txt", "loop = 1\nsound = sine(100)"),
            ("stone.ron", r#"(surface: "stone")"#),
            ("step.ron", r#"(waves: ["hum.txt"], surfaces: {"stone": "clack.ron"})"#),
            ("clack.ron", r#"(waves: ["hum.txt"], volume: 3)"#),
        ];
        let level = format!("(name: \"test\", actors: [{actors}])");
        let level = LevelAsset::parse(&level).unwrap();
        World::from_level(&level, ClassRegistry::default(), Arc::new(Assets::from_texts(&sounds))).unwrap()
    }

    fn slab(at: &str, scale: &str) -> String {
        format!(
            r#"(class: "StaticMeshActor", location: {at}, scale: {scale}, properties: {{"Mesh.material": "stone.ron"}}),"#
        )
    }

    fn hear(world: &World) -> SoundScene {
        let mut hearing = Hearing::default();
        (0..30).for_each(|_| drop(hearing.hear(world)));
        hearing.hear(world)
    }

    #[test]
    fn halls_echo_and_fields_do_not() {
        // The view without a camera is at (-800, 0, 400).
        let floor = slab("(-800, 0, 0)", "(20, 20, 1)");
        let field = hear(&world(&floor)).room;
        assert!(field.level < 0.08 && field.seconds < 0.5, "{field:?}");
        let walls = [
            slab("(-1800, 0, 400)", "(1, 20, 8)"),
            slab("(200, 0, 400)", "(1, 20, 8)"),
            slab("(-800, -1000, 400)", "(20, 1, 8)"),
            slab("(-800, 1000, 400)", "(20, 1, 8)"),
        ];
        let yard = hear(&world(&format!("{floor}{}", walls.concat()))).room;
        let hall = hear(&world(&format!("{floor}{}{}", walls.concat(), slab("(-800, 0, 850)", "(20, 20, 1)")))).room;
        assert!(yard.level > field.level && hall.level > 2.0 * yard.level, "{field:?}\n{yard:?}\n{hall:?}");
        assert!((1.5..6.0).contains(&hall.seconds), "{hall:?}");
    }

    #[test]
    fn walls_are_in_the_way_of_sounds() {
        let source =
            r#"(class: "AmbientSound", name: "Hum", location: (0, 0, 400), properties: {"Sound.sound": "hum.txt"}),"#;
        let open = hear(&world(source));
        assert_eq!((open.sounds.len(), open.sounds[0].blocked), (1, 0.0));
        let wall = slab("(-300, 0, 400)", "(0.5, 6, 6)");
        let closed = hear(&world(&format!("{source}{wall}")));
        assert!(closed.sounds[0].blocked > 0.95, "{}", closed.sounds[0].blocked);
        let low = slab("(-300, 0, 350)", "(0.5, 6, 1)");
        let half = hear(&world(&format!("{source}{low}")));
        assert!((0.1..0.9).contains(&half.sounds[0].blocked), "{}", half.sounds[0].blocked);
    }

    #[test]
    fn steps_sound_like_what_is_below() {
        let mut world = world(&slab("(0, 0, 0)", "(4, 4, 1)"));
        let hit = world.physics.line_trace(Vec3::Z * 200.0, Vec3::ZERO, None).unwrap();
        let surface = world.surface_at(&hit);
        assert_eq!(surface.as_str(), "stone");
        world.play_sound_against("step.ron", hit.point, surface.as_str());
        world.play_sound_against("step.ron", hit.point, "grass");
        let names: Vec<_> = hear(&world).sounds.iter().map(|sound| sound.sound.name.clone()).collect();
        assert_eq!(names, ["clack.ron", "step.ron"]);
    }

    #[test]
    fn directions_cover_everything() {
        let sum: Vec3 = (0..DIRECTIONS).map(direction).sum();
        assert!(sum.length() < 1.0, "{sum}");
        assert!((0..DIRECTIONS).all(|i| (direction(i).length() - 1.0).abs() < 1e-4));
        // The jumps reach all of them before one comes again.
        let mut seen = [false; DIRECTIONS];
        (0..DIRECTIONS).fold(0, |i, _| {
            seen[i] = true;
            (i + 37) % DIRECTIONS
        });
        assert!(seen.iter().all(|seen| *seen));
    }
}
