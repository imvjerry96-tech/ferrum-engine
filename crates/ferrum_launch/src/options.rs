use std::{path::PathBuf, str::FromStr};

use ferrum_engine::{Rotator, Vec3};
use ferrum_net::{PORT, Weather};
use ferrum_render::{DebugView, View};

use crate::{Area, Script};

pub const HELP: &str = "\
Options:
  --edit              open the level in the editor
  --check             look for mistakes in everything the game is made of
  --pack FILE         put this program and all it needs into one file that runs
                      on any computer
  --level FILE        play another level, from the game's content or anywhere else
  --content FOLDER    take levels, models and the rest from another folder
  --size WxH          size of the image or window (1600x900)
  --scale N           size of the letters in the editor without a window (1)
  --view NAME         show a buffer: Lit, BaseColor, Normal, Material, Indirect,
                      Reflection, Motion, Depth, Clusters or Triangles
  --camera X,Y,Z,PITCH,YAW
                      look from a fixed place instead of the player's camera
  --no-rays           do without ray tracing
  --resolution SHARE  how many of the pixels are really drawn in each direction,
                      from 0.5 to 1; the images before fill in the rest. `auto`
                      draws 1440 lines at most, as windows do anyway
  --no-vsync          do not wait for the display
  --mute              no sound
  --language NAME     show texts in this language, such as en
  --no-interface      leave out menus, bars and hints; a fixed camera does as well
  --input SCRIPT      play recorded input, for example
                      \"0 +W; 1.2 +SpaceBar; 1.3 -SpaceBar; 2 MouseX=200; 3 >shot.png\"
                      (press, release, move the mouse, save an image); in menus
                      !resume clicks a button, @640,360 moves the pointer and
                      'Hello_you types
  --exit-after SECS   stop by itself
  --load FILE         go on with a saved game
  --saves FOLDER      where saved games are; without a window they are otherwise
                      forgotten in the end

With others:
  --host              let others into this game
  --relay PORT        forward packets between two computers that cannot reach
                      each other; a room of its own
  --via ADDRESS       the relay a host introduces itself to, for guests who
                      cannot answer it directly
  --join ADDRESS      take part in the game of another computer, such as
                      192.168.1.20; `lan` looks for one in the local network
  --serve             run the game for others, without a window and a player
  --port N            where the game can be found (7777)
  --name NAME         what others call you

Without a window:
  --headless          no window, 60 steps per second of game time
  --frames N          how many steps to run (60)
  --screenshot FILE   save the last frame as PNG
  --save FILE         save the game at the end, for --load
  --live              draw every step like a window does; images then show what
                      a player sees in motion instead of a still, noise-free one
  --movie FILE        film every step as a video, drawn like --live; needs ffmpeg
  --sound FILE        record what the player hears as a WAV file
  --hear NAME         instead of playing, describe a sound of the game in numbers;
                      with --sound it is recorded, with --exit-after cut off
  --dump-state        print where every actor ended up, what can be heard, and
                      what the interface shows
  --map AREA          print the level at the end as text, seen from above: where
                      one can walk, how high, what is in the way and who is where.
                      `all`, or a part of it in cm: X,Y,X,Y. One more number leaves
                      out what is higher, like a roof: all,300
  --bench             measure how long frames take
  --players N         let so many play together; images show what each of them
                      sees, and every --input is for the next of them
  --lag MS, --jitter MS, --loss PERCENT
                      how bad the network between them is: how long an answer
                      takes, how unevenly, and how much never arrives
  --describe NAME     instead of playing, describe a class, a part or a script
                      with its properties; `classes` lists them all, `functions`
                      lists what scripts can call
  --describe-md       with --describe: the dump as markdown headings, so a
                      file of it can be grepped without reading source

With --pack:
  --small             leave out what can be calculated again: a much smaller file,
                      whose first start takes a few seconds longer
  --program FILE      pack this program instead, such as one built for Windows

In the window: F1 next buffer, F3 how fast it is, F5 reload the level, F6 save the
game, F7 go on from there, F11 full screen, F12 screenshot, Esc menu or free the
mouse. Files that change on disk are taken in while the game runs.";

