//! Sounds in a running world. What they sound like is tested in ferrum_audio.

use std::sync::Arc;

use ferrum_engine::{
    Assets, LevelAsset, SoundPlace, Transform, Vec3, World, actors::AmbientSound, components::Speaker,
};

const DT: f32 = 1.0 / 60.0;

fn assets() -> Arc<Assets> {
    Arc::new(Assets::from_texts(&[
        ("tap.txt", "length = 0.5\nsound = sine(400) * decay(0.1)"),
        ("hum.txt", "loop = 1\nsound = sine(100)"),
        ("drop.ron", r#"(waves: ["tap.txt"], limit: 3)"#),
        (
            "tune.song",
            r#"(tempo: 120, instruments: {"tap": (sound: "tap.txt")}, sections: {"a": {"tap": "C4 E4 G4 E4"}}, order: ["a"])"#,
        ),
    ]))
}

fn world() -> World {
    let mut world = World::with_assets(Default::default(), assets());
    world.begin_play();
    world
}

fn run(world: &mut World, seconds: f32) {
    (0..(seconds / DT).round() as u32).for_each(|_| world.tick(DT));
}

#[test]
fn sounds_are_forgotten_when_they_are_over() {
    let mut world = world();
    let tap = world.play_sound("tap.txt", Vec3::ZERO);
    let slow = world.play_sound("tap.txt", Vec3::ZERO);
    world.sound_mut(slow).unwrap().pitch = 0.5;
    let hum = world.play_sound_everywhere("hum.txt");
    run(&mut world, 0.45);
    assert_eq!(world.sounds().len(), 3);
    run(&mut world, 0.55);
    assert!(world.sound_mut(tap).is_none(), "half a second is over");
    assert!(world.sound_mut(slow).is_some(), "at half the speed it takes a whole one");
    run(&mut world, 1.0);
    assert!(world.sound_mut(slow).is_none());
    assert!(world.sound_mut(hum).is_some(), "goes on until it is stopped");
    world.stop_sound(hum);
    world.stop_sound(hum);
    assert!(world.sounds().is_empty());
}

#[test]
fn only_so_many_of_a_kind_are_heard_at_once() {
    let mut world = world();
    let first = world.play_sound("drop.ron", Vec3::ZERO);
    let others: Vec<_> = (1..=3).map(|i| world.play_sound("drop.ron", Vec3::X * i as f32)).collect();
    assert!(world.sound_mut(first).is_none(), "the oldest makes room");
    assert!(others.iter().all(|id| world.sound_mut(*id).is_some()));
    let seeds: Vec<_> = world.sounds().iter().map(|sound| sound.seed).collect();
    assert_eq!(seeds, [2, 3, 4], "each is a little different");
}

#[test]
fn sounds_go_along_with_what_makes_them() {
    let mut world = world();
    let actor = world.spawn(AmbientSound, Transform::at(Vec3::Y * 50.0));
    let part = world.find_component::<Speaker>(actor).unwrap();
    world.play_sound_on("hum.txt", part.cast());
    let place = |world: &World| world.sound_location(world.sounds()[0].place);
    assert_eq!(place(&world), Some(Vec3::Y * 50.0));
    world.teleport(actor, Transform::at(Vec3::Y * 80.0));
    assert_eq!(place(&world), Some(Vec3::Y * 80.0));
    world.destroy(actor);
    run(&mut world, 0.05);
    assert!(world.sounds().is_empty());
}

#[test]
fn missing_sounds_do_no_harm() {
    let mut world = world();
    let none = world.play_sound("nothing.ron", Vec3::ZERO);
    assert!(world.sounds().is_empty() && world.sound_mut(none).is_none());
    world.stop_sound(none);
    assert_eq!(world.sound_location(SoundPlace::Everywhere), None);
}

#[test]
fn levels_name_their_music_and_check_every_sound() {
    let level = |music: &str, sound: &str| {
        let text = format!(
            r#"(name: "Test", game_mode: (music: "{music}"), actors: [(class: "AmbientSound", name: "Hum", properties: {{"Sound.sound": "{sound}"}})])"#
        );
        World::from_level(&LevelAsset::parse(&text).unwrap(), Default::default(), assets())
    };
    let world = level("tune.song", "hum.txt").unwrap();
    assert_eq!(world.music.song.as_str(), "tune.song");
    let saved = world.save_level();
    assert!(saved.contains(r#"music: "tune.song""#), "{saved}");
    let error = level("tone.song", "hum.txt").err().unwrap().to_string();
    assert!(error.contains("there is no tone.song"), "{error}");
    let error = level("", "ham.txt").err().unwrap().to_string();
    assert!(error.contains("`Hum`") && error.contains("there is no ham.txt"), "{error}");
}
