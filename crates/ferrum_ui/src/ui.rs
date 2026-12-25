use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::Arc,
};

use ferrum_asset::{
    Assets, Widget,
    formula::{Array, Value, Values},
    widget::{Act, Amount, Content, Datum, Extent, Kind, Node, Travel},
};
use ferrum_core::{Vec2, vec2};

use crate::{
    draw::DrawList,
    fonts::{Block, Fonts, Words},
    input::Hand,
    layout::{Length, Rect, Slab, Tree},
    look::Drawn,
    paint::Painter,
    pictures::Pictures,
    words::{Data, Reports, fill, parts},
};

/// Whether a value belongs to this computer and not to the level: what the
/// player has chosen or reached, how good the connection is, how fast images are
/// drawn. The program around the game sets the last two.
fn stays_here(name: &str) -> bool {
    ["settings.", "saved.", "net.", "engine."].iter().any(|start| name.starts_with(start))
}

/// Sizes in files are meant for a screen whose shorter side has so many units.
const UNITS: f32 = 1080.0;

/// Everything that is drawn over the game.
pub struct Ui {
    /// Which texts are shown, such as `en` or `vi`.
    pub language: String,
    pub(crate) data: Data,
    pub(crate) open: Vec<Open>,
    next: u64,
    /// Of the screen, in pixels.
    size: Vec2,
    pub(crate) hand: Hand,
    pub(crate) calls: Vec<String>,
    pub(crate) requests: Vec<Request>,
    pub(crate) sounds: Vec<String>,
    company: Company,
    fonts: Fonts,
    pictures: Pictures,
    reports: Reports,
}

/// What only the program around the game can do.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    Open(String),
    Restart,
    Quit,
    /// Lets others join.
    Host,
    /// Joins the game at this address.
    Join(String),
    /// Goes on without the others.
    Leave,
    /// Saves the game under this name.
    Save(String),
    /// Goes on with the saved game that has this name.
    Load(String),
    /// Deletes a saved game.
    Forget(String),
}

/// How many computers take part in the game.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Part {
    #[default]
    Alone,
    /// The game runs here, and others see it as well.
    Host,
    /// The game runs somewhere else.
    Guest,
}

/// Numbers of players and what the game has told each of them. `None` stands
/// for all of them.
#[derive(Default)]
struct Company {
    part: Part,
    /// The player who sits at this computer.
    here: u32,
    /// Whose code is running, so that what it says is for them alone.
    voice: Option<u32>,
    /// Values that only one player sees.
    own: BTreeMap<u32, Data>,
    shown: BTreeMap<Option<u32>, BTreeSet<String>>,
    news: Vec<News>,
    calls: Vec<(u32, String)>,
    /// What the player here has done, for the host to know.
    typed: BTreeSet<String>,
    closed: Vec<String>,
}

/// A widget that the game shows to somebody else, or takes away from them.
#[derive(Clone, Debug, PartialEq)]
pub struct News {
    /// `None` for everybody.
    pub player: Option<u32>,
    pub widget: String,
    pub is_shown: bool,
}

/// A widget that is shown.
pub(crate) struct Open {
    pub id: u64,
    pub file: String,
    /// Values that only this one has.
    own: Data,
    /// Where it is, if it belongs to a place in the world.
    pin: Option<Pin>,
    age: f32,
    pub is_leaving: bool,
    pub widget: Option<Arc<Widget>>,
    pub states: HashMap<u64, State>,
    pub items: Vec<Item>,
    pub slabs: Vec<Slab>,
}

#[derive(Clone, Copy)]
struct Pin {
    key: u64,
    /// In pixels.
    place: Vec2,
    scale: f32,
    /// Asked for since the last update.
    is_wanted: bool,
}

/// What is remembered about a box from one frame to the next.
#[derive(Default)]
pub(crate) struct State {
    look: Option<Drawn>,
    /// Lengths and place that formulas gave.
    numbers: [Option<f32>; 4],
    /// Seconds since it was asked to come.
    waited: f32,
    /// From 0 to 1 on the way in, and back.
    there: f32,
    is_going: bool,
    pub scroll: f32,
    pub block: Option<Block>,
    in_use: bool,
}

/// A box that is there right now.
#[derive(Clone, Debug)]
pub(crate) struct Item {
    pub node: usize,
    pub key: u64,
    pub parent: Option<usize>,
    pub look: Drawn,
    pub content: Content,
    /// Of letters and icons, in units.
    pub size: f32,
    pub is_hint: bool,
    /// The box that the text of this one is typed into.
    pub input: Option<u64>,
    pub is_enabled: bool,
    /// Whether it has come far enough to be used.
    pub is_there: bool,
    /// On the screen, in pixels.
    pub hit: Rect,
}