/// Settings from the command line.
#[derive(Clone, Debug)]
pub struct Options {
    pub help: bool,
    pub edit: bool,
    pub check: bool,
    pub pack: Option<PathBuf>,
    pub small: bool,
    pub program: Option<PathBuf>,
    pub headless: bool,
    pub level: Option<PathBuf>,
    pub content: Option<PathBuf>,
    pub load: Option<PathBuf>,
    pub save: Option<PathBuf>,
    pub saves: Option<PathBuf>,
    pub size: [u32; 2],
    pub scale: f32,
    pub view: DebugView,
    pub camera: Option<View>,
    pub rays: bool,
    /// 0 if it depends on the size of the image, None if nobody said anything.
    pub resolution: Option<f32>,
    pub vsync: bool,
    pub mute: bool,
    pub language: Option<String>,
    pub interface: bool,
    /// What the player does, and what the others do if several play together.
    pub input: Script,
    pub other_inputs: Vec<Script>,
    pub host: bool,
    pub serve: bool,
    pub join: Option<String>,
    /// A room the host and its guests meet in when they cannot reach each other.
    pub relay: Option<u16>,
    /// The relay a host introduces itself to.
    pub via: Option<String>,
    pub port: u16,
    pub name: Option<String>,
    pub players: usize,
    pub weather: Weather,
    pub exit_after: Option<f32>,
    pub frames: u32,
    pub screenshot: Option<PathBuf>,
    pub live: bool,
    pub movie: Option<PathBuf>,
    pub cinematic: Option<PathBuf>,
    /// Start a cinematic in the middle instead of at its first frame.
    pub cinematic_start: f32,
    pub sound: Option<PathBuf>,
    pub hear: Option<String>,
    pub describe: Option<String>,
    pub describe_md: bool,
    pub dump_state: bool,
    pub map: Option<Area>,
    pub bench: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            help: false,
            edit: false,
            check: false,
            pack: None,
            small: false,
            program: None,
            headless: false,
            level: None,
            content: None,
            load: None,
            save: None,
            saves: None,
            size: [1600, 900],
            scale: 1.0,
            view: DebugView::Lit,
            camera: None,
            rays: true,
            resolution: None,
            vsync: true,
            mute: false,
            language: None,
            interface: true,
            input: Script::default(),
            other_inputs: Vec::new(),
            host: false,
            serve: false,
            join: None,
            relay: None,
            via: None,
            port: PORT,
            name: None,
            players: 1,
            weather: Weather::default(),
            exit_after: None,
            frames: 60,
            screenshot: None,
            live: false,
            movie: None,
            cinematic: None,
            cinematic_start: 0.0,
            sound: None,
            hear: None,
            describe: None,
            describe_md: false,
            dump_state: false,
            map: None,
            bench: false,
        }
    }
}

