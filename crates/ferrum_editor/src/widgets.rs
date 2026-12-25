//! Small things that all panels are made of.

use egui::{
    Align2, Color32, FontId, Rect, Response, RichText, Sense, Stroke, TextEdit, Ui, Vec2, WidgetInfo, accesskit::Role,
    pos2, vec2,
};

use crate::{
    icons::{self, Icon},
    texts::tr,
    theme,
};

/// Something flat with a picture on it.
pub struct IconButton {
    icon: Icon,
    label: &'static str,
    text: Option<String>,
    is_on: bool,
    color: Option<Color32>,
    has_arrow: bool,
    height: f32,
}

/// How large a button with only a picture is.
pub const BUTTON: f32 = 26.0;
pub const SMALL_BUTTON: f32 = 20.0;

impl IconButton {
    /// The label is what tests and screen readers know it by, and what appears
    /// when the pointer stays on it.
    pub fn new(icon: Icon, label: &'static str) -> Self {
        Self { icon, label, text: None, is_on: false, color: None, has_arrow: false, height: BUTTON }
    }

    /// Words beside the picture.
    pub fn text(self, text: impl Into<String>) -> Self {
        Self { text: Some(text.into()), ..self }
    }

    pub fn on(self, is_on: bool) -> Self {
        Self { is_on, ..self }
    }

    pub fn color(self, color: Color32) -> Self {
        Self { color: Some(color), ..self }
    }

    /// For a place inside of a line.
    pub fn small(self) -> Self {
        Self { height: SMALL_BUTTON, ..self }
    }

    /// Shows that a list opens.
    pub fn arrow(self) -> Self {
        Self { has_arrow: true, ..self }
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        let label = tr(self.label);
        let font = FontId::proportional(theme::USUAL);
        let text = self.text.map(|text| ui.painter().layout_no_wrap(text, font, Color32::PLACEHOLDER));
        let height = self.height;
        let text_width = text.as_ref().map_or(0.0, |text| text.size().x + 7.0);
        let width = height + text_width + if self.has_arrow { 11.0 } else { 0.0 };
        let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
        response.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), self.is_on, label));
        let is_open = self.is_on;
        let (fill, color) = match () {
            () if !ui.is_enabled() => (Color32::TRANSPARENT, theme::WEAK.gamma_multiply(0.45)),
            () if response.is_pointer_button_down_on() => (theme::ACCENT_DARK, theme::BRIGHT),
            () if is_open => (theme::CHOSEN, theme::ACCENT),
            () if response.hovered() => (theme::HOVERED, theme::BRIGHT),
            () => (Color32::TRANSPARENT, self.color.unwrap_or(theme::TEXT)),
        };
        ui.painter().rect_filled(rect, 5.0, fill);
        let icon = Rect::from_center_size(
            pos2(rect.min.x + height * 0.5, rect.center().y),
            Vec2::splat((height * 0.65).round()),
        );
        icons::paint(ui.painter(), icon, self.icon, color);
        if let Some(text) = text {
            let at = pos2(rect.min.x + height - 2.0, rect.center().y - text.size().y * 0.5);
            ui.painter().galley_with_override_text_color(at, text, color);
        }
        if self.has_arrow {
            let arrow = Rect::from_center_size(pos2(rect.max.x - 8.0, rect.center().y + 1.0), vec2(9.0, 9.0));
            icons::paint(ui.painter(), arrow, icons::DOWN, color.gamma_multiply(0.7));
        }
        if label.is_empty() { response } else { response.on_hover_text(label) }
    }
}

/// A thin line between groups of buttons.
pub fn divider(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(9.0, 26.0), Sense::hover());
    let x = rect.center().x;
    ui.painter().line_segment([pos2(x, rect.min.y + 5.0), pos2(x, rect.max.y - 5.0)], Stroke::new(1.0, theme::EDGE));
}

/// One of several pages. Returns whether it was clicked.
pub fn tab(ui: &mut Ui, title: &'static str, count: Option<usize>, is_open: bool) -> bool {
    let title = tr(title);
    let text = count.map_or_else(|| title.to_owned(), |count| format!("{title}  {count}"));
    let color = if is_open { theme::BRIGHT } else { theme::WEAK };
    let text = ui.painter().layout_no_wrap(text, theme::bold(12.5), color);
    let (rect, response) = ui.allocate_exact_size(vec2(text.size().x + 20.0, 28.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Tab, true, is_open, title));
    let at = pos2(rect.min.x + 10.0, rect.center().y - text.size().y * 0.5);
    let color = if response.hovered() { theme::BRIGHT } else { color };
    ui.painter().galley_with_override_text_color(at, text, color);
    if is_open {
        let line = Rect::from_min_max(pos2(rect.min.x + 6.0, rect.max.y - 2.0), pos2(rect.max.x - 6.0, rect.max.y));
        ui.painter().rect_filled(line, 1.0, theme::ACCENT);
    }
    response.clicked()
}

/// A field to look for something. Escape empties it. Tests know it by its name.
pub fn search(ui: &mut Ui, name: &str, text: &mut String, width: f32) -> Response {
    let edit = TextEdit::singleline(text)
        .id(ui.make_persistent_id(name))
        .hint_text(RichText::new(tr("Search")).color(theme::WEAK))
        .desired_width(width - 30.0)
        .margin(egui::Margin { left: 24, right: 6, top: 3, bottom: 3 });
    let response = ui.add(edit).accessible_name(name);
    let rect = response.rect;
    let icon = Rect::from_center_size(pos2(rect.min.x + 13.0, rect.center().y), vec2(13.0, 13.0));
    icons::paint(ui.painter(), icon, icons::SEARCH, theme::WEAK);
    if response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Escape)) {
        text.clear();
    }
    response
}

/// Whether all words are somewhere in a text, in any order.
pub fn matches(text: &str, words: &str) -> bool {
    let text = text.to_lowercase();
    words.to_lowercase().split_whitespace().all(|word| text.contains(word))
}

/// Says why there is nothing to see.
pub fn empty(ui: &Ui, text: &str) {
    let font = FontId::proportional(theme::USUAL);
    ui.painter().text(ui.max_rect().center(), Align2::CENTER_CENTER, text, font, theme::WEAK);
}

/// An entry of a menu, with the keys that do the same.
pub fn menu_item(ui: &mut Ui, label: &'static str, keys: &str, is_enabled: bool) -> bool {
    let button = egui::Button::new(tr(label)).shortcut_text(RichText::new(keys).size(theme::SMALL).color(theme::WEAK));
    let response = ui.add_enabled(is_enabled, button.min_size(vec2(210.0, 24.0)));
    if response.clicked() {
        ui.close();
    }
    response.clicked()
}
