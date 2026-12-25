//! The mouse, the keys and what they do to widgets.

use ferrum_asset::widget::{Act, Command, Content, Datum, Kind, Node, Slider};
use ferrum_core::{Name, Vec2, vec2};

use crate::{
    layout::Rect,
    paint::above,
    ui::{Item, Open, Request, Ui},
};

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The mouse is at this place, in pixels.
    Pointer(Vec2),
    /// The left mouse button.
    Down,
    Up,
    /// Steps of the mouse wheel, upwards.
    Wheel(f32),
    /// A key was pressed, or is held long enough to count again.
    Key(Name),
    /// Something was typed.
    Text(String),
    /// Something is being put together from several keys, such as `ê` from two
    /// e. It is shown, but does not count yet.
    Marked(String),
}

/// A box of a widget, by the numbers of both.
type Place = Option<(u64, u64)>;

/// Where the player is pointing, holding and typing.
#[derive(Default)]
pub struct Hand {
    pub pointer: Option<Vec2>,
    pub hover: Place,
    pub held: Place,
    pub focus: Place,
    /// Whether the mouse was used last. Only the keys need to see the focus.
    pub uses_mouse: bool,
    pub typing: Place,
    /// Where the next letter goes, in bytes from the start.
    pub caret: usize,
    pub marked: String,
    /// Seconds, to let the caret blink.
    pub time: f32,
    /// The menu that had the keys in the last frame.
    menu: Option<u64>,
}

impl Hand {
    /// A text along with what is being typed into it.
    pub fn with_marked(&self, text: &str) -> String {
        let (before, after) = text.split_at(self.place_in(text));
        [before, &self.marked, after].concat()
    }

    fn place_in(&self, text: &str) -> usize {
        (0..=self.caret.min(text.len())).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(0)
    }

    /// Where the caret is drawn.
    pub fn caret_in(&self, text: &str) -> usize {
        (self.caret + self.marked.len()).min(text.len())
    }
}

/// Accents that belong to the letter before them.
fn is_accent(letter: char) -> bool {
    ('\u{300}'..='\u{36f}').contains(&letter)
}

impl Open {
    fn node(&self, item: &Item) -> Option<&Node> {
        self.widget.as_ref().map(|widget| &widget.nodes[item.node])
    }

    /// Everything that can be used right now, from back to front.
    fn usable(&self) -> impl DoubleEndedIterator<Item = &Item> {
        self.items.iter().filter(|item| {
            let does_something = self.node(item).is_some_and(|node| node.act != Act::None);
            does_something && item.is_enabled && item.is_there && item.hit.size().min_element() > 0.0
        })
    }

    fn item(&self, key: u64) -> Option<&Item> {
        self.items.iter().find(|item| item.key == key)
    }
}

impl Ui {
    /// The menu that gets all keys: the one in front.
    fn top(&self) -> Option<usize> {
        self.in_order().into_iter().rfind(|i| self.open[*i].kind() == Kind::Menu && !self.open[*i].is_leaving)
    }

    /// Takes something the player did. False if it is meant for the game.
    pub fn event(&mut self, event: Event) -> bool {
        let Some(top) = self.top() else {
            if let Event::Pointer(place) = event {
                self.hand.pointer = Some(place);
            }
            return false;
        };
        match event {
            Event::Pointer(place) => {
                self.hand.pointer = Some(place);
                self.hand.uses_mouse = true;
                self.settle();
                self.drag();
            }
            Event::Down => {
                self.hand.uses_mouse = true;
                self.settle();
                let target = self.hand.hover;
                self.hand.held = target;
                if self.hand.typing != target {
                    self.hand.typing = None;
                }
                if target.is_some() {
                    self.hand.focus = target;
                }
                self.drag();
                self.point_at_letter();
            }
            Event::Up => {
                let held = self.hand.held.take();
                if held.is_some() && held == self.hand.hover {
                    self.activate(held);
                }
            }
            Event::Wheel(steps) => self.scroll(top, steps),
            Event::Key(key) => self.key(top, key),
            Event::Text(text) => self.type_text(&text),
            Event::Marked(text) => self.hand.marked = text,
        }
        true
    }

