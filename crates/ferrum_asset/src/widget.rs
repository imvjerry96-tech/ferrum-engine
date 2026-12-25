//! What is drawn over the game: menus, bars, hints.
//!
//! ```ron
//! (
//!     kind: Menu,
//!     themes: ["ui/theme.ron"],
//!     root: (
//!         width: "fill", height: "fill", align: Center, justify: Center, gap: 16,
//!         children: [
//!             (text: "#pause.title", style: "title"),
//!             (text: "#pause.resume", style: "button", press: [Hide]),
//!             (text: "{volume:%}", visible: "volume > 0"),
//!         ],
//!     ),
//! )
//! ```
//!
//! Everything is a box. A box can hold a text, an icon, a picture and more
//! boxes, next to each other, below each other or on top of each other. Sizes
//! are given for a screen that is 1080 high and grow with the real one. Most
//! numbers can also be formulas about values that the game sets. They also know
//!
//! - `time` in seconds since the widget is shown, and `menu`, whether one is open,
//! - `screen_width` and `screen_height`,
//! - `i` and `count` inside boxes that are repeated,
//! - `value` and `share` (from 0 to 1) inside sliders, `on` inside toggles.

use std::{collections::BTreeMap, sync::Arc};

use ferrum_core::{Reader, Writer};
use ferrum_object::Pack;
use serde::{Deserialize, Serialize};

use crate::{AssetId, Texture, formula::Question};

/// Something the player sees or uses, ready to be shown.
#[derive(Debug)]
pub struct Widget {
    pub id: AssetId,
    pub name: String,
    pub kind: Kind,
    /// Those with higher numbers cover the others.
    pub order: i32,
    /// Whether the game stands still for as long as this is shown.
    pub pauses: bool,
    /// What the Escape key does.
    pub back: Vec<Command>,
    /// What counts for as long as the game has not said otherwise.
    pub values: BTreeMap<String, Datum>,
    /// All boxes. The first contains the others.
    pub nodes: Vec<Node>,
    /// How parts of texts look, written as `<name>part</>`.
    pub spans: BTreeMap<String, Span>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub enum Kind {
    /// Only shows things. The keys and the mouse belong to the game.
    #[default]
    Hud,
    /// Takes all keys and the mouse until it is closed.
    Menu,
}

/// What a button does.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub enum Command {
    /// Shows another widget as well.
    Show(String),
    /// Closes the widget with this button.
    Hide,
    /// Closes everything but the head-up displays.
    HideMenus,
    /// Gives a value to a name.
    Set(String, Datum),
    /// Tells the game, which asks `world.ui.called("name")`.
    Call(String),
    /// Leaves for another level.
    Open(String),
    /// Starts the level over.
    Restart,
    /// Ends the program.
    Quit,
    /// Lets others join the game.
    Host,
    /// Joins the game at the address that this value holds.
    Join(String),
    /// Goes on alone, or without guests.
    Leave,
    /// Saves the game under a name.
    Save(String),
    /// Goes on with a saved game.
    Load(String),
    Sound(String),
}

/// A value that widgets show and change.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Datum {
    Bool(bool),
    Number(f32),
    Text(String),
}

impl From<f32> for Datum {
    fn from(number: f32) -> Self {
        Self::Number(number)
    }
}

impl From<bool> for Datum {
    fn from(is_true: bool) -> Self {
        Self::Bool(is_true)
    }
}

impl From<&str> for Datum {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

impl Default for Datum {
    fn default() -> Self {
        Self::Bool(false)
    }
}

impl Pack for Datum {
    fn pack(&self, out: &mut Writer) {
        match self {
            Self::Bool(is_true) => out.u8((*is_true).into()),
            Self::Number(number) => {
                out.u8(2);
                out.f32(*number);
            }
            Self::Text(text) => {
                out.u8(3);
                out.text(text);
            }
        }
    }

    fn unpack(&mut self, input: &mut Reader) -> Option<()> {
        *self = match input.u8()? {
            0 => Self::Bool(false),
            1 => Self::Bool(true),
            2 => Self::Number(input.f32()?),
            3 => Self::Text(input.text()?.to_owned()),
            _ => return None,
        };
        Some(())
    }
}

impl Datum {
    /// What formulas calculate with: 1 for yes, 0 for no and for texts.
    pub fn number(&self) -> f32 {
        match self {
            Self::Bool(is_true) => f32::from(*is_true),
            Self::Number(number) => *number,
            Self::Text(text) => text.trim().parse().unwrap_or(0.0),
        }
    }
}

/// A number, or a formula for one.
#[derive(Clone, Debug, Deserialize)]
#[serde(try_from = "Datum")]
pub enum Amount {
    Fixed(f32),
    Formula(Arc<Question>),
}

impl Default for Amount {
    fn default() -> Self {
        Self::Fixed(0.0)
    }
}

impl TryFrom<Datum> for Amount {
    type Error = String;

