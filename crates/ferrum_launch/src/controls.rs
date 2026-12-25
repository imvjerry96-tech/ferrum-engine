use ferrum_engine::{Name, Vec2};
use winit::{
    event::{ElementState, Ime, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent},
    keyboard::{KeyCode, PhysicalKey},
    window::{CursorGrabMode, Window},
};

use crate::{Input, Session};

/// Passes on to a game what happens at a window.
#[derive(Default)]
pub struct Controls {
    /// Where the image of the game begins in the window, in pixels.
    pub corner: Vec2,
    has_mouse: bool,
    /// Whether the mouse and the keyboard are set up for a menu.
    menu_is_open: bool,
    is_typing: bool,
}

impl Controls {
    pub fn event(&mut self, event: &WindowEvent, window: &Window, session: &mut Session) {
        match event {
            WindowEvent::Focused(false) => {
                session.world.input.release_all();
                self.capture_mouse(false, window);
            }
            WindowEvent::KeyboardInput { event, .. } => key(event, session),
            WindowEvent::Ime(Ime::Preedit(text, _)) => session.handle(Input::Marked(text.clone())),
            WindowEvent::Ime(Ime::Commit(text)) => session.handle(Input::Text(text.clone())),
            WindowEvent::CursorMoved { position, .. } => {
                let place = Vec2::new(position.x as f32, position.y as f32);
                session.handle(Input::Pointer(place - self.corner));
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let pressed = *state == ElementState::Pressed;
                if pressed && !self.has_mouse && !session.world.ui.is_modal() {
                    self.capture_mouse(true, window);
                    return;
                }
                let key = match button {
                    MouseButton::Left => "LeftMouseButton",
                    MouseButton::Right => "RightMouseButton",
                    MouseButton::Middle => "MiddleMouseButton",
                    _ => return,
                };
                session.handle(if pressed { Input::Press(key.into()) } else { Input::Release(key.into()) });
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let steps = match delta {
                    MouseScrollDelta::LineDelta(_, y) => *y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 50.0,
                };
                session.handle(Input::Axis("MouseWheelAxis".into(), steps));
            }
            _ => {}
        }
    }

    /// The mouse has moved, no matter where the pointer is.
    pub fn mouse_moved(&mut self, (x, y): (f64, f64), session: &mut Session) {
        if self.has_mouse {
            session.handle(Input::Axis("MouseX".into(), x as f32));
            session.handle(Input::Axis("MouseY".into(), y as f32));
        }
    }

    /// Menus need the pointer, the game needs the mouse to look around.
    pub fn follow_menus(&mut self, window: &Window, session: &Session) {
        let ui = &session.world.ui;
        let (is_modal, is_typing) = (ui.is_modal(), ui.is_typing());
        if std::mem::replace(&mut self.menu_is_open, is_modal) != is_modal {
            self.capture_mouse(!is_modal, window);
        }
        if std::mem::replace(&mut self.is_typing, is_typing) != is_typing {
            window.set_ime_allowed(is_typing);
        }
    }

    /// Whether the game has the mouse for itself.
    pub fn has_mouse(&self) -> bool {
        self.has_mouse
    }

    pub fn capture_mouse(&mut self, capture: bool, window: &Window) {
        self.has_mouse = capture_mouse(capture, window);
    }
}

/// Keeps the pointer where it is and hides it, or lets go of it. Returns
/// whether it is kept now.
pub fn capture_mouse(capture: bool, window: &Window) -> bool {
    let done = if capture {
        // Which of the two works depends on the operating system.
        window.set_cursor_grab(CursorGrabMode::Locked).or_else(|_| window.set_cursor_grab(CursorGrabMode::Confined))
    } else {
        window.set_cursor_grab(CursorGrabMode::None)
    };
    let is_kept = capture && done.is_ok();
    window.set_cursor_visible(!is_kept);
    is_kept
}

fn key(event: &KeyEvent, session: &mut Session) {
    let PhysicalKey::Code(code) = event.physical_key else { return };
    let is_pressed = event.state == ElementState::Pressed;
    let key = key_name(code);
    let was_typing = session.world.ui.is_typing();
    session.handle(match (is_pressed, event.repeat) {
        (true, false) => Input::Press(key),
        (true, true) => Input::Repeat(key),
        (false, _) => Input::Release(key),
    });
    if is_pressed
        && was_typing
        && let Some(text) = event.text.as_ref().filter(|text| !text.chars().all(char::is_control))
    {
        session.handle(Input::Text(text.to_string()));
    }
}

/// Unreal's names for the common keys, winit's for the rest.
fn key_name(code: KeyCode) -> Name {
    let name = match code {
        KeyCode::Space => "SpaceBar",
        KeyCode::ShiftLeft => "LeftShift",
        KeyCode::ShiftRight => "RightShift",
        KeyCode::ControlLeft => "LeftControl",
        KeyCode::ControlRight => "RightControl",
        KeyCode::AltLeft => "LeftAlt",
        KeyCode::AltRight => "RightAlt",
        KeyCode::ArrowUp => "Up",
        KeyCode::ArrowDown => "Down",
        KeyCode::ArrowLeft => "Left",
        KeyCode::ArrowRight => "Right",
        other => {
            let name = format!("{other:?}");
            return Name::new(name.strip_prefix("Key").unwrap_or(&name));
        }
    };
    Name::new(name)
}