/// A box on the screen, for tests and tools.
#[derive(Clone, Debug, PartialEq)]
pub struct BoxInfo {
    pub widget: String,
    pub name: String,
    pub text: String,
    /// What it can be used for: `button`, `slider`, `toggle`, `choice`, `input`
    /// or nothing.
    pub role: &'static str,
    /// In pixels.
    pub rect: Rect,
    pub is_enabled: bool,
    pub is_focused: bool,
}

impl Default for Ui {
    fn default() -> Self {
        Self {
            language: "en".to_owned(),
            data: Data::new(),
            open: Vec::new(),
            next: 1,
            size: vec2(1920.0, 1080.0),
            hand: Hand::default(),
            calls: Vec::new(),
            requests: Vec::new(),
            sounds: Vec::new(),
            company: Company::default(),
            fonts: Fonts::default(),
            pictures: Pictures::default(),
            reports: Reports::default(),
        }
    }
}

impl Ui {
    // ---- For the game ----

    /// Shows a widget, given by its file. Nothing happens if it is there.
    pub fn show(&mut self, widget: &str) {
        if self.tell(widget, true) {
            self.show_here(widget);
        }
    }

    /// The same, but only on this computer, whoever else takes part.
    pub fn show_here(&mut self, widget: &str) {
        match self.open.iter_mut().find(|open| open.file == widget && open.pin.is_none()) {
            Some(open) => open.is_leaving = false,
            None => self.add(widget, Data::new(), None),
        }
    }

    fn add(&mut self, file: &str, own: Data, pin: Option<Pin>) {
        self.next += 1;
        self.open.push(Open {
            id: self.next,
            file: file.to_owned(),
            own,
            pin,
            age: 0.0,
            is_leaving: false,
            widget: None,
            states: HashMap::new(),
            items: Vec::new(),
            slabs: Vec::new(),
        });
    }

    /// Lets a widget go. It may take a moment to disappear.
    pub fn hide(&mut self, widget: &str) {
        if self.tell(widget, false) {
            self.hide_here(widget);
        }
    }

    /// The same, but only on this computer.
    pub fn hide_here(&mut self, widget: &str) {
        self.open.iter_mut().filter(|open| open.file == widget).for_each(|open| open.is_leaving = true);
    }

    pub fn is_shown(&self, widget: &str) -> bool {
        match self.far_voice() {
            Some(player) => {
                let shown = |to: Option<u32>| self.company.shown.get(&to).is_some_and(|shown| shown.contains(widget));
                shown(Some(player)) || shown(None)
            }
            None => self.open.iter().any(|open| open.file == widget && !open.is_leaving),
        }
    }

    /// Everything that is shown, the last on top of those with the same order.
    pub fn shown(&self) -> impl Iterator<Item = &str> {
        self.open.iter().filter(|open| !open.is_leaving).map(|open| open.file.as_str())
    }

    /// Gives a value to a name, for the texts and formulas of all widgets.
    pub fn set(&mut self, name: &str, value: impl Into<Datum>) {
        // The computer of another player looks after what is theirs.
        if self.far_voice().is_none() || !stays_here(name) {
            self.set_for(self.company.voice, name, value.into());
        }
    }

    fn set_for(&mut self, player: Option<u32>, name: &str, value: Datum) {
        let data = match player.filter(|_| !stays_here(name)) {
            Some(player) => self.company.own.entry(player).or_default(),
            None => &mut self.data,
        };
        match data.get_mut(name) {
            Some(old) => *old = value,
            None => drop(data.insert(name.to_owned(), value)),
        }
    }

    /// The value of a name, which may also be set by a slider or a toggle.
    pub fn get(&self, name: &str) -> Option<&Datum> {
        let company = &self.company;
        let own = company.own.get(&company.voice.unwrap_or(company.here)).and_then(|data| data.get(name));
        own.or_else(|| self.data.get(name))
    }

    /// The same as a number. 0 if there is none.
    pub fn number(&self, name: &str) -> f32 {
        self.get(name).map_or(0.0, Datum::number)
    }

