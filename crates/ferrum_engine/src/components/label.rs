use ferrum_core::Name;
use ferrum_object::Object;
use ferrum_ui::Data;

use crate::Component;

/// Shows a widget wherever the component is seen on the screen: a name above a
/// head, a hint beside a lever.
#[derive(Object)]
pub struct Label {
    #[property(category = "Label", asset = "widget")]
    pub widget: Name,
    /// The widget shows it with `{text}`. `#key` is translated.
    #[property(category = "Label")]
    pub text: String,
    #[property(category = "Label")]
    pub visible: bool,
    /// How close the player has to be, in cm. 0 for any distance.
    #[property(category = "Label", min = 0.0)]
    pub reach: f32,
    /// Seen from further away than this, in cm, it gets smaller. 0 for never.
    #[property(category = "Label", min = 0.0)]
    pub full_size: f32,
    /// Shows it even if something is in between.
    #[property(category = "Label")]
    pub through_walls: bool,
    /// Hides it from the player whose pawn it belongs to, like their own name.
    #[property(category = "Label")]
    pub for_others: bool,
    /// More values for the widget.
    #[state]
    pub values: Data,
}

impl Default for Label {
    fn default() -> Self {
        Self::new("engine/label.ron", "")
    }
}

impl Label {
    pub fn new(widget: &str, text: &str) -> Self {
        Self {
            widget: widget.into(),
            text: text.into(),
            visible: true,
            reach: 0.0,
            full_size: 900.0,
            through_walls: false,
            for_others: false,
            values: Data::new(),
        }
    }
}

impl Component for Label {}
