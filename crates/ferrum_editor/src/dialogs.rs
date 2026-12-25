//! Questions that have to be answered before anything else.

use egui::{Align, Context, Id, Key, Layout, Modal, Response, RichText, ScrollArea, TextEdit, Ui, vec2};

use crate::{
    content::Kind,
    texts::tr,
    theme,
    widgets::{matches, search},
    work::{Order, Work},
};

pub enum Dialog {
    /// Something would be lost.
    Unsaved(Order),
    SaveAs(String),
    Open(String),
    Keys,
}

pub enum Answer {
    Nothing,
    Do(Order),
    SaveThen(Order),
    ForgetThen(Order),
    SaveAs(String),
}

impl Dialog {
    pub fn unsaved(order: Order) -> Self {
        Self::Unsaved(order)
    }

    pub fn save_as(work: &Work) -> Self {
        Self::SaveAs(if work.file.is_empty() { "levels/new.ron".to_owned() } else { work.file.clone() })
    }

    pub fn open() -> Self {
        Self::Open(String::new())
    }

    /// The answer, once there is one.
    pub fn show(&mut self, ctx: &Context, work: &mut Work) -> Option<Answer> {
        let mut answer = None;
        let frame = egui::Frame::popup(&ctx.global_style()).inner_margin(18);
        let modal = Modal::new(Id::unique("dialog")).frame(frame).show(ctx, |ui| {
            ui.set_width(match self {
                Self::Keys => 560.0,
                _ => 420.0,
            });
            answer = match self {
                Self::Unsaved(order) => unsaved(ui, order, work),
                Self::SaveAs(file) => save_as(ui, file, work),
                Self::Open(words) => open(ui, words, work),
                Self::Keys => keys(ui),
            };
        });
        answer.or_else(|| modal.should_close().then_some(Answer::Nothing))
    }
}

fn title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).heading().color(theme::BRIGHT));
    ui.add_space(6.0);
}

fn main_button(ui: &mut Ui, text: &str) -> bool {
    let text = RichText::new(text).color(theme::BRIGHT);
    ui.add(egui::Button::new(text).fill(theme::ACCENT_DARK).min_size(vec2(90.0, 27.0))).clicked()
}

fn button(ui: &mut Ui, text: &str) -> bool {
    ui.add(egui::Button::new(text).min_size(vec2(90.0, 27.0))).clicked()
}

/// Whether somebody is done with a field. Typing goes there from the beginning.
fn takes_enter(ui: &Ui, field: &Response) -> bool {
    let enters = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
    if ui.memory(|memory| memory.focused().is_none()) {
        field.request_focus();
    }
    enters
}

fn unsaved(ui: &mut Ui, order: &Order, work: &Work) -> Option<Answer> {
    title(ui, tr("Save what you have changed?"));
    let name = if work.file.is_empty() { tr("New level") } else { &work.file };
    ui.label(format!("{name}: {}", tr("without saving, everything since the last time is lost.")));
    ui.add_space(12.0);
    let mut answer = None;
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if main_button(ui, tr("Save")) {
            answer = Some(Answer::SaveThen(order.clone()));
        }
        if button(ui, tr("Do not save")) {
            answer = Some(Answer::ForgetThen(order.clone()));
        }
        if button(ui, tr("Go back")) {
            answer = Some(Answer::Nothing);
        }
    });
    answer
}

