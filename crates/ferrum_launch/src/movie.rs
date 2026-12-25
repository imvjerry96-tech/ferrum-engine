use std::{
    error::Error,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
};

use ferrum_asset::sound::RATE;

use ferrum_audio::{Mixer, SoundScene, WavFile};
use ferrum_render::Capture;

/// Hears everything the player hears.
pub struct Recorder {
    pub mixer: Mixer,
    /// Seconds between two steps of the game.
    step: f32,
    file: Option<WavFile>,
}

impl Recorder {
    /// Without a file, it only listens.
    pub fn start(path: Option<&Path>, step: f32) -> Result<Self, Box<dyn Error>> {
        let create = |path: &Path| WavFile::create(path).map_err(|e| format!("{}: {e}", path.display()));
        Ok(Self { mixer: Mixer::default(), step, file: path.map(create).transpose()? })
    }

    pub fn listen(&mut self, scene: SoundScene) -> Result<(), Box<dyn Error>> {
        self.mixer.update(scene);
        let mut moments = vec![[0.0; 2]; (self.step * RATE as f32).round() as usize];
        self.mixer.render(&mut moments);
        if let Some(file) = &mut self.file {
            file.write(&moments)?;
        }
        Ok(())
    }

    pub fn finish(self) -> Result<(), Box<dyn Error>> {
        Ok(self.file.map_or(Ok(()), WavFile::finish)?)
    }
}

/// Hands images to ffmpeg, which turns them into a video.
pub struct Movie {
    encoder: Child,
    path: PathBuf,
}

impl Movie {
    pub fn start(path: &Path, [width, height]: [u32; 2]) -> Result<Self, Box<dyn Error>> {
        let encoder = Command::new("ffmpeg")
            .args(["-loglevel", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgba", "-framerate", "60"])
            .args(["-video_size", &format!("{width}x{height}"), "-i", "-"])
            // Most players only show this kind of video, which needs even sizes.
            .args(["-pix_fmt", "yuv420p", "-vf", "crop=trunc(iw/2)*2:trunc(ih/2)*2", "-movflags", "+faststart"])
            .arg(silent(path))
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|error| format!("--movie needs ffmpeg: {error}"))?;
        Ok(Self { encoder, path: path.to_owned() })
    }

    pub fn add(&mut self, image: &Capture) -> Result<(), Box<dyn Error>> {
        let input = self.encoder.stdin.as_mut().expect("open until the movie is finished");
        Ok(input.write_all(&image.rgba).map_err(|error| format!("ffmpeg stopped: {error}"))?)
    }

    /// Adds the sound, which is in a file of its own.
    pub fn finish(mut self, sound: &Path) -> Result<(), Box<dyn Error>> {
        drop(self.encoder.stdin.take());
        check(self.encoder.wait()?)?;
        let silent = silent(&self.path);
        let mut join = Command::new("ffmpeg");
        join.args(["-loglevel", "error", "-y", "-i"]).arg(&silent).arg("-i").arg(sound);
        join.args(["-c:v", "copy", "-c:a", "aac", "-b:a", "256k", "-movflags", "+faststart"]);
        check(join.arg(&self.path).status()?)?;
        Ok(fs::remove_file(silent)?)
    }
}

/// The pictures alone, until the sound is added.
fn silent(path: &Path) -> PathBuf {
    path.with_extension("silent.mp4")
}

fn check(result: ExitStatus) -> Result<(), Box<dyn Error>> {
    if result.success() { Ok(()) } else { Err(format!("ffmpeg failed: {result}").into()) }
}