    /// All values whose names start like this.
    pub fn values<'a>(&'a self, start: &'a str) -> impl Iterator<Item = (&'a str, &'a Datum)> {
        let from = self.data.range(start.to_owned()..);
        from.take_while(move |(name, _)| name.starts_with(start)).map(|(name, value)| (name.as_str(), value))
    }

    /// Whether a button with `Call("name")` was pressed since the last frame.
    pub fn called(&self, name: &str) -> bool {
        let company = &self.company;
        let is_heard = |player: u32| company.voice.is_none_or(|voice| voice == player);
        is_heard(company.here) && self.calls.iter().any(|call| call == name)
            || company.calls.iter().any(|(player, call)| is_heard(*player) && call == name)
    }

    /// Shows a widget at a place on the screen, in pixels. This has to be
    /// asked for in every frame, with a number that tells it from the others.
    pub fn pin(&mut self, key: u64, widget: &str, own: Data, place: Vec2, scale: f32) {
        let pin = Pin { key, place, scale, is_wanted: true };
        let same = |open: &&mut Open| open.pin.is_some_and(|pin| pin.key == key) && open.file == widget;
        match self.open.iter_mut().find(same) {
            Some(open) => (open.own, open.pin, open.is_leaving) = (own, Some(pin), false),
            None => self.add(widget, own, Some(pin)),
        }
    }

    // ---- For games that are played together ----

    /// Whether others take part from now on, and which player sits here.
    pub fn take_part(&mut self, part: Part, here: u32) {
        self.company = Company { part, here, ..Company::default() };
    }

    /// Whose code runs from now on. What it sets and shows is for them alone.
    /// `None` for code that is there for everybody. Returns who it was before.
    pub fn speak_to(&mut self, player: Option<u32>) -> Option<u32> {
        let player = player.filter(|_| self.company.part == Part::Host);
        std::mem::replace(&mut self.company.voice, player)
    }

    /// Set while the code of a player runs who sits somewhere else.
    fn far_voice(&self) -> Option<u32> {
        self.company.voice.filter(|player| *player != self.company.here)
    }

    /// Lets others know about a widget. Answers whether it is for the player
    /// here as well.
    fn tell(&mut self, widget: &str, is_shown: bool) -> bool {
        let company = &mut self.company;
        if company.part != Part::Host || company.voice == Some(company.here) {
            return true;
        }
        let shown = company.shown.entry(company.voice).or_default();
        let is_new = if is_shown { shown.insert(widget.to_owned()) } else { shown.remove(widget) };
        if is_new || company.voice.is_none() {
            company.news.push(News { player: company.voice, widget: widget.to_owned(), is_shown });
        }
        company.voice.is_none()
    }

    /// Everything that a player sees, except for settings.
    pub fn values_for(&self, player: u32) -> Data {
        let mut values = self.data.clone();
        values.extend(
            self.company.own.get(&player).into_iter().flatten().map(|(name, value)| (name.clone(), value.clone())),
        );
        values.retain(|name, _| !stays_here(name));
        values
    }

    /// Widgets that the game has shown to everybody and not taken away yet.
    pub fn shown_to_all(&self) -> impl Iterator<Item = &str> {
        self.company.shown.get(&None).into_iter().flatten().map(String::as_str)
    }

    pub fn take_news(&mut self) -> Vec<News> {
        std::mem::take(&mut self.company.news)
    }

    /// Another player has pressed a button with `Call("name")`.
    pub fn call_from(&mut self, player: u32, name: &str) {
        self.company.calls.push((player, name.to_owned()));
    }

    /// Another player has changed a value by hand.
    pub fn set_from(&mut self, player: u32, name: &str, value: Datum) {
        // The settings of this computer are nobody else's business.
        if !stays_here(name) {
            self.set_for(Some(player), name, value);
        }
    }

    /// Takes the value away from a name.
    pub fn unset(&mut self, name: &str) {
        if self.far_voice().is_none() || !stays_here(name) {
            self.data.remove(name);
        }
    }

    /// Another player has closed a widget.
    pub fn closed_by(&mut self, player: u32, widget: &str) {
        if let Some(shown) = self.company.shown.get_mut(&Some(player)) {
            shown.remove(widget);
        }
    }

    pub fn forget_player(&mut self, player: u32) {
        self.company.own.remove(&player);
        self.company.shown.remove(&Some(player));
        self.company.calls.retain(|(other, _)| *other != player);
        self.company.news.retain(|news| news.player != Some(player));
    }

    /// What the player here has done with menus, which the host has to know:
    /// buttons with a `Call`, new values, and widgets that were closed.
    pub fn take_deeds(&mut self) -> (Vec<String>, Vec<(String, Datum)>, Vec<String>) {
        let typed = std::mem::take(&mut self.company.typed);
        let typed = typed.into_iter().filter_map(|name| Some((name.clone(), self.get(&name)?.clone()))).collect();
        (self.calls.clone(), typed, std::mem::take(&mut self.company.closed))
    }

    /// The player here changes a value by hand.
    pub(crate) fn change(&mut self, name: &str, value: impl Into<Datum>) {
        let company = &mut self.company;
        if company.part == Part::Guest && !stays_here(name) {
            company.typed.insert(name.to_owned());
        }
        let player = (company.part == Part::Host).then_some(company.here);
        self.set_for(player, name, value.into());
    }

    /// The player here closes widgets.
    pub(crate) fn close(&mut self, is_meant: impl Fn(&Open) -> bool) {
        for open in self.open.iter_mut().filter(|open| is_meant(open) && !open.is_leaving) {
            open.is_leaving = true;
            if self.company.part == Part::Guest {
                self.company.closed.push(open.file.clone());
            }
        }
    }

    // ---- For saved games ----

    /// What the game has set, and which widgets it shows: not those that belong
    /// to a place, nor the menu from which somebody saves the game.
    pub fn state(&self) -> (Data, Vec<String>) {
        let values = self.data.iter().filter(|(name, _)| !stays_here(name));
        let is_lasting = |open: &&Open| {
            let pauses = open.widget.as_ref().is_some_and(|widget| widget.pauses);
            open.pin.is_none() && !open.is_leaving && !pauses
        };
        let shown = self.open.iter().filter(is_lasting).map(|open| open.file.clone());
        (values.map(|(name, value)| (name.clone(), value.clone())).collect(), shown.collect())
    }

    /// From now on, only these values are set and only these widgets are shown.
    pub fn restore(&mut self, values: Data, widgets: &[String]) {
        self.data.retain(|name, _| stays_here(name));
        self.data.extend(values.into_iter().filter(|(name, _)| !stays_here(name)));
        self.open.retain(|open| open.pin.is_some() || widgets.contains(&open.file) && !open.is_leaving);
        widgets.iter().for_each(|widget| self.show(widget));
    }

    // ---- For the program around the game ----

    pub fn set_size(&mut self, width: u32, height: u32) {
        self.size = vec2(width.max(1) as f32, height.max(1) as f32);
    }

    /// Of the screen, in pixels.
    pub fn size(&self) -> Vec2 {
        self.size
    }

    /// Pixels per unit.
    pub fn scale(&self) -> f32 {
        self.size.min_element() / UNITS
    }

    /// Whether a menu wants all keys and the mouse.
    pub fn is_modal(&self) -> bool {
        self.open.iter().any(|open| !open.is_leaving && open.kind() == Kind::Menu)
    }

    /// Whether the game has to stand still.
    pub fn pauses(&self) -> bool {
        self.open.iter().any(|open| !open.is_leaving && open.widget.as_ref().is_some_and(|widget| widget.pauses))
    }

    /// Forgets what is shown and what the game has set, but not what is about
    /// this computer, such as `settings.`.
    pub fn start_over(&mut self) {
        self.open.clear();
        self.calls.clear();
        self.requests.clear();
        self.sounds.clear();
        self.data.retain(|name, _| stays_here(name));
        self.take_part(self.company.part, self.company.here);
    }

    /// To be called when the game has seen the calls.
    pub fn forget_calls(&mut self) {
        self.calls.clear();
        self.company.calls.clear();
    }

    /// Asks the program around the game for something, as buttons do.
    pub fn request(&mut self, request: Request) {
        self.requests.push(request);
    }

    pub fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }

    /// Sounds that should be played now.
    pub fn take_sounds(&mut self) -> Vec<String> {
        std::mem::take(&mut self.sounds)
    }

    /// Reads the files of what was shown a moment ago. Until then nobody knows
    /// whether it is a menu.
    pub fn prepare(&mut self, assets: &Assets) {
        for open in self.open.iter_mut().filter(|open| open.widget.is_none()) {
            open.widget = assets.widget(&open.file).ok();
        }
    }

    /// Moves everything on by some seconds and lays it out.
    pub fn update(&mut self, assets: &Assets, dt: f32) {
        self.hand.time += dt;
        let screen = self.size;
        let scale = self.scale();
        let texts = assets.language(&self.language).ok();
        let menu = f32::from(self.is_modal());
        let nothing = Data::new();
        let mine = self.company.own.get(&self.company.here).unwrap_or(&nothing);
        for open in &mut self.open {
            if let Some(pin) = &mut open.pin {
                open.is_leaving |= !std::mem::replace(&mut pin.is_wanted, false);
            }
            match assets.widget(&open.file) {
                Ok(widget) => open.widget = Some(widget),
                // The version before may still be good.
                Err(error) => self.reports.tell(error),
            }
            let Some(widget) = open.widget.clone() else { continue };
            open.age += dt;
            open.states.values_mut().for_each(|state| state.in_use = false);
            let mut values = numbers(&widget.values);
            values.extend(numbers(&self.data));
            values.extend(numbers(mine));
            values.extend(numbers(&open.own));
            let pin_scale = open.pin.map_or(1.0, |pin| pin.scale);
            let units = screen / scale;
            let known = [("time", open.age), ("menu", menu), ("screen_width", units.x), ("screen_height", units.y)];
            for (name, value) in known {
                values.insert(name.to_owned(), number(value));
            }
            let mut walk = Walk {
                widget: &widget,
                id: open.id,
                is_leaving: open.is_leaving,
                values,
                data: [&open.own, mine, &self.data, &widget.values],
                texts: texts.as_deref(),
                states: &mut open.states,
                hand: &self.hand,
                reports: &mut self.reports,
                fonts: &mut self.fonts,
                assets,
                scale: scale * pin_scale,
                dt,
                items: Vec::new(),
                slabs: Vec::new(),
                is_moving: false,
                choice: None,
                input: None,
            };
            walk.add(0, None, 0, true);
            let is_moving = walk.is_moving;
            let (items, mut slabs) = (walk.items, walk.slabs);

            // Sizes and places.
            let scale = scale * pin_scale;
            let (fonts, states) = (&mut self.fonts, &mut open.states);
            let mut measure = |i: usize, width: f32| {
                let item: &Item = &items[i];
                match &item.content {
                    Content::None => Vec2::ZERO,
                    Content::Text(_) => {
                        let block = states.get_mut(&item.key).and_then(|state| state.block.as_mut());
                        block.map_or(Vec2::ZERO, |block| block.measure(fonts, width * scale) / scale)
                    }
                    Content::Icon { .. } => Vec2::splat(item.size),
                    Content::Image(picture, _) => {
                        let natural = vec2(picture.width as f32, picture.height as f32);
                        natural * (width / natural.x).min(1.0)
                    }
                }
            };
            let mut tree = Tree { slabs: &mut slabs, measure: &mut measure };
            match open.pin {
                _ if items.is_empty() => {}
                None => tree.place(0, Rect::new(Vec2::ZERO, screen / scale)),
                Some(pin) => tree.pin(0, pin.place / scale),
            }
            for (item, slab) in items.iter().zip(&slabs).filter(|(_, slab)| slab.scrolls) {
                if let Some(state) = open.states.get_mut(&item.key) {
                    state.scroll = slab.scroll;
                }
            }
            open.states.retain(|_, state| state.in_use);
            (open.items, open.slabs) = (items, slabs);
            Painter::find_places(open, scale);
            if open.is_leaving && !is_moving {
                open.widget = None;
            }
        }
        self.open.retain(|open| !open.is_leaving || open.widget.is_some());
        self.settle();
    }

    /// Everything that is shown, as rectangles from back to front.
    pub fn paint(&mut self) -> DrawList {
        let mut quads = Vec::new();
        for attempt in 0..2 {
            quads.clear();
            for i in self.in_order() {
                let open = &mut self.open[i];
                let scale = self.size.min_element() / UNITS * open.pin.map_or(1.0, |pin| pin.scale);
                let hand = &self.hand;
                Painter::new(open, scale, self.size, &mut self.fonts, &mut self.pictures, hand, &mut quads).run();
            }
            if attempt == 0 && self.pictures.is_full() {
                // Everything that is still needed gets a place in a new one.
                self.pictures.clear();
            } else {
                break;
            }
        }
        DrawList { quads, atlas: self.pictures.atlas.clone() }
    }

    /// Numbers of the open widgets from back to front.
    pub(crate) fn in_order(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.open.len()).collect();
        let rank = |i: &usize| {
            let open = &self.open[*i];
            let order = open.widget.as_ref().map_or(0, |widget| widget.order);
            (open.pin.is_none(), open.kind() == Kind::Menu, order)
        };
        order.sort_by_key(rank);
        order
    }

    // ---- For tests and tools ----

    /// All boxes that have a name, a text or a use, from back to front.
    pub fn boxes(&self) -> Vec<BoxInfo> {
        let mut boxes = Vec::new();
        for open in self.in_order().into_iter().map(|i| &self.open[i]) {
            let Some(widget) = &open.widget else { continue };
            for item in &open.items {
                let node = &widget.nodes[item.node];
                let text = open.text_of(item);
                if node.name.is_empty() && text.is_empty() && node.act == Act::None {
                    continue;
                }
                boxes.push(BoxInfo {
                    widget: open.file.clone(),
                    name: node.name.clone(),
                    text,
                    role: match node.act {
                        Act::None => "",
                        Act::Press => "button",
                        Act::Slider(_) => "slider",
                        Act::Toggle(_) => "toggle",
                        Act::Choice(_) => "choice",
                        Act::Input(_) => "input",
                    },
                    rect: item.hit,
                    is_enabled: item.is_enabled,
                    is_focused: self.hand.focus == Some((open.id, item.key)),
                });
            }
        }
        boxes
    }

    /// The box with a name, or else with a text.
    pub fn find(&self, name: &str) -> Option<BoxInfo> {
        let boxes = self.boxes();
        let by_name = boxes.iter().rfind(|info| info.name == name);
        by_name.or_else(|| boxes.iter().rfind(|info| info.text == name)).cloned()
    }
}