impl Options {
    pub fn parse(arguments: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut options = Self::default();
        let mut has_input = false;
        let mut arguments = arguments.into_iter();
        while let Some(name) = arguments.next() {
            let mut value = || arguments.next().ok_or_else(|| format!("{name} needs a value; try --help"));
            match name.as_str() {
                "--help" | "-h" => options.help = true,
                "--edit" => options.edit = true,
                "--check" => options.check = true,
                "--pack" => options.pack = Some(value()?.into()),
                "--small" => options.small = true,
                "--program" => options.program = Some(value()?.into()),
                "--headless" => options.headless = true,
                "--no-rays" => options.rays = false,
                "--resolution" => {
                    options.resolution = Some(match value()?.as_str() {
                        "auto" => 0.0,
                        share => number::<f32>(&name, share)?.clamp(0.5, 1.0),
                    });
                }
                "--no-vsync" => options.vsync = false,
                "--mute" => options.mute = true,
                "--no-interface" => options.interface = false,
                "--language" => options.language = Some(value()?),
                "--live" => options.live = true,
                "--dump-state" => options.dump_state = true,
                "--map" => (options.map, options.headless) = (Some(value()?.parse()?), true),
                "--bench" => options.bench = true,
                "--level" => options.level = Some(value()?.into()),
                "--content" => options.content = Some(value()?.into()),
                "--load" => options.load = Some(value()?.into()),
                "--save" => options.save = Some(value()?.into()),
                "--saves" => options.saves = Some(value()?.into()),
                "--screenshot" => options.screenshot = Some(value()?.into()),
                "--movie" => options.movie = Some(value()?.into()),
                "--cinematic" => options.cinematic = Some(value()?.into()),
                "--cinematic-start" => options.cinematic_start = number(&name, &value()?)?,
                "--sound" => options.sound = Some(value()?.into()),
                "--hear" => options.hear = Some(value()?),
                "--describe" => options.describe = Some(value()?),
                "--describe-md" => options.describe_md = true,
                "--scale" => options.scale = number::<f32>(&name, &value()?)?.clamp(0.5, 4.0),
                "--frames" => options.frames = number(&name, &value()?)?,
                "--exit-after" => options.exit_after = Some(number(&name, &value()?)?),
                "--size" => {
                    let text = value()?;
                    let (width, height) = text.split_once('x').ok_or("--size looks like 1600x900")?;
                    options.size = [number(&name, width)?, number(&name, height)?];
                    if options.size.iter().any(|s| !(16..=8192).contains(s)) {
                        return Err("--size has to be between 16 and 8192 pixels".into());
                    }
                }
                "--view" => {
                    let text = value()?;
                    options.view = DebugView::from_name(&text)
                        .ok_or_else(|| format!("no view `{text}`; there are: {:?}", DebugView::ALL))?;
                }
                "--camera" => {
                    let numbers: Vec<f32> =
                        value()?.split(',').map(|n| number(&name, n.trim())).collect::<Result<_, _>>()?;
                    let [x, y, z, pitch, yaw] = numbers[..] else {
                        return Err("--camera looks like 0,0,200,-10,90".into());
                    };
                    options.camera = Some(View {
                        location: Vec3::new(x, y, z),
                        rotation: Rotator::new(pitch, yaw, 0.0),
                        ..View::default()
                    });
                }
                "--input" => {
                    let script = Script::parse(&value()?).map_err(|e| format!("--input: {e}"))?;
                    if std::mem::replace(&mut has_input, true) {
                        options.other_inputs.push(script);
                    } else {
                        options.input = script;
                    }
                }
                "--host" => options.host = true,
                "--serve" => (options.serve, options.headless) = (true, true),
                "--join" => options.join = Some(value()?),
                "--relay" => options.relay = Some(number(&name, &value()?)?),
                "--via" => options.via = Some(value()?),
                "--port" => options.port = number(&name, &value()?)?,
                "--name" => options.name = Some(value()?),
                "--players" => {
                    options.players = number(&name, &value()?)?;
                    if !(1..=8).contains(&options.players) {
                        return Err("--players can be from 1 to 8".into());
                    }
                }
                // There and back, but each packet only goes one way.
                "--lag" => options.weather.lag = number::<f64>(&name, &value()?)?.max(0.0) / 2000.0,
                "--jitter" => options.weather.jitter = number::<f64>(&name, &value()?)?.max(0.0) / 2000.0,
                "--loss" => options.weather.loss = number::<f64>(&name, &value()?)?.clamp(0.0, 100.0) / 100.0,
                _ => return Err(format!("unknown option {name}; try --help")),
            }
        }
        if options.players > 1 && (options.host || options.serve || options.join.is_some()) {
            return Err(
                "--players has everybody in one program, so it does not go with --host, --serve or --join".into()
            );
        }
        if options.relay.is_some() && (options.host || options.serve || options.join.is_some()) {
            return Err("--relay is a room of its own: it does not go with --host, --serve or --join".into());
        }
        if options.via.is_some() && !(options.host || options.serve) {
            return Err("--via names a relay for a host: put --host or --serve beside it".into());
        }
        if options.join.is_some() && (options.host || options.serve) {
            return Err("nobody can be host and guest at the same time".into());
        }
        if options.players > 1 && !options.headless {
            return Err("--players only works together with --headless".into());
        }
        if options.join.is_some() && options.load.is_some() {
            return Err("only the host can load a game".into());
        }
        if options.save.is_some() && !options.headless {
            return Err("--save only works together with --headless; in a window, F6 saves the game".into());
        }
        if options.cinematic.is_some() && !options.headless && (options.serve || options.join.is_some()) {
            return Err("--cinematic is not available in server or join mode".into());
        }
        if options.other_inputs.len() >= options.players {
            return Err(format!("there are more --input than --players, which is {}", options.players));
        }
        Ok(options)
    }
}