    fn try_from(text: Datum) -> Result<Self, String> {
        Ok(match text {
            Datum::Text(text) => Self::Formula(Arc::new(Question::parse(&text).map_err(|e| format!("{text}: {e}"))?)),
            number => Self::Fixed(number.number()),
        })
    }
}

/// How wide or high a box is.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(try_from = "Datum")]
pub enum Extent {
    /// As its content needs, written `"fit"`.
    #[default]
    Fit,
    /// All that others leave over, written `"fill"`. With `"fill 2"` twice as
    /// much as the others that fill.
    Fill(f32),
    Units(Amount),
    /// Of the box around it, written `"50%"`.
    Part(Amount),
}

impl TryFrom<Datum> for Extent {
    type Error = String;

    fn try_from(text: Datum) -> Result<Self, String> {
        let Datum::Text(text) = &text else { return Ok(Self::Units(text.try_into()?)) };
        let text = text.trim();
        if text == "fit" {
            return Ok(Self::Fit);
        }
        if let Some(weight) = text.strip_prefix("fill") {
            let weight = if weight.is_empty() { Ok(1.0) } else { weight.trim().parse() };
            return weight.map(Self::Fill).map_err(|_| format!("{text}: a size is a number, fit, fill, fill 2 or 50%"));
        }
        match text.strip_suffix('%') {
            Some(share) => Datum::Text(share.to_owned()).try_into().map(Self::Part),
            None => Datum::Text(text.to_owned()).try_into().map(Self::Units),
        }
    }
}

/// A colour as on the web: `#a0b0c0`, `#abc`, or `#a0b0c080` for half of it.
/// Stored the way screens show it, from 0 to 1, with opacity as the last number.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(try_from = "String")]
pub struct Paint(pub [f32; 4]);

impl TryFrom<String> for Paint {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        let digits: Option<Vec<u32>> = text.strip_prefix('#').and_then(|t| t.chars().map(|c| c.to_digit(16)).collect());
        let channel = |i: usize, digits: &[u32], long: bool| {
            let byte = if long { digits[i * 2] * 16 + digits[i * 2 + 1] } else { digits[i] * 17 };
            byte as f32 / 255.0
        };
        match digits {
            Some(d) if matches!(d.len(), 3 | 4 | 6 | 8) => {
                let long = d.len() > 4;
                let count = d.len() / (1 + usize::from(long));
                Ok(Self([0, 1, 2, 3].map(|i| if i < count { channel(i, &d, long) } else { 1.0 })))
            }
            _ => Err(format!("colours look like #a0b0c0, or #a0b0c080 with half the opacity, not {text}")),
        }
    }
}

/// One colour, or two with a soft change between them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(from = "FillText")]
pub struct Fill {
    pub from: Paint,
    pub to: Paint,
    /// Direction of the change in degrees: 0 to the right, 90 down.
    pub angle: f32,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum FillText {
    Plain(Paint),
    Change {
        from: Paint,
        to: Paint,
        #[serde(default = "downwards")]
        angle: f32,
    },
}

fn downwards() -> f32 {
    90.0
}

impl From<FillText> for Fill {
    fn from(text: FillText) -> Self {
        match text {
            FillText::Plain(paint) => Self { from: paint, to: paint, angle: 90.0 },
            FillText::Change { from, to, angle } => Self { from, to, angle },
        }
    }
}

/// Distances from the four sides: one number for all, `(x, y)`, or
/// `(left, top, right, bottom)`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(from = "SidesText")]
pub struct Sides {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum SidesText {
    All(f32),
    Four(f32, f32, f32, f32),
    Two(f32, f32),
}

impl From<SidesText> for Sides {
    fn from(text: SidesText) -> Self {
        let (left, top, right, bottom) = match text {
            SidesText::All(x) => (x, x, x, x),
            SidesText::Four(left, top, right, bottom) => (left, top, right, bottom),
            SidesText::Two(x, y) => (x, y, x, y),
        };
        Self { left, top, right, bottom }
    }
}

/// How round the corners are: one number for all, or one each, clockwise from
/// the upper left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(from = "CornersText")]
pub struct Corners(pub [f32; 4]);

#[derive(Deserialize)]
#[serde(untagged)]
enum CornersText {
    All(f32),
    Each(f32, f32, f32, f32),
}

impl From<CornersText> for Corners {
    fn from(text: CornersText) -> Self {
        match text {
            CornersText::All(r) => Self([r; 4]),
            CornersText::Each(a, b, c, d) => Self([a, b, c, d]),
        }
    }
}

/// A soft copy below something. Bright colours make it a glow.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Shadow {
    /// How far the edge reaches.
    pub blur: f32,
    pub color: Paint,
    pub offset: (f32, f32),
    /// How much larger it is than what it belongs to.
    pub spread: f32,
}

impl Default for Shadow {
    fn default() -> Self {
        Self { blur: 12.0, color: Paint([0.0, 0.0, 0.0, 0.5]), offset: (0.0, 0.0), spread: 0.0 }
    }
}

/// How the boxes inside a box are placed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub enum Layout {
    Row,
    #[default]
    Column,
    /// On top of each other, each at its place `at`.
    Stack,
    /// In rows of so many equally wide columns.
    Grid(u32),
}