    /// Whether the player is typing a text, which needs a keyboard on some
    /// devices.
    pub fn is_typing(&self) -> bool {
        self.hand.typing.is_some()
    }

    /// Clicks on a box, given by its name or its text. False if it is not there.
    pub fn click(&mut self, name: &str) -> bool {
        let Some(info) = self.find(name) else { return false };
        [Event::Pointer(info.rect.center()), Event::Down, Event::Up].map(|event| self.event(event)) == [true; 3]
    }

    /// Finds out again what is below the mouse, since boxes move as well.
    pub(crate) fn settle(&mut self) {
        let top = self.top();
        let usable: Vec<(u64, Rect)> =
            top.map_or(Vec::new(), |i| self.open[i].usable().map(|item| (item.key, item.hit)).collect());
        let menu = top.map(|i| self.open[i].id);
        let is_usable =
            |place: Place| place.is_some_and(|(id, key)| Some(id) == menu && usable.iter().any(|u| u.0 == key));

        if menu.is_none() {
            // A mouse that has not moved since the menu came does not count.
            self.hand.uses_mouse = false;
        }
        let below = self.hand.pointer.filter(|_| self.hand.uses_mouse);
        let below = below.and_then(|place| usable.iter().rfind(|(_, rect)| rect.contains(place)));
        let hover = menu.zip(below.map(|(key, _)| *key));
        if hover.is_some() && hover != self.hand.hover {
            self.sound(hover, |node| &node.sounds.hover);
        }
        self.hand.hover = hover;
        if !is_usable(self.hand.focus) {
            self.hand.focus = None;
        }
        if !is_usable(self.hand.held) {
            self.hand.held = None;
        }
        if !is_usable(self.hand.typing) {
            self.hand.typing = None;
        }
        if let Some(i) = top
            && (self.hand.focus.is_none() || menu != self.hand.menu)
            && !usable.is_empty()
        {
            let open = &self.open[i];
            let first = open.usable().find(|item| open.node(item).is_some_and(|node| node.focus));
            if let Some(item) = first {
                self.hand.focus = Some((open.id, item.key));
            }
        }
        // A menu that is still on its way in is looked at again.
        self.hand.menu = menu.filter(|_| !usable.is_empty());
    }

    fn sound(&mut self, place: Place, which: impl Fn(&Node) -> &String) {
        if let Some((open, item)) = self.at(place)
            && let Some(node) = open.node(item)
            && !which(node).is_empty()
        {
            let sound = which(node).clone();
            self.sounds.push(sound);
        }
    }

    fn at(&self, place: Place) -> Option<(&Open, &Item)> {
        let (id, key) = place?;
        let open = self.open.iter().find(|open| open.id == id)?;
        Some((open, open.item(key)?))
    }

    fn node_at(&self, place: Place) -> Option<Node> {
        let (open, item) = self.at(place)?;
        open.node(item).cloned()
    }

    /// Does what a box is there for.
    fn activate(&mut self, place: Place) {
        let Some(node) = self.node_at(place) else { return };
        self.sound(place, |node| &node.sounds.press);
        match &node.act {
            Act::Toggle(value) => {
                let is_on = self.number(value) > 0.5;
                self.change(value, !is_on);
            }
            Act::Choice(_) => self.adjust(place, 1.0),
            // Its commands wait until the text is finished.
            Act::Input(_) => return self.start_typing(place),
            Act::None | Act::Press | Act::Slider(_) => {}
        }
        self.run(&node.press, place.map(|(id, _)| id));
    }