impl Open {
    pub fn kind(&self) -> Kind {
        self.widget.as_ref().map_or(Kind::Hud, |widget| widget.kind)
    }

    pub fn text_of(&self, item: &Item) -> String {
        let block = self.states.get(&item.key).and_then(|state| state.block.as_ref());
        match (&item.content, block) {
            (Content::Text(_), Some(block)) => block.text(),
            _ => String::new(),
        }
    }
}

fn number(value: f32) -> Value {
    Value::Number(Array::Same(value))
}

fn numbers(data: &Data) -> Values {
    data.iter().map(|(name, value)| (name.clone(), number(value.number()))).collect()
}

/// Goes through the boxes of a widget and decides how each is right now.
struct Walk<'a> {
    widget: &'a Widget,
    id: u64,
    is_leaving: bool,
    /// What formulas know.
    values: Values,
    /// What texts know. The first ones win.
    data: [&'a Data; 4],
    texts: Option<&'a BTreeMap<String, String>>,
    states: &'a mut HashMap<u64, State>,
    hand: &'a Hand,
    reports: &'a mut Reports,
    fonts: &'a mut Fonts,
    assets: &'a Assets,
    scale: f32,
    dt: f32,
    items: Vec<Item>,
    slabs: Vec<Slab>,
    /// Whether something is still on its way out.
    is_moving: bool,
    /// Name of the option that is chosen in the box around.
    choice: Option<Datum>,
    /// The box around that is typed into, with the name of its value.
    input: Option<(u64, String)>,
}

