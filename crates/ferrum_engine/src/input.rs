use std::collections::{HashMap, HashSet};

use ferrum_core::{Name, Vec2};

/// Maps keys to named actions, in the spirit of Unreal's Enhanced Input.
///
/// Keys are identified by name: `"W"`, `"SpaceBar"`, `"MouseX"`. Gameplay code
/// only ever looks at actions, so a level can be played by a keyboard, a test
/// or a recorded script without noticing the difference.
#[derive(Default)]
pub struct PlayerInput {
    bindings: Vec<Binding>,
    held: HashSet<Name>,
    /// Pressed since the last update. Keeps a tap that is shorter than a frame.
    tapped: HashSet<Name>,
    /// Movement of analog inputs since the last update.
    analog: HashMap<Name, f32>,
    actions: HashMap<Name, ActionState>,
}

struct Binding {
    action: Name,
    key: Name,
    scale: Vec2,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ActionState {
    pub value: Vec2,
    pub active: bool,
    /// Became active this frame.
    pub started: bool,
    /// Stopped being active this frame.
    pub completed: bool,
}

impl PlayerInput {
    /// Adds `scale` (times the analog value, if any) to `action` while `key` is in use.
    pub fn bind(&mut self, action: &str, key: &str, scale: Vec2) -> &mut Self {
        self.bindings.push(Binding { action: action.into(), key: key.into(), scale });
        self
    }

    pub fn key_down(&mut self, key: Name) {
        // Ignores auto-repeat: only a new press counts as a tap.
        if self.held.insert(key) {
            self.tapped.insert(key);
        }
    }

    pub fn key_up(&mut self, key: Name) {
        self.held.remove(&key);
    }

    pub fn analog(&mut self, key: Name, amount: f32) {
        *self.analog.entry(key).or_default() += amount;
    }

    /// Lets go of everything, for example when the window loses focus.
    pub fn release_all(&mut self) {
        self.held.clear();
        self.tapped.clear();
        self.analog.clear();
    }

    pub fn action(&self, name: &str) -> ActionState {
        self.actions.get(&Name::new(name)).copied().unwrap_or_default()
    }

    /// The names of all actions that something is bound to.
    pub fn actions(&self) -> impl Iterator<Item = &'static str> {
        self.bindings.iter().map(|binding| binding.action.as_str())
    }

    /// The names of all actions in an order that is the same on every computer.
    pub(crate) fn sorted_actions(&self) -> Vec<Name> {
        let mut names: Vec<_> = self.bindings.iter().map(|binding| binding.action).collect();
        names.sort_unstable_by_key(|name| name.as_str());
        names.dedup();
        names
    }

    pub(crate) fn state(&self, action: Name) -> ActionState {
        self.actions.get(&action).copied().unwrap_or_default()
    }

    /// Takes over what an action does, instead of looking at keys.
    pub(crate) fn set_action(&mut self, action: Name, state: ActionState) {
        self.actions.insert(action, state);
    }

    /// Turns what happened since the last call into this frame's action states.
    pub(crate) fn update(&mut self) {
        let mut values: HashMap<Name, (Vec2, bool)> = HashMap::new();
        for binding in &self.bindings {
            let entry = values.entry(binding.action).or_default();
            if self.held.contains(&binding.key) || self.tapped.contains(&binding.key) {
                entry.0 += binding.scale;
                entry.1 = true;
            }
            if let Some(&amount) = self.analog.get(&binding.key).filter(|a| **a != 0.0) {
                entry.0 += binding.scale * amount;
                entry.1 = true;
            }
        }
        for (action, (value, active)) in values {
            let state = self.actions.entry(action).or_default();
            *state =
                ActionState { value, active, started: active && !state.active, completed: !active && state.active };
        }
        self.tapped.clear();
        self.analog.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_drive_actions_with_start_and_end_events() {
        let mut input = PlayerInput::default();
        input.bind("Move", "W", Vec2::Y).bind("Move", "D", Vec2::X).bind("Look", "MouseX", Vec2::X);
        input.key_down("W".into());
        input.key_down("D".into());
        input.analog("MouseX".into(), 3.0);
        input.analog("MouseX".into(), 2.0);
        input.update();
        let action = input.action("Move");
        assert_eq!((action.value, action.started, action.completed), (Vec2::ONE, true, false));
        assert_eq!(input.action("Look").value, Vec2::new(5.0, 0.0));

        input.key_up("W".into());
        input.update();
        assert_eq!((input.action("Move").value, input.action("Move").started), (Vec2::X, false));
        assert_eq!(input.action("Look").value, Vec2::ZERO, "mouse movement lasts one frame");

        input.key_up("D".into());
        input.update();
        assert!(input.action("Move").completed);
    }

    #[test]
    fn a_tap_shorter_than_a_frame_is_not_lost() {
        let mut input = PlayerInput::default();
        input.bind("Jump", "SpaceBar", Vec2::X);
        input.key_down("SpaceBar".into());
        input.key_up("SpaceBar".into());
        input.update();
        assert!(input.action("Jump").started);
        input.update();
        assert!(input.action("Jump").completed);
    }
}