    fn run(&mut self, commands: &[Command], id: Option<u64>) {
        for command in commands {
            match command {
                Command::Show(widget) => self.show_here(widget),
                Command::Hide => self.close(|open| Some(open.id) == id),
                Command::HideMenus => self.close(|open| open.kind() == Kind::Menu),
                Command::Set(name, value) => self.change(name, value.clone()),
                Command::Call(name) => self.calls.push(name.clone()),
                Command::Open(level) => self.requests.push(Request::Open(level.clone())),
                Command::Restart => self.requests.push(Request::Restart),
                Command::Quit => self.requests.push(Request::Quit),
                Command::Host => self.requests.push(Request::Host),
                Command::Join(name) => {
                    let address = match self.get(name) {
                        Some(Datum::Text(address)) => address.clone(),
                        _ => String::new(),
                    };
                    self.requests.push(Request::Join(address));
                }
                Command::Leave => self.requests.push(Request::Leave),
                Command::Save(name) => self.requests.push(Request::Save(name.clone())),
                Command::Load(name) => self.requests.push(Request::Load(name.clone())),
                Command::Sound(sound) => self.sounds.push(sound.clone()),
            }
        }
    }

    /// Moves the slider that is held to the mouse.
    fn drag(&mut self) {
        let held = self.hand.held;
        let (Some(pointer), Some(node)) = (self.hand.pointer, self.node_at(held)) else { return };
        let Act::Slider(slider) = &node.act else { return };
        let Some((_, item)) = self.at(held) else { return };
        let scale = self.scale();
        let (left, right) = (item.hit.min.x + node.padding.left * scale, item.hit.max.x - node.padding.right * scale);
        let share = ((pointer.x - left) / (right - left).max(1.0)).clamp(0.0, 1.0);
        self.slide(slider, slider.from + share * (slider.to - slider.from));
    }

    fn slide(&mut self, slider: &Slider, value: f32) {
        let steps = if slider.step > 0.0 {
            ((value - slider.from) / slider.step).round() * slider.step
        } else {
            value - slider.from
        };
        let (low, high) = (slider.from.min(slider.to), slider.from.max(slider.to));
        // Adding up steps like 0.1 leaves traces that nobody wants to read.
        let value = ((slider.from + steps) * 1e5).round() / 1e5;
        self.change(&slider.value, value.clamp(low, high));
    }

    /// Goes one step up or down with something that has a value.
    fn adjust(&mut self, place: Place, direction: f32) {
        let Some(node) = self.node_at(place) else { return };
        match &node.act {
            Act::Slider(slider) => {
                let step = if slider.step > 0.0 { slider.step } else { (slider.to - slider.from).abs() / 20.0 };
                let now = self.get(&slider.value).map_or(slider.from, Datum::number);
                self.slide(slider, now + step * direction * (slider.to - slider.from).signum());
            }
            Act::Choice(choice) => {
                let now = choice.current(self.get(&choice.value)).map(|(value, _)| value.clone());
                let at = choice.options.iter().position(|(value, _)| Some(value) == now.as_ref()).unwrap_or(0);
                let next = (at as i32 + direction as i32).rem_euclid(choice.options.len() as i32) as usize;
                self.change(&choice.value, choice.options[next].0.clone());
            }
            Act::Toggle(value) => self.change(value, direction > 0.0),
            _ => {}
        }
    }

    fn key(&mut self, top: usize, key: Name) {
        let name = key.as_str().to_ascii_lowercase();
        if self.hand.typing.is_some() && self.type_key(&name) {
            return;
        }
        let target = self.hand.focus;
        let direction = match name.as_str() {
            "up" | "gamepadup" => vec2(0.0, -1.0),
            "down" | "gamepaddown" => vec2(0.0, 1.0),
            "left" | "gamepadleft" => vec2(-1.0, 0.0),
            "right" | "gamepadright" => vec2(1.0, 0.0),
            "enter" | "numpadenter" | "spacebar" | "gamepada" => {
                self.hand.uses_mouse = false;
                return if target.is_some() { self.activate(target) } else { self.next(top, 1) };
            }
            "tab" => return self.next(top, 1),
            "escape" | "gamepadb" | "gamepadstart" => {
                let open = &self.open[top];
                let (id, back) = (open.id, open.widget.as_ref().map_or(Vec::new(), |widget| widget.back.clone()));
                return self.run(&back, Some(id));
            }
            _ => {
                let open = &self.open[top];
                let is_meant = |item: &&Item| open.node(item).is_some_and(|node| Name::new(&node.key) == key);
                let found = open.usable().find(is_meant).map(|item| (open.id, item.key));
                return self.activate(found);
            }
        };
        let has_value = self.node_at(target).is_some_and(|node| matches!(node.act, Act::Slider(_) | Act::Choice(_)));
        self.hand.uses_mouse = false;
        if direction.x != 0.0 && has_value {
            self.adjust(target, direction.x);
        } else {
            self.go(top, direction);
        }
    }

