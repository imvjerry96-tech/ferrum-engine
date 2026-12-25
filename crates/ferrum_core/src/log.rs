//! Messages for whoever makes the game: what Unreal's `UE_LOG` does.
//!
//! They go to the terminal, and are kept for a while so that tools can show
//! them.

use std::{
    collections::VecDeque,
    fmt,
    sync::{Mutex, MutexGuard, PoisonError},
    time::SystemTime,
};

/// How many messages are kept.
const MOST: usize = 2000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Note,
    /// Something is wrong, although the game goes on.
    Warning,
}

#[derive(Clone, Debug)]
pub struct Message {
    /// Counts up from 1.
    pub number: u64,
    pub time: SystemTime,
    pub kind: Kind,
    pub text: String,
}

struct Kept {
    last: u64,
    messages: VecDeque<Message>,
}

static KEPT: Mutex<Kept> = Mutex::new(Kept { last: 0, messages: VecDeque::new() });

fn kept() -> MutexGuard<'static, Kept> {
    KEPT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Used by [`note!`](crate::note) and [`warn!`](crate::warn).
pub fn write(kind: Kind, text: fmt::Arguments) {
    let text = text.to_string();
    eprintln!("{text}");
    let kept = &mut *kept();
    kept.last += 1;
    kept.messages.push_back(Message { number: kept.last, time: SystemTime::now(), kind, text });
    if kept.messages.len() > MOST {
        kept.messages.pop_front();
    }
}

/// Everything that came after the message with this number, oldest first.
pub fn since(number: u64) -> Vec<Message> {
    let kept = kept();
    let first = kept.messages.partition_point(|message| message.number <= number);
    kept.messages.iter().skip(first).cloned().collect()
}

/// The number of the last message.
pub fn last() -> u64 {
    kept().last
}

/// Says what is going on.
#[macro_export]
macro_rules! note {
    ($($text:tt)*) => { $crate::log::write($crate::log::Kind::Note, format_args!($($text)*)) };
}

/// Says that something is wrong.
#[macro_export]
macro_rules! warn {
    ($($text:tt)*) => { $crate::log::write($crate::log::Kind::Warning, format_args!($($text)*)) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_kept_for_a_while() {
        let before = last();
        crate::note!("the {} is open", "gate");
        crate::warn!("nobody is there");
        let messages = since(before);
        assert_eq!(
            messages.iter().map(|x| (x.kind, x.text.as_str())).collect::<Vec<_>>(),
            [(Kind::Note, "the gate is open"), (Kind::Warning, "nobody is there"),]
        );
        (0..MOST).for_each(|i| crate::note!("{i}"));
        assert_eq!(since(0).len(), MOST);
        assert_eq!(since(last() - 1)[0].text, (MOST - 1).to_string());
    }
}
