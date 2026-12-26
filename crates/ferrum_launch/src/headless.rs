use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    fs,
    io::{self, Write},
    thread,
    time::{Duration, Instant},
};

use ferrum_audio::{Heard, WavFile, report};
use ferrum_engine::{BoxInfo, Cinematic, Player, World, components::CharacterMovement};
use ferrum_net::{Air, Rough};
use ferrum_render::{
    Capture, DrawList, Gpu, RenderScene, Renderer, View,
    wgpu::{Extent3d, PollType, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages, TextureView},
};

use crate::{
    Game, Options, Script, Session,
    map::map,
    movie::{Movie, Recorder},
    pack,
    saves::write_safely,
    session::save_png,
};

const STEP: f32 = 1.0 / 60.0;
/// Seconds of the game until everybody has to be there.
const LONGEST_WAIT: f32 = 30.0;

/// Everybody who plays in this program. Most of the time that is one.
struct Party {
    sessions: Vec<Session>,
    scripts: Vec<Script>,
    /// One for each of them, once there is something to draw.
    renderers: Vec<Renderer>,
}

impl Party {
    /// Returns when all of them are in the game.
    fn gather(game: Game, options: &Options) -> Result<Self, Box<dyn Error>> {
        let first = Session::start_with(game, options)?;
        let assets = first.world.assets().clone();
        let mut sessions = vec![first];
        if options.players > 1 {
            let air = Air::default();
            let wire = |seed: usize| Rough::new(air.wire(), options.weather, seed as u64);
            let host = sessions[0].host(wire(0), false);
            // Only the host has got anything to load or to keep.
            let of_guest = Options { load: None, saves: None, ..options.clone() };
            for number in 1..options.players {
                let mut session = Session::start_in(game, assets.clone(), &of_guest)?;
                session.join(wire(number), host);
                sessions.push(session);
            }
        }
        for session in &mut sessions {
            session.world.look_at_place(options.camera.map(|view| view.location));
        }
        let mut scripts = vec![options.input.clone()];
        scripts.extend(options.other_inputs.iter().cloned());
        scripts.resize(sessions.len(), Script::default());
        let mut party = Self { sessions, scripts, renderers: Vec::new() };
        // A guest that waits for the others keeps real time too, for the same
        // reason the frame loop below does: the handshake runs on game time, so
        // a wait loop that races would spend the guest's patience before an
        // answer that arrives in real time — through a relay perhaps — can be
        // read. The anchor is taken once.
        let paced = party.sessions[0].is_online() && options.players == 1;
        let anchor = Instant::now();
        let mut left = LONGEST_WAIT;
        let mut frame = 0u32;
        while !party.sessions.iter().all(Session::is_playing) {
            if paced {
                let target = Duration::from_secs_f64(f64::from(frame) * f64::from(STEP));
                let spent = anchor.elapsed();
                if spent < target {
                    thread::sleep(target - spent);
                }
            }
            left -= STEP;
            if left < 0.0 {
                return Err("some of the players do not get into the game".into());
            }
            for session in &mut party.sessions {
                session.tick(STEP, options.size);
            }
            frame += 1;
        }
        Ok(party)
    }

    fn renderers(&mut self, options: &Options) -> Result<&mut [Renderer], Box<dyn Error>> {
        if self.renderers.is_empty() {
            let gpu = Gpu::headless()?;
            for _ in &self.sessions {
                let mut renderer = Renderer::new(gpu.clone());
                renderer.debug_view = options.view;
                renderer.allow_ray_tracing = options.rays;
                renderer.resolution = options.resolution.unwrap_or(1.0);
                self.renderers.push(renderer);
            }
        }
        Ok(&mut self.renderers)
    }

    /// What everybody sees, side by side.
    fn capture(&mut self) -> Capture {
        let images: Vec<_> = self.renderers.iter_mut().map(Renderer::capture).collect();
        side_by_side(images)
    }
}

/// How many images are in a row, and how many rows there are.
fn arrangement(images: usize) -> [usize; 2] {
    let columns = (1..).find(|columns| columns * columns >= images).unwrap_or(1);
    [columns, images.div_ceil(columns)]
}

/// All images have to have the same size.
fn side_by_side(mut images: Vec<Capture>) -> Capture {
    if images.len() == 1 {
        return images.remove(0);
    }
    let [columns, rows] = arrangement(images.len());
    let (width, height) = (images[0].width as usize, images[0].height as usize);
    let mut rgba = vec![0; width * columns * height * rows * 4];
    for (index, image) in images.iter().enumerate() {
        let (left, top) = (index % columns * width, index / columns * height);
        for (y, row) in image.rgba.chunks_exact(width * 4).enumerate() {
            let start = ((top + y) * width * columns + left) * 4;
            rgba[start..start + row.len()].copy_from_slice(row);
        }
    }
    Capture { width: (width * columns) as u32, height: (height * rows) as u32, rgba }
}