    /// Moves the focus in the order of the file.
    fn next(&mut self, top: usize, step: i32) {
        self.hand.uses_mouse = false;
        let open = &self.open[top];
        let keys: Vec<u64> = open.usable().map(|item| item.key).collect();
        let now = keys.iter().position(|key| self.hand.focus == Some((open.id, *key)));
        let next = now.map_or(0, |i| (i as i32 + step).rem_euclid(keys.len() as i32) as usize);
        let focus = keys.get(next).map(|key| (open.id, *key));
        self.focus(top, focus);
    }

    /// Moves the focus to the nearest box in a direction, or around to the
    /// other side if there is none.
    fn go(&mut self, top: usize, direction: Vec2) {
        let open = &self.open[top];
        let Some(from) = self.at(self.hand.focus).map(|(_, item)| (item.key, item.hit)) else {
            return self.next(top, 1);
        };
        let mut best: Option<(bool, f32, u64)> = None;
        for item in open.usable().filter(|item| item.key != from.0) {
            let along = (item.hit.center() - from.1.center()).dot(direction);
            let across = direction.perp().abs();
            let gap = (item.hit.min - from.1.max).max(from.1.min - item.hit.max).max(Vec2::ZERO).dot(across);
            let is_behind = along < 1.0;
            // Those behind are only for going around, and there the last is first.
            let score = along + gap * 3.0;
            if is_behind && gap > 0.0 {
                continue;
            }
            if best.is_none_or(|(behind, other, _)| (is_behind, score) < (behind, other)) {
                best = Some((is_behind, score, item.key));
            }
        }
        if let Some((_, _, key)) = best {
            let focus = Some((open.id, key));
            self.focus(top, focus);
        }
    }

    fn focus(&mut self, top: usize, focus: Place) {
        if focus.is_none() || focus == self.hand.focus {
            return;
        }
        self.hand.focus = focus;
        self.sound(focus, |node| &node.sounds.hover);
        self.reveal(top, focus.map_or(0, |(_, key)| key));
    }

    /// Moves lists until a box can be seen.
    fn reveal(&mut self, top: usize, key: u64) {
        let open = &mut self.open[top];
        let Some(target) = open.items.iter().position(|item| item.key == key) else { return };
        let rect = open.slabs[target].rect;
        let mut parent = open.items[target].parent;
        while let Some(i) = parent {
            parent = open.items[i].parent;
            if open.slabs[i].scrolls {
                let view = open.slabs[i].rect.inside(open.slabs[i].padding);
                let missing = (rect.max.y - view.max.y).max(0.0) - (view.min.y - rect.min.y).max(0.0);
                if let Some(state) = open.states.get_mut(&open.items[i].key) {
                    state.scroll += missing;
                }
            }
        }
    }

    fn scroll(&mut self, top: usize, steps: f32) {
        let Some(pointer) = self.hand.pointer else { return };
        let open = &mut self.open[top];
        let mut below = open.items.iter().zip(&open.slabs).rev();
        let found = below.find(|(item, slab)| slab.scrolls && item.hit.contains(pointer));
        if let Some(state) = found.and_then(|(item, _)| open.states.get_mut(&item.key)) {
            state.scroll -= steps * 80.0;
        }
    }