/// Across the direction of a row or column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
    /// As wide as the row or column allows.
    Stretch,
}

/// Along the direction of a row or column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub enum Justify {
    #[default]
    Start,
    Center,
    End,
    /// First and last at the ends, the others spread evenly between them.
    Between,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Deserialize)]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// How a picture gets into a box of another shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub enum Fitting {
    /// All of it, with bars left empty.
    #[default]
    Contain,
    /// No bars, with something cut off.
    Cover,
    /// Pulled out of shape.
    Stretch,
}

/// What a box moves by while it comes or goes.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Travel {
    pub opacity: f32,
    pub scale: f32,
    pub turn: f32,
    pub offset: (f32, f32),
    /// Seconds.
    pub time: f32,
    pub delay: f32,
    /// More delay for each of repeated boxes, so that they come one by one.
    pub stagger: f32,
    pub curve: Curve,
}

impl Default for Travel {
    fn default() -> Self {
        Self {
            opacity: 0.0,
            scale: 1.0,
            turn: 0.0,
            offset: (0.0, 0.0),
            time: 0.25,
            delay: 0.0,
            stagger: 0.0,
            curve: Curve::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub enum Curve {
    /// Quick at first, then slower and slower.
    #[default]
    Out,
    /// Slow at both ends.
    InOut,
    /// Goes a little too far and comes back.
    Back,
    Linear,
}

impl Curve {
    /// How far something has come after a share of the time.
    pub fn at(self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0);
        match self {
            Self::Out => 1.0 - (1.0 - x).powi(3),
            Self::InOut => x * x * (3.0 - 2.0 * x),
            Self::Back => 1.0 + 2.7 * (x - 1.0).powi(3) + 1.7 * (x - 1.0).powi(2),
            Self::Linear => x,
        }
    }
}

/// Sounds of a button.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sounds {
    pub hover: String,
    pub press: String,
}

/// Changes a number by dragging, or with the arrow keys.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slider {
    pub value: String,
    #[serde(default)]
    pub from: f32,
    #[serde(default = "one")]
    pub to: f32,
    /// Only multiples of this, and what one key press adds. 0 for any number.
    #[serde(default)]
    pub step: f32,
}

fn one() -> f32 {
    1.0
}

/// Goes through a list. Each option has a value and a name, which the text of
/// the box shows with `{choice}`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub value: String,
    pub options: Vec<(Datum, String)>,
}

impl Choice {
    /// The option with a value, or the first if there is none.
    pub fn current(&self, value: Option<&Datum>) -> Option<&(Datum, String)> {
        self.options.iter().find(|(option, _)| Some(option) == value).or_else(|| self.options.first())
    }
}