fn save_as(ui: &mut Ui, file: &mut String, work: &Work) -> Option<Answer> {
    title(ui, tr("Save the level as"));
    let edit = ui.add(TextEdit::singleline(file).desired_width(f32::INFINITY).margin(vec2(8.0, 6.0)));
    let enters = takes_enter(ui, &edit);
    let name = file.trim().trim_start_matches('/').to_owned();
    let name = if name.ends_with(".ron") { name } else { format!("{name}.ron") };
    let is_usable = name != ".ron" && !name.split('/').any(|part| part.is_empty() || part == "..");
    let is_there = name != work.file && work.assets().find(&name).is_ok();
    ui.add_space(4.0);
    let hint = match () {
        () if !is_usable => tr("This is not a path inside the content of the game."),
        () if is_there => tr("There is such a file already. It will be replaced."),
        () => tr("A path inside the content of the game."),
    };
    let color = if is_there || !is_usable { theme::PROBLEM } else { theme::WEAK };
    ui.label(RichText::new(hint).size(theme::SMALL).color(color));
    ui.add_space(12.0);
    let mut answer = None;
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.add_enabled_ui(is_usable, |ui| {
            if main_button(ui, tr("Save")) || (enters && is_usable && !is_there) {
                answer = Some(Answer::SaveAs(name));
            }
        });
        if button(ui, tr("Go back")) {
            answer = Some(Answer::Nothing);
        }
    });
    answer
}

fn open(ui: &mut Ui, words: &mut String, work: &Work) -> Option<Answer> {
    title(ui, tr("Open a level"));
    let field = search(ui, "find levels", words, ui.available_width());
    let enters = takes_enter(ui, &field);
    ui.add_space(4.0);
    let fits = |item: &&crate::content::Item| item.kind == Kind::Level && matches(&item.name, words);
    let levels: Vec<_> = work.catalog.items().iter().filter(fits).map(|item| item.name.clone()).collect();
    let mut answer = None;
    if enters && let Some(first) = levels.first() {
        answer = Some(Answer::Do(Order::Open(first.clone())));
    }
    ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        for level in levels {
            let label = egui::Button::selectable(level == work.file, &level).min_size(vec2(ui.available_width(), 26.0));
            if ui.add(label).clicked() {
                answer = Some(Answer::Do(Order::Open(level)));
            }
        }
    });
    answer
}

fn keys(ui: &mut Ui) -> Option<Answer> {
    title(ui, tr("Keys and mouse"));
    let groups: [(&str, &[(&str, &str)]); 4] = [
        (
            "Looking around",
            &[
                ("Right button", "Look, and fly with W A S D Q E"),
                ("Wheel", "Closer or further; faster or slower while flying"),
                ("Middle button", "Slide sideways"),
                ("Alt + left button", "Go around what is in the middle"),
                ("F", "Show what is chosen"),
            ],
        ),
        (
            "Choosing",
            &[
                ("Click", "Choose; with Ctrl or Shift, more than one"),
                ("Drag over nothing", "Choose everything in a frame"),
                ("Esc", "Choose nothing"),
                ("Ctrl+A", "Choose everything"),
            ],
        ),
        (
            "Changing",
            &[
                ("W  E  R", "Move, turn, scale"),
                ("X", "Along the world or along the thing"),
                ("[  ]", "Smaller or larger steps"),
                ("Alt + pull", "Pull at a copy"),
                ("Esc while pulling", "Take it back"),
                ("End", "Down to the ground"),
                ("Ctrl+D  Del  F2", "Duplicate, delete, rename"),
                ("Ctrl+C  Ctrl+V", "Copy and paste, also as text from a level file"),
            ],
        ),
        (
            "Everything else",
            &[
                ("F5", "Play and stop"),
                ("Shift+F1", "Free the mouse while playing"),
                ("F11", "Nothing but the level"),
                ("G", "Icons on and off"),
            ],
        ),
    ];
    ScrollArea::vertical().max_height(560.0).auto_shrink([false, true]).show(ui, |ui| {
        for (name, lines) in groups {
            ui.label(RichText::new(tr(name)).font(theme::bold(12.5)).color(theme::ACCENT));
            egui::Grid::new(name).num_columns(2).min_col_width(150.0).spacing(vec2(12.0, 3.0)).show(ui, |ui| {
                for (key, what) in lines {
                    ui.label(RichText::new(tr(key)).color(theme::BRIGHT));
                    ui.label(tr(what));
                    ui.end_row();
                }
            });
            ui.add_space(8.0);
        }
    });
    let mut answer = None;
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if main_button(ui, tr("Good")) {
            answer = Some(Answer::Nothing);
        }
    });
    answer
}
