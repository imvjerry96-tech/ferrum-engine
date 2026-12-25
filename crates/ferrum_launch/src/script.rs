use std::{error, fmt, path::PathBuf};

use ferrum_engine::{Name, Vec2};

/// Something the player does, in front of a window or in a script.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Press(Name),
    /// A key is held for so long that it counts again.
    Repeat(Name),
    Release(Name),
    /// Mice and sticks.
    Axis(Name, f32),
    /// The place of the mouse pointer, in pixels.
    Pointer(Vec2),
    /// A click on a box of a menu, by its name or its text.
    Click(String),
    Text(String),
    /// Letters that are not finished yet.
    Marked(String),
}

/// Recorded input: what happens at which second of the game.
///
/// Steps are separated by `;` or line breaks. Each has a time, followed by any
/// number of `+Key` (press), `-Key` (release), `Axis=amount` (move), `!name`
/// (click on a button), `@640,360` (move the pointer), `'text` (type, with `_`
/// for spaces) and `>file.png` (save an image).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Script {
    /// Sorted by time.
    steps: Vec<(f64, Step)>,
    next: usize,
}

#[derive(Clone, Debug, PartialEq)]
enum Step {
    Do(Input),
    Screenshot(PathBuf),
}

#[derive(Debug, PartialEq)]
pub struct ScriptError(String);

impl fmt::Display for ScriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl error::Error for ScriptError {}

impl Script {
    pub fn parse(text: &str) -> Result<Self, ScriptError> {
        let mut steps = Vec::new();
        for line in text.split([';', '\n']).map(str::trim).filter(|line| !line.is_empty()) {
            let mut words = line.split_whitespace();
            let time = words.next().unwrap_or_default();
            let time: f64 =
                time.parse().map_err(|_| ScriptError(format!("`{line}` should start with a time in seconds")))?;
            for word in words {
                let number = |text: &str| -> Result<f32, ScriptError> {
                    text.trim().parse().map_err(|_| ScriptError(format!("`{word}`: not a number")))
                };
                let step = if let Some(key) = word.strip_prefix('+') {
                    Step::Do(Input::Press(key.into()))
                } else if let Some(path) = word.strip_prefix('>') {
                    Step::Screenshot(path.into())
                } else if let Some(name) = word.strip_prefix('!') {
                    Step::Do(Input::Click(name.to_owned()))
                } else if let Some(text) = word.strip_prefix('\'') {
                    Step::Do(Input::Text(text.replace('_', " ")))
                } else if let Some((x, y)) = word.strip_prefix('@').and_then(|place| place.split_once(',')) {
                    Step::Do(Input::Pointer(Vec2::new(number(x)?, number(y)?)))
                } else if let Some((axis, amount)) = word.split_once('=') {
                    Step::Do(Input::Axis(axis.into(), number(amount)?))
                } else if let Some(key) = word.strip_prefix('-') {
                    Step::Do(Input::Release(key.into()))
                } else {
                    let known = "+Key, -Key, Axis=amount, !button, @x,y, 'text or >file.png";
                    return Err(ScriptError(format!("`{word}` should be {known}")));
                };
                steps.push((time, step));
            }
        }
        steps.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok(Self { steps, next: 0 })
    }

    /// Does everything up to `time`. Returns the images to save now.
    pub fn play(&mut self, time: f64, mut act: impl FnMut(Input)) -> Vec<PathBuf> {
        let mut images = Vec::new();
        // A little early rather than a whole frame late because of rounding.
        while let Some((_, step)) = self.steps.get(self.next).filter(|(at, _)| *at <= time + 1e-6) {
            match step {
                Step::Do(input) => act(input.clone()),
                Step::Screenshot(path) => images.push(path.clone()),
            }
            self.next += 1;
        }
        images
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plays_steps_in_time_order() {
        let mut script = Script::parse("1 -W >late.png; 0 +W MouseX=-2.5\n 0.5 !play @10,20.5 'Quý_Việt").unwrap();
        let mut done = Vec::new();
        assert!(script.play(0.9, |input| done.push(input)).is_empty());
        let expected = [
            Input::Press("W".into()),
            Input::Axis("MouseX".into(), -2.5),
            Input::Click("play".to_owned()),
            Input::Pointer(Vec2::new(10.0, 20.5)),
            Input::Text("Quý Việt".to_owned()),
        ];
        assert_eq!(done, expected);
        assert_eq!(
            script.play(1.0, |input| assert_eq!(input, Input::Release("W".into()))),
            [PathBuf::from("late.png")]
        );
    }

    #[test]
    fn rejects_what_it_does_not_understand() {
        assert!(Script::parse("soon +W").unwrap_err().to_string().contains("time in seconds"));
        assert!(Script::parse("0 W").unwrap_err().to_string().contains("+Key"));
        assert!(Script::parse("0 MouseX=far").unwrap_err().to_string().contains("not a number"));
    }
}