/// A struct whose fields are all optional, so that one can be laid over another.
macro_rules! layered {
    ($(#[$meta:meta])* $name:ident { $($(#[$doc:meta])* $field:ident: $type:ty,)* }) => {
        $(#[$meta])*
        #[derive(Clone, Debug, Default, Deserialize)]
        #[serde(default, deny_unknown_fields)]
        pub struct $name { $($(#[$doc])* pub $field: Option<$type>,)* }

        impl $name {
            /// This, with whatever it leaves open taken from below.
            pub fn over(&self, below: &Self) -> Self {
                Self { $($field: self.$field.clone().or_else(|| below.$field.clone()),)* }
            }
        }
    };
}

layered! {
    /// Everything about a box that can be different while the mouse is over it.
    /// Changes are not sudden, see `ease`.
    Look {
        background: Fill,
        /// Width and colour, inside the edge.
        border: (f32, Paint),
        radius: Corners,
        shadow: Shadow,
        /// From 0 to 1: how much the game behind the box is out of focus.
        blur: f32,
        /// Of texts and icons, in this box and all boxes inside.
        color: Paint,
        /// Around letters and icons.
        outline: (f32, Paint),
        /// Below letters and icons.
        glow: Shadow,
        opacity: Amount,
        /// Around the middle, along with everything inside.
        scale: Amount,
        /// In degrees.
        turn: Amount,
        /// Moves the box without any effect on the others.
        offset: (Amount, Amount),
    }
}

layered! {
    /// A box as written in a file. A style is one as well.
    NodeText {
        name: String,
        /// Names of styles. The first ones win.
        style: Names,

        background: Fill,
        border: (f32, Paint),
        radius: Corners,
        shadow: Shadow,
        blur: f32,
        color: Paint,
        outline: (f32, Paint),
        glow: Shadow,
        opacity: Amount,
        scale: Amount,
        turn: Amount,
        offset: (Amount, Amount),
        hover: Look,
        pressed: Look,
        focused: Look,
        disabled: Look,
        chosen: Look,
        /// Seconds until a change of the look is nearly done.
        ease: f32,
        enter: Travel,
        leave: Travel,

        layout: Layout,
        width: Extent,
        height: Extent,
        min_width: f32,
        max_width: f32,
        min_height: f32,
        max_height: f32,
        padding: Sides,
        gap: f32,
        /// Texts and icons are in the middle if nothing is said.
        align: Align,
        justify: Justify,
        /// Place in a stack: 0 is left or top, 1 is right or bottom.
        at: (Amount, Amount),
        /// Cuts off what is larger than the box.
        clip: bool,
        /// Lets the player move through what is higher than the box.
        scroll: bool,

        /// Shown as it is, except for `{name}`, which is the value of a name.
        /// `#key` is looked up in the texts of the player's language.
        text: String,
        font: String,
        /// Height of the letters, and of icons.
        size: Amount,
        /// 400 is normal, 700 is bold.
        weight: u16,
        italic: bool,
        text_align: TextAlign,
        /// Distance of lines, as a share of the size.
        line_height: f32,
        /// Between letters, as a share of the size.
        spacing: f32,
        wrap: bool,

        /// The name of an icon in a theme, or its path as in SVG files.
        icon: String,
        /// Draws only the line, this wide, instead of what is inside.
        stroke: f32,
        /// Width and height of the area that the path is made for.
        view: f32,

        image: String,
        fitting: Fitting,

        visible: Amount,
        enabled: Amount,
        /// Shows the box this many times. Formulas see `i` and `count`.
        repeat: Amount,

        press: Vec<Command>,
        /// A key that does the same as a click.
        key: String,
        slider: Slider,
        /// The name of a value that a click turns on and off.
        toggle: String,
        choice: Choice,
        /// The name of a text that the player can type.
        input: String,
        /// Stands where nothing has been typed yet.
        hint: String,
        /// Has the focus when the widget opens.
        focus: bool,
        sounds: Sounds,

        children: Vec<NodeText>,
    }
}

/// One name or several.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(from = "NamesText")]
pub struct Names(Vec<String>);

#[derive(Deserialize)]
#[serde(untagged)]
enum NamesText {
    One(String),
    Many(Vec<String>),
}

impl From<NamesText> for Names {
    fn from(text: NamesText) -> Self {
        match text {
            NamesText::One(name) => Self(vec![name]),
            NamesText::Many(names) => Self(names),
        }
    }
}

/// How letters look.
#[derive(Clone, Debug, PartialEq)]
pub struct Letters {
    /// A font file. Empty for the font of the engine.
    pub font: String,
    pub weight: Option<u16>,
    pub italic: bool,
    pub align: TextAlign,
    pub line_height: f32,
    pub spacing: f32,
    pub wrap: bool,
}

/// How a part of a text differs from the rest.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Span {
    pub color: Option<Paint>,
    pub font: Option<String>,
    pub weight: Option<u16>,
    pub italic: Option<bool>,
}

#[derive(Clone, Debug)]
pub enum Content {
    None,
    Text(String),
    Icon {
        /// As in SVG files.
        path: Arc<str>,
        view: f32,
        stroke: Option<f32>,
    },
    Image(Arc<Texture>, Fitting),
}

/// What a box does when it is used.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// Nothing: it cannot be used.
    None,
    Press,
    Slider(Slider),
    Toggle(String),
    Choice(Choice),
    Input(String),
}

/// A box, with everything decided that does not change.
#[derive(Clone, Debug)]
pub struct Node {
    pub name: String,
    /// Tells the box apart from the others when the file changes.
    pub number: usize,
    pub content: Content,
    pub letters: Letters,
    pub size: Amount,
    pub hint: String,

    pub look: Look,
    pub hover: Look,
    pub pressed: Look,
    pub focused: Look,
    pub disabled: Look,
    pub chosen: Look,
    pub ease: f32,
    pub enter: Option<Travel>,
    pub leave: Option<Travel>,

    pub layout: Layout,
    pub width: Extent,
    pub height: Extent,
    /// Smallest and largest width and height.
    pub limits: [(f32, f32); 2],
    pub padding: Sides,
    pub gap: f32,
    pub align: Align,
    pub justify: Justify,
    pub at: (Amount, Amount),
    pub clip: bool,
    pub scroll: bool,

    pub visible: Option<Amount>,
    pub enabled: Option<Amount>,
    pub repeat: Option<Amount>,

    pub act: Act,
    pub press: Vec<Command>,
    pub key: String,
    pub focus: bool,
    pub sounds: Sounds,

    /// Numbers of the boxes inside.
    pub children: Vec<usize>,
}

/// Styles and icons that several widgets share.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ThemeText {
    pub styles: BTreeMap<String, NodeText>,
    /// Paths as in SVG files, made for an area of 24 by 24.
    pub icons: BTreeMap<String, String>,
}

/// A widget as written in a `.ron` file.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WidgetText {
    pub kind: Kind,
    pub order: i32,
    pub pauses: bool,
    pub back: Vec<Command>,
    pub values: BTreeMap<String, Datum>,
    /// Files with styles and icons. The first ones win.
    pub themes: Vec<String>,
    pub styles: BTreeMap<String, NodeText>,
    pub icons: BTreeMap<String, String>,
    pub root: NodeText,
}

/// Where the other files come from.
pub struct Loaders<'a> {
    pub theme: &'a dyn Fn(&str) -> Result<Arc<ThemeText>, String>,
    pub picture: &'a dyn Fn(&str) -> Result<Arc<Texture>, String>,
    /// Finds out whether a font, a sound or another file can be used.
    pub check: &'a dyn Fn(&str, &str) -> Result<(), String>,
    /// Finds out whether a text exists in every language.
    pub translated: &'a dyn Fn(&str) -> Result<(), String>,
}

