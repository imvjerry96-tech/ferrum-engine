use rayon::{ThreadPool, ThreadPoolBuilder};

/// Shorter work than this is not worth an image of delay, in milliseconds.
const WORTH_IT: f32 = 1.0;

/// Decides how a game shares its time with the thread that draws.
///
/// Usually an image is drawn right after the game has taken its step, so that
/// players see at once what they did. When the processor cannot keep up like
/// that, the game takes its next step while the last one is still being drawn:
/// more images per second, each of them a little later.
pub(crate) struct Pace {
    artist: Option<ThreadPool>,
    /// Averages in milliseconds: the step of the game, telling the graphics
    /// card what to draw, and from one image to the next.
    game: f32,
    drawing: f32,
    whole: f32,
    pub is_ahead: bool,
}

impl Pace {
    pub fn new() -> Self {
        let artist = ThreadPoolBuilder::new().num_threads(1).thread_name(|_| "drawing".to_owned());
        Self { artist: artist.build().ok(), game: 0.0, drawing: 0.0, whole: 0.0, is_ahead: false }
    }

    /// Does two things at once, the first of them on the thread that draws.
    pub fn both<A: Send, B>(&self, draw: impl FnOnce() -> A + Send, other: impl FnOnce() -> B) -> (A, B) {
        let Some(artist) = &self.artist else { return (draw(), other()) };
        let mut drawn = None;
        let done = artist.in_place_scope(|scope| {
            scope.spawn(|_| drawn = Some(draw()));
            other()
        });
        (drawn.expect("the scope waits for it"), done)
    }

    /// Call after every image with how long its parts took.
    pub fn learn(&mut self, game: f32, drawing: f32, whole: f32) {
        for (average, now) in [(&mut self.game, game), (&mut self.drawing, drawing), (&mut self.whole, whole)] {
            // Pauses while something is loaded say nothing about the next images.
            *average += (now.min(100.0) - *average) * 0.05;
        }
        let one_by_one = self.game + self.drawing;
        if one_by_one < self.whole * 0.8 || self.game.min(self.drawing) < WORTH_IT * 0.8 {
            self.is_ahead = false;
        } else if one_by_one > self.whole * 0.9 && self.game.min(self.drawing) > WORTH_IT {
            self.is_ahead = self.artist.is_some();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;

    /// What it settles on for a machine that needs so long for each part.
    fn settled(game: f32, drawing: f32, graphics: f32) -> bool {
        let mut pace = Pace::new();
        let mut changes = 0;
        for i in 0..600 {
            let processor = if pace.is_ahead { game.max(drawing) } else { game + drawing };
            let before = pace.is_ahead;
            pace.learn(game, drawing, processor.max(graphics));
            changes += u32::from(i > 300 && pace.is_ahead != before);
        }
        assert_eq!(changes, 0, "it does not go back and forth");
        pace.is_ahead
    }

    #[test]
    fn games_only_run_ahead_when_the_processor_is_too_slow() {
        assert!(settled(9.0, 8.0, 5.0), "twice as much to do as the graphics card has");
        assert!(!settled(3.0, 2.0, 16.7), "there is time enough before the next image of the display");
        assert!(!settled(0.3, 1.2, 0.5), "nothing to gain");
        assert!(!settled(12.0, 0.3, 5.0), "drawing takes no time");
        // Just enough either way: both are fine, but not in turns.
        settled(8.0, 8.0, 18.0);
        settled(8.0, 8.0, 20.0);
    }

    #[test]
    fn two_things_happen_at_once() {
        let pace = Pace::new();
        let mut list = vec![1, 2, 3];
        let here = thread::current().id();
        let (there, sum) = pace.both(
            || {
                list.push(4);
                thread::current().id()
            },
            || 5 + 6,
        );
        assert_ne!(there, here);
        assert_eq!((list, sum), (vec![1, 2, 3, 4], 11));
    }
}