impl Walk<'_> {
    fn amount(&mut self, amount: &Amount) -> f32 {
        match amount {
            Amount::Fixed(number) => *number,
            Amount::Formula(formula) => formula.ask(&self.values).unwrap_or_else(|error| {
                self.reports.tell(format!("{}: {error}", self.widget.name));
                0.0
            }),
        }
    }

    /// For as long as something is worked out, names have other values.
    fn with<T>(&mut self, names: &[(&str, f32)], work: impl FnOnce(&mut Self) -> T) -> T {
        let before: Vec<_> =
            names.iter().map(|(name, value)| self.values.insert((*name).to_owned(), number(*value))).collect();
        let result = work(self);
        for ((name, _), before) in names.iter().zip(before) {
            match before {
                Some(value) => self.values.insert((*name).to_owned(), value),
                None => self.values.remove(*name),
            };
        }
        result
    }

    /// Adds a box as often as it wants to be there.
    fn add(&mut self, node: usize, parent: Option<usize>, parent_key: u64, is_enabled: bool) {
        let widget = self.widget;
        let node = &widget.nodes[node];
        let Some(repeat) = &node.repeat else { return self.add_one(node, parent, parent_key, 0, is_enabled) };
        let count = self.amount(repeat).clamp(0.0, 1000.0) as usize;
        for i in 0..count {
            self.with(&[("i", i as f32), ("count", count as f32)], |walk| {
                walk.add_one(node, parent, parent_key, i, is_enabled);
            });
        }
    }

    fn add_one(&mut self, node: &Node, parent: Option<usize>, parent_key: u64, index: usize, is_enabled: bool) {
        // The same box has the same key in every frame.
        let key = (parent_key ^ (node.number as u64 + 1) << 20 ^ index as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        // What a box does decides what the formulas inside know.
        let own = match &node.act {
            Act::Slider(slider) => {
                let value = self.data(&slider.value).map_or(slider.from, Datum::number);
                let share = (value - slider.from) / (slider.to - slider.from);
                vec![("value", value), ("share", if share.is_finite() { share.clamp(0.0, 1.0) } else { 0.0 })]
            }
            Act::Toggle(value) => vec![("on", f32::from(self.data(value).is_some_and(|value| value.number() > 0.5)))],
            _ => Vec::new(),
        };
        let around = (self.choice.clone(), self.input.clone());
        match &node.act {
            Act::Choice(choice) => {
                let label = choice.current(self.data(&choice.value)).map_or("", |(_, label)| label);
                self.choice = Some(Datum::from(label));
            }
            Act::Input(value) => self.input = Some((key, value.clone())),
            _ => {}
        }
        self.with(&own, |walk| walk.add_known(node, parent, key, index, is_enabled));
        (self.choice, self.input) = around;
    }

    fn data(&self, name: &str) -> Option<&Datum> {
        self.data.iter().find_map(|data| data.get(name))
    }

    fn add_known(&mut self, node: &Node, parent: Option<usize>, key: u64, index: usize, is_enabled: bool) {
        let is_visible = node.visible.as_ref().is_none_or(|visible| self.amount(visible) > 0.5);
        let Some(there) = self.come_or_go(node, key, index, is_visible) else { return };
        let is_enabled = is_enabled && node.enabled.as_ref().is_none_or(|enabled| self.amount(enabled) > 0.5);

        let look = self.look(node, key, is_enabled, there);
        let size = self.amount(&node.size);
        let (content, is_hint) = self.content(node, key, index, size);
        let mut lengths = [Length::Fit; 2];
        for (axis, extent) in [&node.width, &node.height].into_iter().enumerate() {
            lengths[axis] = match extent {
                Extent::Fit => Length::Fit,
                Extent::Fill(weight) => Length::Fill(*weight),
                Extent::Units(units) => Length::Units(self.smooth(node, key, axis, units)),
                Extent::Part(share) => Length::Part(self.smooth(node, key, axis, share) / 100.0),
            };
        }
        let at = vec2(self.smooth(node, key, 2, &node.at.0), self.smooth(node, key, 3, &node.at.1));

        let number = self.items.len();
        self.items.push(Item {
            node: node.number,
            key,
            parent,
            look,
            content,
            size,
            is_hint,
            input: self.input.as_ref().map(|(input, _)| *input),
            is_enabled,
            is_there: there > 0.5 && !self.is_leaving,
            hit: Rect::default(),
        });
        self.slabs.push(Slab {
            layout: node.layout,
            lengths,
            limits: node.limits,
            padding: node.padding,
            gap: node.gap,
            align: node.align,
            justify: node.justify,
            at,
            scroll: self.states.get(&key).map_or(0.0, |state| state.scroll),
            scrolls: node.scroll,
            ..Slab::default()
        });
        if let Some(parent) = parent {
            self.slabs[parent].children.push(number);
        }
        for child in &node.children {
            self.add(*child, Some(number), key, is_enabled);
        }
    }

    /// How far a box is on its way in or out. None if it is not there.
    fn come_or_go(&mut self, node: &Node, key: u64, index: usize, is_visible: bool) -> Option<f32> {
        let is_known = self.states.contains_key(&key);
        // Whatever leaves with its widget and has no way out stays to the end.
        let goes = !is_visible || (self.is_leaving && node.leave.is_some());
        if goes && !is_known {
            return None;
        }
        let state = self.states.entry(key).or_default();
        state.is_going = goes;
        let step = |travel: &Travel| if travel.time > 0.0 { self.dt / travel.time } else { 1.0 };
        if goes {
            let travel = node.leave.as_ref()?;
            state.there -= step(travel);
            state.waited = 0.0;
            if state.there <= 0.0 {
                return None;
            }
            self.is_moving |= self.is_leaving;
        } else if let Some(travel) = &node.enter {
            state.waited += if is_known { self.dt } else { 0.0 };
            if state.waited >= travel.delay + travel.stagger * index as f32 && is_known {
                state.there = (state.there + step(travel)).min(1.0);
            }
        } else {
            state.there = 1.0;
        }
        state.in_use = true;
        Some(state.there)
    }

    fn look(&mut self, node: &Node, key: u64, is_enabled: bool, there: f32) -> Drawn {
        let me = Some((self.id, key));
        let is_on = match &node.act {
            Act::Toggle(value) => self.data(value).is_some_and(|value| value.number() > 0.5),
            _ => false,
        };
        let is_focused = self.hand.focus == me && !self.hand.uses_mouse;
        let states = [
            (is_on, &node.chosen),
            (is_focused || (self.hand.typing == me && me.is_some()), &node.focused),
            (is_enabled && (self.hand.hover == me || is_focused), &node.hover),
            (is_enabled && self.hand.held == me && self.hand.hover == me, &node.pressed),
            (!is_enabled, &node.disabled),
        ];
        let mut look = node.look.clone();
        for (_, state) in states.into_iter().filter(|(is_so, _)| *is_so) {
            look = state.over(&look);
        }
        let goal = Drawn::new(&look, &mut |amount| self.amount(amount));
        let share = 1.0 - (-3.0 * self.dt / node.ease.max(1e-4)).exp();
        let state = self.states.entry(key).or_default();
        let now = state.look.map_or(goal, |look| look.mix(goal, share));
        state.look = Some(now);
        let travel = if state.is_going { &node.leave } else { &node.enter };
        travel.as_ref().map_or(now, |travel| now.travelling(travel, there))
    }

    /// A number that follows its formula softly.
    fn smooth(&mut self, node: &Node, key: u64, which: usize, amount: &Amount) -> f32 {
        let goal = self.amount(amount);
        if let Amount::Fixed(_) = amount {
            return goal;
        }
        let share = 1.0 - (-3.0 * self.dt / node.ease.max(1e-4)).exp();
        let now = &mut self.states.entry(key).or_default().numbers[which];
        let value = now.map_or(goal, |before| before + (goal - before) * share);
        *now = Some(value);
        value
    }

    /// What is in the box, and whether it is only a hint.
    fn content(&mut self, node: &Node, key: u64, index: usize, size: f32) -> (Content, bool) {
        let Content::Text(text) = &node.content else { return (node.content.clone(), false) };
        let typed = self.input.as_ref().map(|(input, value)| {
            let text = match self.data(value) {
                Some(Datum::Text(text)) => text.clone(),
                Some(other) => other.number().to_string(),
                None => String::new(),
            };
            if self.hand.typing == Some((self.id, *input)) { self.hand.with_marked(&text) } else { text }
        });
        let is_hint = typed.as_ref().is_some_and(String::is_empty) && !node.hint.is_empty();
        let words = match typed {
            Some(typed) if !is_hint => typed,
            _ => self.text(if is_hint { &node.hint } else { text }, index),
        };
        let parts = parts(&words, &self.widget.spans);
        let words = Words { parts, letters: node.letters.clone(), pixels: size * self.scale };
        let state = self.states.entry(key).or_default();
        if state.block.as_ref().is_none_or(|block| block.words != words) {
            state.block = Some(self.fonts.block(self.assets, words));
        }
        (node.content.clone(), is_hint)
    }

    /// A text in the language of the player, with its gaps filled.
    fn text(&mut self, text: &str, index: usize) -> String {
        let (data, choice, values) = (self.data, self.choice.as_ref(), &self.values);
        let look_up = |name: &str| {
            let set = choice.filter(|_| name == "choice").or_else(|| data.iter().find_map(|data| data.get(name)));
            // Such as the `share` of a slider.
            set.cloned().or_else(|| match values.get(name) {
                Some(Value::Number(Array::Same(number))) => Some(Datum::Number(*number)),
                _ => None,
            })
        };
        let mut text = text.to_owned();
        // Values can be keys as well, such as the name of a level.
        for depth in 0..3 {
            let translated = text.strip_prefix('#').map(|key| (key, self.texts.and_then(|texts| texts.get(key))));
            let words = match translated {
                Some((_, Some(words))) => words.as_str(),
                Some((key, None)) if depth == 0 => {
                    self.reports.tell(format!("{}: there is no text for #{key}", self.widget.name));
                    return text;
                }
                Some(_) => return text,
                None if depth > 0 => return text,
                None => &text,
            };
            match fill(words, index, &mut &look_up) {
                Ok(filled) => text = filled,
                Err(error) => {
                    self.reports.tell(format!("{}: {error}", self.widget.name));
                    return words.to_owned();
                }
            }
        }
        text
    }
}