impl WidgetText {
    pub fn build(mut self, name: &str, loaders: &Loaders) -> Result<Widget, String> {
        for theme in &self.themes {
            let theme = (loaders.theme)(theme)?;
            for (name, style) in &theme.styles {
                self.styles.entry(name.clone()).or_insert_with(|| style.clone());
            }
            for (name, icon) in &theme.icons {
                self.icons.entry(name.clone()).or_insert_with(|| icon.clone());
            }
        }
        let mut builder = Builder { text: &self, loaders, nodes: Vec::new() };
        let letters = Letters {
            font: String::new(),
            weight: None,
            italic: false,
            align: TextAlign::Left,
            line_height: 1.3,
            spacing: 0.0,
            wrap: true,
        };
        // Whatever is not said otherwise covers the screen.
        let screen = NodeText {
            width: Some(Extent::Fill(1.0)),
            height: Some(Extent::Fill(1.0)),
            layout: Some(Layout::Stack),
            ..NodeText::default()
        };
        let root = builder.styled(&self.root)?.over(&screen);
        builder.add(&root, &letters, &Amount::Fixed(24.0)).map_err(|e| format!("root{e}"))?;
        let nodes = builder.nodes;
        self.back.iter().try_for_each(|command| check(command, loaders))?;
        let spans = self.styles.iter().map(|(name, style)| {
            let NodeText { color, font, weight, italic, .. } = style.clone();
            (name.clone(), Span { color, font, weight, italic })
        });
        Ok(Widget {
            id: AssetId::new(),
            name: name.to_owned(),
            kind: self.kind,
            order: self.order,
            pauses: self.pauses,
            back: self.back.clone(),
            values: self.values.clone(),
            spans: spans.collect(),
            nodes,
        })
    }
}

fn check(command: &Command, loaders: &Loaders) -> Result<(), String> {
    match command {
        Command::Show(file) => (loaders.check)("file", file),
        Command::Open(file) => (loaders.check)("file", file),
        Command::Sound(file) => (loaders.check)("sound", file),
        _ => Ok(()),
    }
}

struct Builder<'a> {
    text: &'a WidgetText,
    loaders: &'a Loaders<'a>,
    nodes: Vec<Node>,
}