fn number<T: FromStr>(name: &str, text: &str) -> Result<T, String> {
    text.parse().map_err(|_| format!("{name}: `{text}` is not a valid number"))
}

#[cfg(test)]
mod tests {
    use ferrum_engine::Vec2;

    use super::*;

    fn parse(line: &str) -> Result<Options, String> {
        Options::parse(line.split_whitespace().map(String::from))
    }

    #[test]
    fn reads_options_and_explains_mistakes() {
        let options = parse("--headless --size 640x360 --frames 90 --view normal --no-rays").unwrap();
        assert!(options.headless && !options.rays && options.vsync);
        assert_eq!((options.size, options.frames, options.view), ([640, 360], 90, DebugView::Normal));

        let camera = parse("--camera 1,2,-3,-10,90").unwrap().camera.unwrap();
        assert_eq!((camera.location, camera.rotation), (Vec3::new(1.0, 2.0, -3.0), Rotator::new(-10.0, 90.0, 0.0)));

        assert_eq!(parse("--camera 1,2").unwrap_err(), "--camera looks like 0,0,200,-10,90");
        assert_eq!(parse("--size big").unwrap_err(), "--size looks like 1600x900");
        assert_eq!(parse("--frames x").unwrap_err(), "--frames: `x` is not a valid number");
        assert_eq!(parse("--frames").unwrap_err(), "--frames needs a value; try --help");
        assert!(parse("--view Teapot").unwrap_err().contains("BaseColor"));
        let map = |area: &str| parse(&format!("--map {area}")).map(|options| options.map.unwrap());
        assert_eq!(map("all"), Ok(Area::default()));
        assert_eq!(map("all,300").unwrap().top, Some(300.0));
        let corners = Some((Vec2::new(-10.0, 5.0), Vec2::new(30.0, 20.0)));
        assert_eq!(map("30,5,-10,20"), Ok(Area { corners, top: None }));
        assert_eq!(map("30,5,-10,20,-100"), Ok(Area { corners, top: Some(-100.0) }));
        for wrong in ["everything", "1,2,3", "1,2,1,4", "1,2,3,4,5,6"] {
            assert!(map(wrong).unwrap_err().contains("x,y,x,y"), "{wrong}");
        }
        let resolutions = ["", "auto", "0.75", "7"].map(|share| match share {
            "" => parse("").unwrap().resolution,
            share => parse(&format!("--resolution {share}")).unwrap().resolution,
        });
        assert_eq!(resolutions, [None, Some(0.0), Some(0.75), Some(1.0)]);
        assert!(parse("--fly").unwrap_err().contains("unknown option --fly"));
    }

    #[test]
    fn several_players_each_have_their_own_input() {
        let line = "--headless --players 3 --lag 80 --loss 5 --input 0_+W --input 1_+D";
        let options = Options::parse(line.split_whitespace().map(|word| word.replace('_', " "))).unwrap();
        assert_eq!((options.players, options.other_inputs.len()), (3, 1));
        assert_eq!((options.weather.lag, options.weather.loss), (0.04, 0.05));
        assert_ne!(options.input, options.other_inputs[0]);
        assert!(parse("--headless --players 9").unwrap_err().contains("from 1 to 8"));
        assert!(parse("--players 2").unwrap_err().contains("--headless"));
        assert!(parse("--host --join lan").unwrap_err().contains("at the same time"));
        assert!(parse("--serve").unwrap().headless);
        let twice = ["--input", "0 +W", "--input", "0 +D"].map(str::to_owned);
        assert!(Options::parse(twice).unwrap_err().contains("more --input"));
    }
}
