//! Gamepads, for the game and for its menus.
//!
//! Buttons are keys like those of a keyboard, named after their place on an
//! Xbox gamepad whatever is printed on them: `GamepadA`, `GamepadLB`,
//! `GamepadUp`. Sticks are axes from -1 to 1 that are reported in every frame:
//! `GamepadLeftX`, `GamepadLeftY` (up is 1), `GamepadRightX`, `GamepadRightY`.

use std::time::{Duration, Instant};

use ferrum_engine::{Name, Vec2};
use gilrs::{Axis, Button, EventType, GamepadId, Gilrs};

use crate::Input;

/// How far a stick has to be pushed to move through a menu.
const PUSHED: f32 = 0.6;
/// How long a direction is held until it counts again, first and then.
const FIRST: Duration = Duration::from_millis(380);
const THEN: Duration = Duration::from_millis(110);

pub struct Gamepads {
    /// None if the operating system has nothing to do with gamepads.
    pads: Option<Gilrs>,
    /// The one that was used last.
    used: Option<GamepadId>,
    held: Held,
}

impl Gamepads {
    pub fn open() -> Self {
        Self { pads: Gilrs::new().ok(), used: None, held: Held::default() }
    }

    /// What was done since the last call.
    pub fn listen(&mut self, now: Instant, in_menu: bool) -> Vec<Input> {
        let mut inputs = Vec::new();
        let Some(pads) = &mut self.pads else { return inputs };
        while let Some(event) = pads.next_event() {
            self.used = Some(event.id);
            match event.event {
                EventType::ButtonPressed(button, _) => inputs.extend(key(button).map(Input::Press)),
                EventType::ButtonReleased(button, _) => inputs.extend(key(button).map(Input::Release)),
                _ => {}
            }
        }
        let Some(pad) = self.used.and_then(|id| pads.connected_gamepad(id)) else { return inputs };
        let stick = |x, y| Vec2::new(pad.value(x), pad.value(y));
        let (left, right) = (stick(Axis::LeftStickX, Axis::LeftStickY), stick(Axis::RightStickX, Axis::RightStickY));
        if in_menu {
            let buttons = [Button::DPadUp, Button::DPadDown, Button::DPadLeft, Button::DPadRight];
            let button = buttons.into_iter().find(|button| pad.is_pressed(*button)).and_then(key);
            inputs.extend(self.held.repeat(now, button, direction(left)));
        } else {
            self.held = Held::default();
            for (name, amount) in [
                ("GamepadLeftX", left.x),
                ("GamepadLeftY", left.y),
                ("GamepadRightX", right.x),
                ("GamepadRightY", right.y),
            ] {
                if amount != 0.0 {
                    inputs.push(Input::Axis(name.into(), amount));
                }
            }
        }
        inputs
    }
}

/// The direction that is held in a menu.
#[derive(Default)]
struct Held {
    key: Option<Name>,
    next: Option<Instant>,
}

impl Held {
    /// Whether a direction counts now. The first press of a button counts
    /// anyway, that of a stick only here.
    fn repeat(&mut self, now: Instant, button: Option<Name>, stick: Option<Name>) -> Option<Input> {
        let key = button.or(stick);
        if key != self.key {
            self.key = key;
            self.next = Some(now + FIRST);
            return key.filter(|_| button.is_none()).map(Input::Press);
        }
        if self.next.is_none_or(|next| now < next) {
            return None;
        }
        self.next = Some(now + THEN);
        key.map(Input::Repeat)
    }
}

fn direction(stick: Vec2) -> Option<Name> {
    if stick.length() < PUSHED {
        return None;
    }
    let name = match (stick.x.abs() > stick.y.abs(), stick.x > 0.0, stick.y > 0.0) {
        (true, true, _) => "GamepadRight",
        (true, false, _) => "GamepadLeft",
        (false, _, true) => "GamepadUp",
        (false, _, false) => "GamepadDown",
    };
    Some(name.into())
}

fn key(button: Button) -> Option<Name> {
    let name = match button {
        Button::South => "GamepadA",
        Button::East => "GamepadB",
        Button::West => "GamepadX",
        Button::North => "GamepadY",
        Button::LeftTrigger => "GamepadLB",
        Button::RightTrigger => "GamepadRB",
        Button::LeftTrigger2 => "GamepadLT",
        Button::RightTrigger2 => "GamepadRT",
        Button::LeftThumb => "GamepadLS",
        Button::RightThumb => "GamepadRS",
        Button::Select => "GamepadBack",
        Button::Start => "GamepadStart",
        Button::DPadUp => "GamepadUp",
        Button::DPadDown => "GamepadDown",
        Button::DPadLeft => "GamepadLeft",
        Button::DPadRight => "GamepadRight",
        _ => return None,
    };
    Some(name.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_direction_counts_again_and_again() {
        let start = Instant::now();
        let mut held = Held::default();
        let mut presses = Vec::new();
        for frame in 0..60 {
            let now = start + Duration::from_millis(frame * 10);
            presses.extend(held.repeat(now, None, direction(Vec2::new(0.1, -0.9))).map(|input| (frame, input)));
        }
        let down: Name = "GamepadDown".into();
        assert_eq!(presses[0], (0, Input::Press(down)));
        assert_eq!(presses[1], (38, Input::Repeat(down)));
        assert_eq!(presses[2], (49, Input::Repeat(down)));
        // The other way round is a new press at once, but buttons report
        // their first press themselves.
        assert_eq!(held.repeat(start, None, direction(Vec2::Y)), Some(Input::Press("GamepadUp".into())));
        assert_eq!(held.repeat(start, None, direction(Vec2::new(0.2, 0.2))), None);
        assert_eq!(held.repeat(start, key(Button::DPadLeft), None), None);
        assert_eq!(held.repeat(start + FIRST, key(Button::DPadLeft), None), Some(Input::Repeat("GamepadLeft".into())));
    }
}
