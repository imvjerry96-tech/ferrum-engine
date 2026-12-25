//! A place to read and change the text files of the game. The level shows what
//! becomes of them as soon as they are saved.

use std::{sync::Arc, time::SystemTime};

use egui::{
    Color32, FontId, Galley, RichText, ScrollArea, TextBuffer, TextEdit, Ui,
    text::{LayoutJob, TextFormat},
};

use crate::{
    icons,
    texts::tr,
    theme,
    widgets::{IconButton, empty},
    work::Work,
};

pub struct Reader {
    pub file: String,
    text: String,
    /// As it is on disk.
    saved: String,
    version: Option<SystemTime>,
}

impl Reader {
    pub fn open(file: &str, work: &Work) -> Result<Self, String> {
        let text = work.assets().read_text(file)?;
        let version = work.assets().version(file);
        Ok(Self { file: file.to_owned(), saved: text.clone(), text, version })
    }

    pub fn is_changed(&self) -> bool {
        self.text != self.saved
    }

    #[cfg(test)]
    pub fn replace(&mut self, from: &str, to: &str) {
        self.text = self.text.replace(from, to);
    }

    pub fn save(&mut self, work: &Work) -> Result<(), String> {
        work.write(&self.file, &self.text)?;
        self.saved.clone_from(&self.text);
        self.version = work.assets().version(&self.file);
        Ok(())
    }

    /// Takes over what others have written, unless it was changed here.
    fn keep_up(&mut self, work: &Work) {
        let version = work.assets().version(&self.file);
        if version != self.version && !self.is_changed() {
            self.version = version;
            if let Ok(text) = work.assets().read_text(&self.file) {
                self.saved.clone_from(&text);
                self.text = text;
            }
        }
    }

    /// Returns whether it should be saved.
    pub fn show(&mut self, ui: &mut Ui, work: &Work) -> bool {
        self.keep_up(work);
        let mut saves = false;
        ui.horizontal(|ui| {
            ui.add_enabled_ui(self.is_changed(), |ui| {
                saves = IconButton::new(icons::SAVE, "Save the file").show(ui).clicked();
                if IconButton::new(icons::RESET, "Back to what is on disk").show(ui).clicked() {
                    self.text.clone_from(&self.saved);
                }
            });
            let mark = if self.is_changed() { " •" } else { "" };
            ui.label(RichText::new(format!("{}{mark}", self.file)).color(theme::TEXT));
            let lines = self.text.lines().count();
            ui.label(RichText::new(format!("{lines} {}", tr("lines"))).color(theme::WEAK));
        });
        ScrollArea::both().auto_shrink(false).id_salt(&self.file).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                let font = FontId::monospace(13.0);
                let lines = self.text.lines().count() + usize::from(self.text.ends_with('\n') || self.text.is_empty());
                let numbers: String = (1..=lines).map(|line| format!("{line:>4}\n")).collect();
                ui.add_space(2.0);
                ui.vertical(|ui| {
                    ui.add_space(2.0);
                    ui.label(RichText::new(numbers).font(font.clone()).color(theme::WEAK.gamma_multiply(0.5)));
                });
                let mut layout = |ui: &Ui, text: &dyn TextBuffer, _: f32| -> Arc<Galley> {
                    ui.painter().layout_job(painted(text.as_str(), &font))
                };
                let id = ui.make_persistent_id((&self.file, "text"));
                let edit = TextEdit::multiline(&mut self.text).id(id).code_editor().frame(egui::Frame::NONE);
                ui.add(edit.desired_width(f32::INFINITY).layouter(&mut layout));
            });
        });
        saves
    }
}

pub fn show_nothing(ui: &Ui) {
    empty(ui, tr("Double click a file to read it here"));
}

const WORDS: [&str; 18] = [
    "fn", "let", "const", "if", "else", "for", "in", "while", "loop", "return", "break", "continue", "import", "as",
    "true", "false", "this", "None",
];

/// Colours for what programs and data are made of.
fn painted(text: &str, font: &FontId) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    let mut add = |part: &str, color: Color32| job.append(part, 0.0, TextFormat::simple(font.clone(), color));
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let (length, color) = if rest.starts_with("//") {
            (rest.find('\n').unwrap_or(rest.len()), Color32::from_rgb(112, 122, 138))
        } else if first == '"' {
            let mut is_escaped = false;
            let end = rest.char_indices().skip(1).find(|(_, letter)| {
                let is_end = *letter == '"' && !is_escaped;
                is_escaped = *letter == '\\' && !is_escaped;
                is_end
            });
            (end.map_or(rest.len(), |(at, _)| at + 1), Color32::from_rgb(166, 204, 128))
        } else if first.is_ascii_digit() {
            let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '.' && c != '_');
            (end.unwrap_or(rest.len()), Color32::from_rgb(240, 170, 110))
        } else if first.is_alphabetic() || first == '_' {
            let end = rest.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(rest.len());
            let next = rest[end..].trim_start().chars().next();
            let color = match (&rest[..end], next) {
                (word, _) if WORDS.contains(&word) => Color32::from_rgb(210, 140, 220),
                (_, Some('(')) => Color32::from_rgb(130, 180, 245),
                (_, Some(':' | '=')) => Color32::from_rgb(130, 205, 210),
                _ => theme::TEXT,
            };
            (end, color)
        } else {
            let end = rest.find(|c: char| c.is_alphanumeric() || c == '_' || c == '"' || c == '/');
            // A slash that begins no comment.
            (end.filter(|end| *end > 0).unwrap_or(first.len_utf8()), theme::WEAK)
        };
        add(&rest[..length], color);
        rest = &rest[length..];
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_leave_the_text_as_it_is() {
        let font = FontId::monospace(12.0);
        for text in ["", "a: 1.5, // \"no\"\nb(\"x\\\"y\") / 2", "\"open", "// Đèn lồng\nlet đèn = \"sáng\";", "a/b"]
        {
            let job = painted(text, &font);
            assert_eq!(job.text, text);
            let covered: usize =
                job.sections.iter().map(|section| section.byte_range.end.0 - section.byte_range.start.0).sum();
            assert_eq!(covered, text.len());
        }
        let job = painted("size: 3 // big", &font);
        let colors: Vec<_> = job.sections.iter().map(|section| section.format.color).collect();
        assert!(colors[0] != colors[2] && colors[2] != *colors.last().unwrap());
    }
}