    // ---- Typing ----

    /// Puts the caret where the player clicked.
    fn point_at_letter(&mut self) {
        let (Some((id, key)), Some(pointer)) = (self.hand.held, self.hand.pointer) else { return };
        if !matches!(self.node_at(self.hand.held), Some(Node { act: Act::Input(_), .. })) {
            return;
        }
        self.start_typing(self.hand.held);
        let scale = self.scale();
        let is_typed =
            |item: &Item| item.input == Some(key) && !item.is_hint && matches!(item.content, Content::Text(_));
        let Some(open) = self.open.iter().find(|open| open.id == id) else { return };
        let Some(i) = open.items.iter().position(is_typed) else { return };
        let block = open.states.get(&open.items[i].key).and_then(|state| state.block.as_ref());
        let slab = &open.slabs[i];
        let inner = slab.rect.inside(slab.padding);
        if let Some(block) = block {
            let height = block.buffer.layout_runs().map(|run| run.line_height).sum::<f32>() / scale;
            let corner = inner.min + vec2(0.0, above(slab.align, inner.size().y - height));
            let place = pointer - corner * scale;
            if let Some(cursor) = block.buffer.hit(place.x, place.y) {
                self.hand.caret = cursor.index;
            }
        }
    }

    fn start_typing(&mut self, place: Place) {
        let Some(Act::Input(value)) = self.node_at(place).map(|node| node.act) else { return };
        if self.hand.typing != place {
            self.hand.typing = place;
            self.hand.marked.clear();
            self.hand.time = 0.0;
            self.hand.caret = match self.get(&value) {
                Some(Datum::Text(text)) => text.len(),
                _ => 0,
            };
        }
    }

    fn typed(&self) -> Option<(String, String)> {
        let node = self.node_at(self.hand.typing)?;
        let Act::Input(value) = node.act else { return None };
        let text = match self.get(&value) {
            Some(Datum::Text(text)) => text.clone(),
            _ => String::new(),
        };
        Some((value, text))
    }

    fn type_text(&mut self, new: &str) {
        self.hand.marked.clear();
        self.hand.time = 0.0;
        let Some((name, mut text)) = self.typed() else { return };
        let new: String = new.chars().filter(|c| !c.is_control()).collect();
        let at = self.hand.place_in(&text);
        text.insert_str(at, &new);
        self.hand.caret = at + new.len();
        self.change(&name, text.as_str());
    }

    /// False if the key means the same as always.
    fn type_key(&mut self, key: &str) -> bool {
        self.hand.time = 0.0;
        let Some((name, mut text)) = self.typed() else { return false };
        let at = self.hand.place_in(&text);
        let before = |at: usize| {
            let mut letters = text[..at].char_indices().rev();
            letters.find(|(_, letter)| !is_accent(*letter)).map_or(0, |(i, _)| i)
        };
        let after = |at: usize| {
            let mut letters = text[at..].char_indices().skip(1);
            letters.find(|(_, letter)| !is_accent(*letter)).map_or(text.len(), |(i, _)| at + i)
        };
        match key {
            "backspace" => {
                let start = before(at);
                text.replace_range(start..at, "");
                self.hand.caret = start;
                self.change(&name, text.as_str());
            }
            "delete" => {
                let end = after(at);
                text.replace_range(at..end, "");
                self.change(&name, text.as_str());
            }
            "left" => self.hand.caret = before(at),
            "right" => self.hand.caret = after(at),
            "home" => self.hand.caret = 0,
            "end" => self.hand.caret = text.len(),
            "enter" | "numpadenter" => {
                let place = self.hand.typing.take();
                if let Some(node) = self.node_at(place) {
                    self.run(&node.press, place.map(|(id, _)| id));
                }
            }
            "escape" => self.hand.typing = None,
            "up" | "down" | "tab" => {
                self.hand.typing = None;
                return false;
            }
            // Everything else arrives as a text.
            _ => {}
        }
        true
    }
}