impl Builder<'_> {
    /// A box with everything that its styles say.
    fn styled(&self, node: &NodeText) -> Result<NodeText, String> {
        self.with_styles(node, 0)
    }

    fn with_styles(&self, node: &NodeText, depth: usize) -> Result<NodeText, String> {
        let mut result = node.clone();
        for name in node.style.iter().flat_map(|names| &names.0) {
            let style = self.text.styles.get(name).ok_or_else(|| {
                let known: Vec<&str> = self.text.styles.keys().map(String::as_str).collect();
                format!(": there is no style `{name}`; there are: {}", known.join(", "))
            })?;
            if depth > 8 {
                return Err(format!(": the style `{name}` contains itself"));
            }
            let below = self.with_styles(style, depth + 1)?;
            // States are laid over each other too, not replaced.
            let state = |a: &Option<Look>, b: &Option<Look>| match (a, b) {
                (Some(a), Some(b)) => Some(a.over(b)),
                (a, b) => a.clone().or_else(|| b.clone()),
            };
            let states = [
                state(&result.hover, &below.hover),
                state(&result.pressed, &below.pressed),
                state(&result.focused, &below.focused),
                state(&result.disabled, &below.disabled),
                state(&result.chosen, &below.chosen),
            ];
            result = result.over(&below);
            [result.hover, result.pressed, result.focused, result.disabled, result.chosen] = states;
        }
        Ok(result)
    }

    /// Adds a box and all boxes inside it. Errors tell the way to the mistake.
    fn add(&mut self, text: &NodeText, letters: &Letters, size: &Amount) -> Result<usize, String> {
        let at = |what: String| format!(": {what}");
        let letters = Letters {
            font: text.font.clone().unwrap_or_else(|| letters.font.clone()),
            weight: text.weight.or(letters.weight),
            italic: text.italic.unwrap_or(letters.italic),
            align: match (text.text_align, text.justify) {
                (Some(align), _) => align,
                (None, Some(Justify::Center)) if text.children.is_none() => TextAlign::Center,
                _ => letters.align,
            },
            line_height: text.line_height.unwrap_or(letters.line_height),
            spacing: text.spacing.unwrap_or(letters.spacing),
            wrap: text.wrap.unwrap_or(letters.wrap),
        };
        let size = text.size.as_ref().unwrap_or(size);
        if text.font.is_some() && !letters.font.is_empty() {
            (self.loaders.check)("font", &letters.font).map_err(at)?;
        }

        let mut contents = Vec::new();
        if let Some(icon) = &text.icon {
            contents.push(self.icon(icon, text).map_err(at)?);
        }
        if let Some(image) = &text.image {
            let picture = (self.loaders.picture)(image).map_err(at)?;
            contents.push(Content::Image(picture, text.fitting.unwrap_or_default()));
        }
        if let Some(words) = &text.text {
            if let Some(key) = words.strip_prefix('#') {
                (self.loaders.translated)(key).map_err(at)?;
            }
            contents.push(Content::Text(words.clone()));
        } else if let Some(value) = &text.input {
            contents.push(Content::Text(format!("{{{value}}}")));
        }
        for command in text.press.iter().flatten() {
            check(command, self.loaders).map_err(at)?;
        }
        let sounds = text.sounds.clone().unwrap_or_default();
        for sound in [&sounds.hover, &sounds.press].into_iter().filter(|sound| !sound.is_empty()) {
            (self.loaders.check)("sound", sound).map_err(at)?;
        }

        let children = text.children.as_deref().unwrap_or_default();
        // A box with one content is that content. Otherwise each gets its own.
        let is_leaf = children.is_empty() && contents.len() <= 1;
        let act = match text {
            NodeText { slider: Some(slider), .. } => Act::Slider(slider.clone()),
            NodeText { toggle: Some(value), .. } => Act::Toggle(value.clone()),
            NodeText { choice: Some(choice), .. } if !choice.options.is_empty() => Act::Choice(choice.clone()),
            NodeText { input: Some(value), .. } => Act::Input(value.clone()),
            NodeText { press: Some(_), .. } => Act::Press,
            _ => Act::None,
        };
        let number = self.nodes.len();
        let limit = |low: Option<f32>, high: Option<f32>| (low.unwrap_or(0.0), high.unwrap_or(f32::INFINITY));
        self.nodes.push(Node {
            name: text.name.clone().unwrap_or_default(),
            number,
            content: if is_leaf { contents.pop().unwrap_or(Content::None) } else { Content::None },
            letters: letters.clone(),
            size: size.clone(),
            hint: text.hint.clone().unwrap_or_default(),
            look: Look {
                background: text.background,
                border: text.border,
                radius: text.radius,
                shadow: text.shadow,
                blur: text.blur,
                color: text.color,
                outline: text.outline,
                glow: text.glow,
                opacity: text.opacity.clone(),
                scale: text.scale.clone(),
                turn: text.turn.clone(),
                offset: text.offset.clone(),
            },
            hover: text.hover.clone().unwrap_or_default(),
            pressed: text.pressed.clone().unwrap_or_default(),
            focused: text.focused.clone().unwrap_or_default(),
            disabled: text.disabled.clone().unwrap_or_default(),
            chosen: text.chosen.clone().unwrap_or_default(),
            ease: text.ease.unwrap_or(0.12),
            enter: text.enter,
            leave: text.leave.or(text.enter),
            // Icons usually stand before their text.
            layout: text.layout.unwrap_or(if children.is_empty() { Layout::Row } else { Layout::Column }),
            width: text.width.clone().unwrap_or_default(),
            height: text.height.clone().unwrap_or_default(),
            limits: [limit(text.min_width, text.max_width), limit(text.min_height, text.max_height)],
            padding: text.padding.unwrap_or_default(),
            gap: text.gap.unwrap_or(0.0),
            align: text.align.unwrap_or(if children.is_empty() { Align::Center } else { Align::Start }),
            justify: text.justify.unwrap_or_default(),
            at: text.at.clone().unwrap_or_default(),
            clip: text.clip.unwrap_or(false) || text.scroll.unwrap_or(false),
            scroll: text.scroll.unwrap_or(false),
            visible: text.visible.clone(),
            enabled: text.enabled.clone(),
            repeat: text.repeat.clone(),
            act,
            press: text.press.clone().unwrap_or_default(),
            key: text.key.clone().unwrap_or_default(),
            focus: text.focus.unwrap_or(false),
            sounds,
            children: Vec::new(),
        });

        let mut inside = Vec::new();
        for content in contents {
            let child = self.add(&NodeText::default(), &letters, size)?;
            let hint = self.nodes[number].hint.clone();
            let node = &mut self.nodes[child];
            (node.content, node.hint) = (content, hint);
            if let Content::Text(_) = node.content {
                // Takes what the icon leaves over if the box is wide enough.
                node.width = Extent::Fit;
            }
            inside.push(child);
        }
        for (i, child) in children.iter().enumerate() {
            let label = child.name.as_ref().map_or(format!(".children[{i}]"), |name| format!(".{name}"));
            let child = self.styled(child).map_err(|e| format!("{label}{e}"))?;
            inside.push(self.add(&child, &letters, size).map_err(|e| format!("{label}{e}"))?);
        }
        self.nodes[number].children = inside;
        Ok(number)
    }

    fn icon(&self, icon: &str, text: &NodeText) -> Result<Content, String> {
        let is_path = icon.starts_with(['M', 'm']) && icon.contains(|c: char| c.is_ascii_digit());
        let path = match self.text.icons.get(icon) {
            Some(path) => path,
            None if is_path => icon,
            None => {
                let known: Vec<&str> = self.text.icons.keys().map(String::as_str).collect();
                return Err(format!("there is no icon `{icon}`; there are: {}", known.join(", ")));
            }
        };
        if let Err(place) = zeno::validate_svg(path) {
            let rest: String = path.chars().skip(place).take(20).collect();
            return Err(format!("the path of an icon goes wrong at letter {}, at `{rest}`", place + 1));
        }
        Ok(Content::Icon { path: path.into(), view: text.view.unwrap_or(24.0), stroke: text.stroke })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Assets;

    const THEME: &str = r##"(
        icons: {"ring": "M4 12A8 8 0 1 1 20 12A8 8 0 1 1 4 12Z"},
        styles: {
            "body": (size: 20, color: "#ffffff", hover: (color: "#ff0000", opacity: 0.5)),
            "button": (style: "body", width: 300, hover: (color: "#00ff00")),
            "loop": (style: "loop"),
        },
    )"##;

    fn widget(root: &str) -> Result<Arc<Widget>, String> {
        let file = format!("(themes: [\"theme.ron\"], root: (children: [{root}]))");
        let texts = [
            ("menu.ron", file.as_str()),
            ("theme.ron", THEME),
            ("texts/en.ron", r#"{"play": "Play", "only": "Only here"}"#),
            ("texts/vi.ron", r#"{"play": "Chơi"}"#),
        ];
        Assets::from_texts(&texts).widget("menu.ron")
    }

    /// The first box inside of everything.
    fn node(root: &str) -> Node {
        widget(root).unwrap_or_else(|error| panic!("{error}")).nodes[1].clone()
    }

    fn mistake(root: &str) -> String {
        widget(root).expect_err("there is a mistake")
    }

    #[test]
    fn styles_are_laid_over_each_other() {
        let button = node(r##"(style: "button", text: "Go", hover: (scale: 2))"##);
        assert!(matches!(button.size, Amount::Fixed(20.0)));
        assert!(matches!(button.width, Extent::Units(Amount::Fixed(300.0))));
        assert_eq!(button.look.color, Some(Paint([1.0; 4])));
        // The nearest one wins, for every part of a state on its own.
        assert_eq!(button.hover.color, Some(Paint([0.0, 1.0, 0.0, 1.0])));
        assert!(matches!(button.hover.opacity, Some(Amount::Fixed(0.5))));
        assert!(matches!(button.hover.scale, Some(Amount::Fixed(2.0))));
    }

    #[test]
    fn sizes_can_be_written_in_many_ways() {
        assert!(matches!(node("(text: \"a\")").width, Extent::Fit));
        assert!(matches!(node("(width: \"fill\")").width, Extent::Fill(1.0)));
        assert!(matches!(node("(width: \"fill 2.5\")").width, Extent::Fill(2.5)));
        assert!(matches!(node("(width: 40)").width, Extent::Units(Amount::Fixed(40.0))));
        assert!(matches!(node("(width: \"health * 3\")").width, Extent::Units(Amount::Formula(_))));
        assert!(matches!(node("(width: \"share * 100%\")").width, Extent::Part(Amount::Formula(_))));
        let padding = |text: &str| node(&format!("(padding: {text})")).padding;
        assert_eq!(padding("4"), padding("(4, 4)"));
        assert_eq!(padding("(1, 2)"), padding("(1, 2, 1, 2)"));
        assert_eq!(padding("(1, 2, 3, 4)"), Sides { left: 1.0, top: 2.0, right: 3.0, bottom: 4.0 });
    }

    #[test]
    fn colours_are_written_as_on_the_web() {
        let paint = |text: &str| Paint::try_from(text.to_owned());
        assert_eq!(paint("#f00"), Ok(Paint([1.0, 0.0, 0.0, 1.0])));
        assert_eq!(paint("#f00"), paint("#ff0000ff"));
        assert_eq!(paint("#33669980").unwrap().0[3], 128.0 / 255.0);
        for wrong in ["f00", "#f0", "#red", "#12345", "red"] {
            assert!(paint(wrong).unwrap_err().contains("#a0b0c0"), "{wrong}");
        }
    }

    #[test]
    fn an_icon_and_a_text_stand_beside_each_other() {
        let widget = widget(r#"(icon: "ring", text: "Sun")"#).unwrap();
        let [_, both, icon, text] = &widget.nodes[..] else { panic!("four boxes") };
        assert_eq!((both.layout, &both.children[..]), (Layout::Row, &[2, 3][..]));
        assert!(matches!(icon.content, Content::Icon { view: 24.0, stroke: None, .. }));
        assert!(matches!(&text.content, Content::Text(text) if text == "Sun"));
        assert!(matches!(node(r#"(icon: "M2 2L20 20", stroke: 2)"#).content, Content::Icon { stroke: Some(2.0), .. }));
    }

    #[test]
    fn mistakes_tell_where_they_are_and_what_would_be_right() {
        let error = mistake(r#"(name: "list", children: [(text: "a"), (style: "buton")])"#);
        assert!(error.contains("root.list.children[1]: there is no style `buton`"), "{error}");
        assert!(error.contains("body, button"), "{error}");
        assert!(mistake(r#"(style: "loop")"#).contains("contains itself"));
        assert!(mistake(r#"(icon: "moon")"#).contains("there is no icon `moon`; there are: ring"));
        assert!(mistake(r#"(icon: "M4 4X9 9")"#).contains("goes wrong at letter 5"));
        assert!(mistake(r##"(text: "#only")"##).contains("only"), "a language without this text");
        assert!(node(r##"(text: "#play")"##).name.is_empty());
        assert!(mistake("(width: \"health +\")").contains("health +"));
        assert!(mistake("(width: \"fill two\")").contains("a size is a number"));
        assert!(mistake(r#"(press: [Show("nowhere.ron")])"#).contains("nowhere.ron"));
        assert!(mistake("(colour: \"#fff\")").contains("colour"));
    }
}