pub fn run(game: Game, options: &Options) -> Result<(), Box<dyn Error>> {
    let mut party = Party::gather(game, options)?;
    // The camera of a cinematic replaces the camera of the player, step by step.
    let mut cinematic = match &options.cinematic {
        Some(path) => {
            let text = fs::read_to_string(path)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            let cinematic = Cinematic::parse(&text)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            let mut player = Player::new(cinematic);
            if options.cinematic_start > 0.0 {
                player.seek(options.cinematic_start);
            }
            Some(player)
        }
        None => None,
    };
    let mut options = options.clone();
    let frames = match (options.exit_after, options.serve) {
        (Some(seconds), _) => (seconds / STEP).round() as u32,
        (None, true) => u32::MAX,
        (None, false) => options.frames,
    };
    let live = options.live || options.movie.is_some();
    // Whoever plays with other computers keeps real time. The anchor is taken
    // once: measuring against a clock that started here means a slow first
    // frame makes the rest catch up to the anchor instead of racing on.
    let paced = party.sessions[0].is_online() && options.players == 1;
    let anchor = Instant::now();
    let [columns, rows] = arrangement(party.sessions.len()).map(|count| count as u32);
    let size = [options.size[0] * columns, options.size[1] * rows];
    let mut movie = options.movie.as_deref().map(|path| Movie::start(path, size)).transpose()?;
    // The sound of a movie needs a file until the movie is finished.
    let sound = options.sound.clone().or_else(|| Some(options.movie.as_ref()?.with_extension("wav")));
    let listens = sound.is_some() || options.dump_state || options.bench;
    let mut recorder = listens.then(|| Recorder::start(sound.as_deref(), STEP)).transpose()?;
    let mut times = Times::default();
    for frame in 0..frames {
        let time = f64::from(frame) * f64::from(STEP);
        if paced {
            let target = Duration::from_secs_f64(time);
            let spent = anchor.elapsed();
            if spent < target {
                thread::sleep(target - spent);
            }
        }
        let (mut images, mut goes_on) = (Vec::new(), true);
        for (session, script) in party.sessions.iter_mut().zip(&mut party.scripts) {
            images.extend(script.play(time, |input| session.handle(input)));
            goes_on &= session.tick(STEP, options.size);
            times.game.push(session.times.game);
            times.interface.push(session.times.interface);
        }
        if let Some(player) = cinematic.as_mut() {
            player.update(&mut party.sessions[0].world, STEP)?;
            options.camera = player.camera().map(|place| View {
                location: place.translation,
                rotation: place.rotator(),
                field_of_view: options.camera.map(|view| view.field_of_view).unwrap_or(90.0),
            });
        }
        if let Some(recorder) = &mut recorder {
            let started = Instant::now();
            recorder.listen(party.sessions[0].sound_scene())?;
            times.sound.push(milliseconds(started));
        }
        if frame + 1 == frames || !goes_on {
            images.extend(options.screenshot.clone());
        }
        if images.is_empty() && !live && !options.bench {
            if goes_on {
                continue;
            }
            break;
        }

        // Starting the graphics card takes a moment, so only do it for images.
        party.renderers(&options)?;
        for (session, renderer) in party.sessions.iter_mut().zip(&mut party.renderers) {
            if live || images.is_empty() {
                times.measure(session, renderer, &options)?;
            } else {
                // Averages many views of the same moment, which leaves no noise.
                let scene = describe_view(session, &options);
                renderer.cut();
                (0..64).for_each(|_| renderer.render(&scene, options.size));
            }
        }
        if movie.is_some() || !images.is_empty() {
            let image = party.capture();
            for path in images {
                save_png(&image, &path)?;
            }
            if let Some(movie) = &mut movie {
                movie.add(&image)?;
            }
        }
        if !goes_on {
            break;
        }
    }
    if let Some(path) = &options.save {
        let file = party.sessions[0].saved_game()?;
        write_safely(path, &file).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    party.sessions.iter_mut().for_each(Session::keep);
    let heard = recorder.as_ref().map(|recorder| recorder.mixer.heard()).unwrap_or_default();
    recorder.map_or(Ok(()), Recorder::finish)?;
    if let (Some(movie), Some(sound)) = (movie, &sound) {
        movie.finish(sound)?;
        if options.sound.is_none() {
            fs::remove_file(sound)?;
        }
    }
    if options.dump_state {
        let mut out = io::stdout();
        for (index, session) in party.sessions.iter().enumerate() {
            if party.sessions.len() > 1 {
                writeln!(out, "---- Player {}, {} ----", index + 1, if index == 0 { "the host" } else { "a guest" })?;
            }
            let sounds = if index == 0 { describe_sounds(&heard) } else { String::new() };
            let texts = [describe(&session.world), sounds, describe_interface(&session.world)];
            writeln!(out, "{}{}", texts.concat(), session.status())?;
        }
    }
    if let Some(area) = &options.map {
        write!(io::stdout(), "{}", map(&mut party.sessions[0].world, area))?;
    }
    let Party { sessions, renderers, .. } = &mut party;
    if let (true, Some(renderer), Some(session)) = (options.bench, renderers.first(), sessions.first_mut()) {
        let [width, height] = options.size;
        let triangles = renderer.triangle_count(&describe_view(session, &options)) as f64 / 1e6;
        let [seen, shadows] = renderer.clusters_drawn();
        let mut out = io::stdout();
        write!(out, "{}, {width}x{height}", renderer.gpu().name())?;
        let [across, down] = renderer.drawn_size(options.size);
        writeln!(out, "{}", if across < width { format!(" from {across}x{down}") } else { String::new() })?;
        writeln!(
            out,
            "{triangles:.1} million triangles, of which {seen} groups of 128 are drawn, {shadows} for shadows"
        )?;
        writeln!(out, "{}", times.report())?;
    }
    Ok(())
}

/// Tells what a sound is like.
pub fn hear(game: Game, name: &str, options: &Options) -> Result<(), Box<dyn Error>> {
    let assets = pack::content(&game, options)?;
    let sound = assets.sound(name)?;
    let length = sound.length().unwrap_or_else(|| {
        let waves = sound.layers.iter().flat_map(|layer| &layer.waves);
        waves.map(|wave| wave.seconds()).fold(5.0, f32::max)
    });
    let moments = report::play_alone(&sound, options.exit_after.unwrap_or(length), 0);
    write!(io::stdout(), "{name}: {}", report::describe(&moments, 16))?;
    if let Some(path) = &options.sound {
        let mut file = WavFile::create(path)?;
        file.write(&moments)?;
        file.finish()?;
    }
    Ok(())
}

/// One line per actor, in a form that is easy to read and to search.
fn describe(world: &World) -> String {
    let mut text = format!("time {:.3} s, {} actors\n", world.time(), world.actor_count());
    for id in world.actor_ids() {
        let transform = world.actor_transform(id);
        let (p, r) = (transform.translation, transform.rotator());
        text += &format!(
            "{} ({}) at ({:.1}, {:.1}, {:.1}) facing ({:.1}, {:.1}, {:.1})",
            world.actor_name(id),
            world.actor_class(id),
            p.x,
            p.y,
            p.z,
            r.pitch,
            r.yaw,
            r.roll,
        );
        if let Some(movement) = world.find_component::<CharacterMovement>(id).and_then(|c| world.component(c)) {
            let v = movement.velocity();
            text += &format!(", {:?} at ({:.1}, {:.1}, {:.1}) cm/s", movement.mode(), v.x, v.y, v.z);
        }
        text.push('\n');
    }
    text
}

/// One line per sound, the loudest first.
fn describe_sounds(heard: &[Heard]) -> String {
    let line = |sound: &Heard| {
        let place = sound.distance.map_or("everywhere".to_owned(), |metres| format!("{metres:.1} m away"));
        format!("sound {} at {:.1} dB, {place}\n", sound.name, sound.decibels)
    };
    heard.iter().map(line).collect()
}

/// One line per box that says something or can be used, from back to front.
fn describe_interface(world: &World) -> String {
    let line = |info: BoxInfo| {
        let (min, size) = (info.rect.min, info.rect.size());
        let mut text = info.widget.clone();
        for word in [info.role, &info.name] {
            if !word.is_empty() {
                text += &format!(" {word}");
            }
        }
        if !info.text.is_empty() {
            text += &format!(" {:?}", info.text);
        }
        text += &format!(" at ({:.0}, {:.0}), {:.0} by {:.0} pixels", min.x, min.y, size.x, size.y);
        text += if info.is_enabled { "" } else { ", locked" };
        text += if info.is_focused { ", has the focus" } else { "" };
        text + "\n"
    };
    world.ui.boxes().into_iter().map(line).collect()
}

/// What to draw, as the command line asks.
fn describe_view(session: &mut Session, options: &Options) -> RenderScene {
    let mut scene = session.scene(options.camera);
    if !options.interface {
        scene.interface = DrawList::default();
    }
    scene
}

/// Where the time goes, in milliseconds.
#[derive(Default)]
struct Times {
    game: Vec<f32>,
    interface: Vec<f32>,
    sound: Vec<f32>,
    record: Vec<f32>,
    /// On the graphics card, for every image.
    passes: Vec<BTreeMap<&'static str, f32>>,
    window: Option<TextureView>,
}

/// Some passes happen several times for one image, like that for shadows.
fn sums(times: Vec<(&'static str, f32)>) -> BTreeMap<&'static str, f32> {
    let mut sums = BTreeMap::new();
    for (pass, time) in times {
        *sums.entry(pass).or_default() += time;
    }
    sums
}

/// The first images bring everything to the graphics card, which a player
/// waits for only once.
const START: usize = 5;

/// The average and the longest.
fn summary(times: &[f32]) -> (f32, f32) {
    let times = times.get(START..).filter(|rest| !rest.is_empty()).unwrap_or(times);
    let sum: f32 = times.iter().sum();
    (sum / times.len().max(1) as f32, times.iter().copied().fold(0.0, f32::max))
}

fn milliseconds(started: Instant) -> f32 {
    started.elapsed().as_secs_f32() * 1e3
}

impl Times {
    fn measure(
        &mut self,
        session: &mut Session,
        renderer: &mut Renderer,
        options: &Options,
    ) -> Result<(), Box<dyn Error>> {
        let started = Instant::now();
        let scene = describe_view(session, &options);
        if std::mem::take(&mut session.has_jumped) {
            renderer.cut();
        }
        renderer.render(&scene, options.size);
        // As if there was a window.
        let format = TextureFormat::Rgba8Unorm;
        let window = self.window.get_or_insert_with(|| {
            let [width, height] = options.size;
            let texture = renderer.gpu().device.create_texture(&TextureDescriptor {
                label: Some("measured"),
                size: Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format,
                usage: TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            texture.create_view(&Default::default())
        });
        renderer.show(window, format);
        self.record.push(milliseconds(started));
        self.passes.push(sums(renderer.gpu_times()));
        renderer.gpu().device.poll(PollType::wait_indefinitely())?;
        Ok(())
    }

    fn report(&self) -> String {
        let names: BTreeSet<_> = self.passes.iter().flat_map(|image| image.keys().copied()).collect();
        let of_pass = |pass: &str| -> Vec<f32> {
            self.passes.iter().map(|image| image.get(pass).copied().unwrap_or_default()).collect()
        };
        let mut passes: Vec<_> = names.into_iter().map(|pass| (pass, summary(&of_pass(pass)).0)).collect();
        let whole: Vec<f32> = self.passes.iter().map(|image| image.values().sum()).collect();
        let (total, longest) = summary(&whole);
        let line = |what: &str, times: &[f32]| {
            let (average, longest) = summary(times);
            format!("{what} {average:7.3} ms, {longest:.3} at most")
        };
        let mut lines = vec![
            line("game logic  ", &self.game),
            line("interface   ", &self.interface),
            line("sound       ", &self.sound),
            line("draw calls  ", &self.record),
            format!("graphics     {total:7.3} ms, {longest:.3} at most, {:.0} images per second", 1e3 / total),
        ];
        passes.sort_by(|a, b| b.1.total_cmp(&a.1));
        lines.extend(passes.iter().map(|(pass, time)| format!("  {pass:<24} {time:7.3} ms")));
        lines.extend(self.slowest());
        lines.join("\n")
    }

    /// The frames that a player may have noticed.
    fn slowest(&self) -> Option<String> {
        let at = |times: &[f32], frame: usize| times.get(frame).copied().unwrap_or_default();
        let parts = |frame| [&self.game, &self.sound, &self.record].map(|times| at(times, frame));
        let mut frames: Vec<_> = (START..self.record.len()).map(|frame| (frame, parts(frame).iter().sum())).collect();
        frames.sort_by(|a: &(usize, f32), b| b.1.total_cmp(&a.1));
        let usual = frames.get(frames.len() / 2)?.1;
        let few = frames.get(frames.len() / 100)?.1;
        let tell = |(frame, time): &(usize, f32)| {
            let [game, sound, record] = parts(*frame);
            let moment = *frame as f32 * STEP;
            format!("  {time:.1} ms after {moment:.2} s: game {game:.1}, sound {sound:.1}, draw calls {record:.1}")
        };
        let list: Vec<_> = frames.iter().take(8).map(tell).collect();
        Some(format!("processor {usual:.2} ms usually, one frame in a hundred over {few:.2} ms\n{}", list.join("\n")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pass_of_an_image_counts() {
        // Shadows are drawn once for each part of the view.
        let image = sums(vec![("shadows", 1.0), ("sky", 0.5), ("shadows", 2.5)]);
        assert_eq!(image, BTreeMap::from([("shadows", 3.5), ("sky", 0.5)]));
        let times = Times { passes: vec![image; 3], ..Times::default() };
        let report = times.report();
        assert!(report.contains("graphics       4.000 ms, 4.000 at most, 250 images per second"), "{report}");
        assert!(report.contains("shadows                    3.500 ms"), "{report}");
    }
}
