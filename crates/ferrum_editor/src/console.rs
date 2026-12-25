//! What the engine has to say, and what is wrong with the level.

use egui::{Color32, FontId, Rect, RichText, ScrollArea, Sense, Ui, WidgetInfo, accesskit::Role, pos2, vec2};
use ferrum_core::log::{self, Kind, Message};

use crate::{
    icons,
    texts::tr,
    theme,
    widgets::{IconButton, empty, matches, search},
    work::{Order, Work},
};

const MOST: usize = 2000;

#[derive(Default)]
pub struct Console {
    messages: Vec<Message>,
    words: String,
    only_warnings: bool,
    /// Up to which one they were seen.
    seen: u64,
    /// The last one that was told.
    told: u64,
}

impl Console {
    pub fn keep_up(&mut self) {
        self.messages.extend(log::since(self.messages.last().map_or(0, |message| message.number)));
        let extra = self.messages.len().saturating_sub(MOST);
        self.messages.drain(..extra);
    }

    /// Warnings that nobody has seen yet.
    pub fn news(&self) -> usize {
        self.messages.iter().filter(|message| message.number > self.seen && message.kind == Kind::Warning).count()
    }

    /// A warning that came since this was asked for the last time.
    pub fn take_warning(&mut self) -> Option<String> {
        let told = std::mem::replace(&mut self.told, self.messages.last()?.number);
        let news = self.messages.iter().rev().take_while(|message| message.number > told);
        news.filter(|message| message.kind == Kind::Warning).last().map(|message| message.text.clone())
    }

    pub fn show(&mut self, ui: &mut Ui) {
        self.seen = self.messages.last().map_or(0, |message| message.number);
        ui.horizontal(|ui| {
            search(ui, "find messages", &mut self.words, 230.0);
            let button = IconButton::new(icons::WARNING, "Only warnings").on(self.only_warnings);
            if button.show(ui).clicked() {
                self.only_warnings = !self.only_warnings;
            }
            if IconButton::new(icons::TRASH, "Empty the log").show(ui).clicked() {
                self.messages.clear();
            }
        });
        ui.add_space(2.0);
        let is_wanted = |message: &&Message| {
            (!self.only_warnings || message.kind == Kind::Warning) && matches(&message.text, &self.words)
        };
        let shown: Vec<_> = self.messages.iter().filter(is_wanted).collect();
        if shown.is_empty() {
            return empty(ui, tr("No messages"));
        }
        let start = shown[0].time;
        ScrollArea::vertical().auto_shrink(false).stick_to_bottom(true).id_salt("log").show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            // Only the last ones, because they can have any number of lines.
            for message in shown.iter().skip(shown.len().saturating_sub(300)) {
                ui.horizontal_top(|ui| {
                    let seconds = message.time.duration_since(start).unwrap_or_default().as_secs();
                    let time = format!("{:02}:{:02}", seconds / 60, seconds % 60);
                    ui.label(RichText::new(time).size(theme::SMALL).color(theme::WEAK.gamma_multiply(0.7)));
                    let color = if message.kind == Kind::Warning { theme::PROBLEM } else { theme::TEXT };
                    let label = egui::Label::new(RichText::new(&message.text).color(color)).selectable(true).wrap();
                    ui.add(label);
                });
            }
        });
    }
}

/// Entries of the level and files that do not work.
pub fn show_problems(ui: &mut Ui, work: &mut Work) {
    let entries = work.stage.problems().map(|(entry, text)| {
        let whose = work.label(entry.id);
        ((Some(entry.id), whose), text.to_owned())
    });
    let files = work.broken.iter().map(|(file, text)| ((None, file.clone()), text.clone()));
    let problems: Vec<_> = entries.chain(files).collect();
    if problems.is_empty() {
        return empty(ui, tr("Nothing is wrong with this level"));
    }
    ScrollArea::vertical().auto_shrink(false).id_salt("problems").show(ui, |ui| {
        for ((id, label), text) in problems {
            let font = FontId::proportional(theme::USUAL);
            let words = ui.painter().layout(text, font.clone(), theme::TEXT, ui.available_width() - 190.0);
            let height = words.size().y.max(18.0) + 8.0;
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
            response.widget_info(|| WidgetInfo::labeled(Role::ListItem, true, &label));
            let fill = if response.hovered() { theme::RAISED } else { Color32::TRANSPARENT };
            ui.painter().rect_filled(rect, 4.0, fill);
            let icon = Rect::from_min_size(rect.min + vec2(6.0, 5.0), vec2(14.0, 14.0));
            icons::paint(ui.painter(), icon, icons::WARNING, theme::PROBLEM);
            let name = ui.painter().with_clip_rect(rect.with_max_x(rect.min.x + 175.0));
            name.text(rect.min + vec2(28.0, 4.0), egui::Align2::LEFT_TOP, &label, font, theme::BRIGHT);
            ui.painter().galley(pos2(rect.min.x + 182.0, rect.min.y + 4.0), words, theme::TEXT);
            if response.clicked() {
                match id {
                    Some(id) => {
                        work.choose(Some(id), false);
                        work.order(Order::Focus);
                    }
                    None => work.order(Order::Read(label)),
                }
            }
        }
    });
}
