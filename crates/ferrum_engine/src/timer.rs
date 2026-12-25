use std::collections::HashMap;

use ferrum_core::Link;
use ferrum_object::{Arena, Handle, Linked};

use crate::{ActorId, World};

type Callback = Box<dyn FnMut(&mut World, ActorId)>;

pub type TimerId = Handle<Timer>;

pub struct Timer {
    pub(crate) owner: ActorId,
    /// Counts all timers that its owner has ever set.
    pub(crate) number: u32,
    pub(crate) remaining: f32,
    pub(crate) period: Option<f32>,
    pub(crate) task: Task,
}

/// What happens when the time has come.
pub(crate) enum Task {
    /// The owner gets a message with this name.
    Message(String),
    Call(Callback),
    /// It is happening right now.
    Busy,
}

impl Linked for Timer {
    const LINK: Link = Link::Timer;
}

#[derive(Default)]
pub(crate) struct Timers {
    all: Arena<Timer>,
    /// How many each actor has set so far.
    counts: HashMap<ActorId, u32>,
}

impl Timers {
    pub fn add(&mut self, owner: ActorId, delay: f32, looping: bool, task: Task) -> TimerId {
        // A zero period would fire forever within a single frame.
        let delay = delay.max(1.0e-3);
        let count = self.counts.entry(owner).or_default();
        *count += 1;
        let period = looping.then_some(delay);
        self.all.insert(Timer { owner, number: *count, remaining: delay, period, task })
    }

    /// Puts back what was there in a saved game.
    pub fn insert(&mut self, timer: Timer) -> TimerId {
        self.all.insert(timer)
    }

    pub fn remove(&mut self, id: TimerId) {
        self.all.remove(id);
    }

    pub fn remove_owned_by(&mut self, actor: ActorId) {
        if self.counts.remove(&actor).is_some() {
            let owned: Vec<_> = self.all.iter().filter(|(_, t)| t.owner == actor).map(|(id, _)| id).collect();
            for id in owned {
                self.all.remove(id);
            }
        }
    }

    pub fn get_mut(&mut self, id: TimerId) -> Option<&mut Timer> {
        self.all.get_mut(id)
    }

    pub fn iter(&self) -> impl Iterator<Item = (TimerId, &Timer)> {
        self.all.iter()
    }

    pub fn retain(&mut self, is_wanted: impl Fn(&Timer) -> bool) {
        let unwanted: Vec<_> = self.all.iter().filter(|(_, timer)| !is_wanted(timer)).map(|(id, _)| id).collect();
        unwanted.into_iter().for_each(|id| drop(self.all.remove(id)));
    }

    pub fn find(&self, owner: ActorId, number: u32) -> Option<TimerId> {
        self.all.iter().find(|(_, timer)| timer.owner == owner && timer.number == number).map(|(id, _)| id)
    }

    /// Everybody who has ever set timers, and how many.
    pub fn counts(&self) -> impl Iterator<Item = (ActorId, u32)> {
        self.counts.iter().map(|(owner, count)| (*owner, *count))
    }

    pub fn set_count(&mut self, owner: ActorId, count: u32) {
        self.counts.insert(owner, count);
    }
}

impl World {
    pub(crate) fn run_timers(&mut self, dt: f32) {
        let ids: Vec<_> = self.timers.all.iter().map(|(id, _)| id).collect();
        for id in ids {
            let owner = self.timers.all.get_mut(id).map(|timer| timer.owner);
            if owner.is_none_or(|owner| self.is_asleep(owner)) {
                continue;
            }
            if let Some(timer) = self.timers.all.get_mut(id) {
                timer.remaining -= dt;
            }
            // Looping timers catch up when a frame is longer than their period.
            while let Some(timer) = self.timers.all.get_mut(id).filter(|t| t.remaining <= 0.0) {
                let owner = timer.owner;
                let mut task = std::mem::replace(&mut timer.task, Task::Busy);
                match timer.period {
                    Some(period) => timer.remaining += period,
                    None => self.timers.remove(id),
                }
                let before = self.take_seat(owner, self.audience_of(owner));
                match &mut task {
                    Task::Message(name) => self.send(owner, name, None),
                    Task::Call(callback) => callback(self, owner),
                    Task::Busy => {}
                }
                self.leave_seat(before);
                match self.timers.all.get_mut(id) {
                    Some(timer) => timer.task = task,
                    None => break,
                }
            }
        }
    }
}
