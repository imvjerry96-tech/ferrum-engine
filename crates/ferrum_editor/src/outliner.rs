//! The list of everything in the level.

use std::collections::HashSet;

use egui::{
    Color32, CornerRadius, FontId, Key, Rect, ScrollArea, Sense, TextEdit, Ui, WidgetInfo, accesskit::Role, pos2, vec2,
};

use crate::{
    document::EntryId,
    icons,
    overlay::icon_of,
    texts::tr,
    theme,
    widgets::{empty, matches, menu_item, search},
    work::{Order, Work, label, short_class},
};

const ROW: f32 = 23.0;

#[derive(Default)]
pub struct Outliner {
    words: String,
    /// Headings whose entries are not shown.
    closed: HashSet<String>,
    renames: Option<(EntryId, String)>,
    /// Chosen when the list was shown last, to notice what is new.
    seen: Option<EntryId>,
    /// Where the last click was, for choosing everything up to the next one.
    anchor: Option<EntryId>,
}

enum Row {
    Group { title: String, count: usize },
    Entry { id: EntryId, label: String },
}

impl Outliner {
    pub fn rename(&mut self, id: EntryId, work: &Work) {
        self.renames = Some((id, work.label(id)));
    }

    fn rows(&self, work: &Work) -> Vec<Row> {
        let is_searching = !self.words.trim().is_empty();
        let mut rows = Vec::new();
        let mut group: Option<(usize, bool)> = None;
        for entry in work.document.entries() {
            if let Some(title) = entry.heading() {
                let is_open = is_searching || !self.closed.contains(title);
                group = Some((rows.len(), is_open));
                rows.push(Row::Group { title: title.to_owned(), count: 0 });
            }
            let label = label(&entry.data).to_owned();
            if is_searching && !matches(&format!("{label} {}", entry.data.class), &self.words) {
                continue;
            }
            if let Some((row, _)) = group
                && let Row::Group { count, .. } = &mut rows[row]
            {
                *count += 1;
            }
            if group.is_none_or(|(_, is_open)| is_open) {
                rows.push(Row::Entry { id: entry.id, label });
            }
        }
        if is_searching {
            rows.retain(|row| !matches!(row, Row::Group { count: 0, .. }));
        }
        rows
    }

    pub fn show(&mut self, ui: &mut Ui, work: &mut Work) {
        ui.horizontal(|ui| {
            search(ui, "find actors", &mut self.words, ui.available_width());
        });
        ui.add_space(2.0);
        let rows = self.rows(work);
        if rows.is_empty() {
            return empty(ui, tr("Nothing found"));
        }
        let lead = work.lead();
        let mut target = None;
        if lead.is_some() && lead != self.seen {
            // Opens the group of what was chosen elsewhere.
            let place =
                |rows: &[Row]| rows.iter().position(|row| matches!(row, Row::Entry { id, .. } if Some(*id) == lead));
            target = place(&rows);
            if target.is_none() && self.words.is_empty() {
                self.closed.clear();
                target = place(&self.rows(work));
            }
        }
        self.seen = lead;
        ui.style_mut().spacing.item_spacing.y = 0.0;
        let mut area = ScrollArea::vertical().auto_shrink(false).id_salt("actors");
        if let Some(target) = target {
            // Only moves if it is not in sight.
            let (top, height) = (target as f32 * ROW, ui.available_height());
            let id = ui.make_persistent_id("actors");
            let now = egui::scroll_area::State::load(ui.ctx(), id).unwrap_or_default().clamped_offset().y;
            if top < now || top + ROW > now + height {
                area = area.vertical_scroll_offset((top - height * 0.4).max(0.0));
            }
        }
        area.show_rows(ui, ROW, rows.len(), |ui, range| {
            for row in &rows[range] {
                match row {
                    Row::Group { title, count } => self.group(ui, title, *count),
                    Row::Entry { id, label } => self.entry(ui, *id, label, &rows, work),
                }
            }
        });
    }

    fn group(&mut self, ui: &mut Ui, title: &str, count: usize) {
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
        let is_open = !self.closed.contains(title);
        response.widget_info(|| WidgetInfo::selected(Role::TreeItem, true, is_open, title));
        let color = if response.hovered() { theme::BRIGHT } else { theme::WEAK };
        let arrow = Rect::from_center_size(pos2(rect.min.x + 9.0, rect.center().y), vec2(10.0, 10.0));
        icons::paint(ui.painter(), arrow, if is_open { icons::DOWN } else { icons::RIGHT }, color);
        let painter = ui.painter().with_clip_rect(rect.with_max_x(rect.max.x - 34.0));
        let title_galley = painter.layout_no_wrap(title.to_owned(), theme::bold(theme::SMALL), color);
        painter.galley(pos2(rect.min.x + 18.0, rect.center().y - title_galley.size().y * 0.5), title_galley, color);
        let place = pos2(rect.max.x - 8.0, rect.center().y);
        let font = FontId::proportional(theme::SMALL);
        ui.painter().text(place, egui::Align2::RIGHT_CENTER, count, font, theme::WEAK.gamma_multiply(0.8));
        if response.clicked() && !self.closed.remove(title) {
            self.closed.insert(title.to_owned());
        }
    }

    fn entry(&mut self, ui: &mut Ui, id: EntryId, label: &str, rows: &[Row], work: &mut Work) {
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
        let is_chosen = work.is_chosen(id);
        response.widget_info(|| WidgetInfo::selected(Role::ListItem, true, is_chosen, label));
        let Some(entry) = work.document.get(id).cloned() else { return };
        let has_problem = !work.stage.problems_of(id).is_empty();
        let fill = match () {
            () if is_chosen => theme::CHOSEN,
            () if response.hovered() => theme::RAISED,
            () => Color32::TRANSPARENT,
        };
        ui.painter().rect_filled(rect.shrink2(vec2(1.0, 0.5)), CornerRadius::same(4), fill);
        let color = match () {
            () if has_problem => theme::PROBLEM,
            () if is_chosen => theme::BRIGHT,
            () => theme::TEXT,
        };
        let icon = Rect::from_center_size(pos2(rect.min.x + 26.0, rect.center().y), vec2(14.0, 14.0));
        let picture = if has_problem { icons::WARNING } else { icon_of(&entry.data) };
        icons::paint(ui.painter(), icon, picture, if is_chosen { theme::ACCENT } else { color.gamma_multiply(0.75) });

        let left = rect.min.x + 39.0;
        if let Some((_, name)) = self.renames.as_mut().filter(|(renamed, _)| *renamed == id) {
            let field = Rect::from_min_max(pos2(left - 3.0, rect.min.y + 1.0), rect.max - vec2(4.0, 1.0));
            let edit = TextEdit::singleline(name).margin(vec2(3.0, 1.0)).id(ui.make_persistent_id("rename"));
            let edit = ui.put(field, edit);
            if edit.lost_focus() {
                let name = name.trim().to_owned();
                self.renames = None;
                if !ui.input(|input| input.key_pressed(Key::Escape)) && name != label {
                    work.rename(id, &name);
                    work.document.pause();
                }
            } else {
                edit.request_focus();
            }
            return;
        }
        // The class stands on the right, as long as there is room for it.
        let small = FontId::proportional(theme::SMALL);
        let class = short_class(&entry.data.class);
        let class = ui.painter().layout_no_wrap(class.to_owned(), small, theme::WEAK.gamma_multiply(0.8));
        let name = ui.painter().layout_no_wrap(label.to_owned(), FontId::proportional(theme::USUAL), color);
        let right = rect.max.x - 8.0 - class.size().x;
        let has_room = left + name.size().x + 14.0 < right && !entry.data.name.is_empty();
        let end = if has_room { right - 8.0 } else { rect.max.x - 4.0 };
        let painter = ui.painter().with_clip_rect(rect.with_max_x(end).intersect(ui.clip_rect()));
        painter.galley(pos2(left, rect.center().y - name.size().y * 0.5), name, color);
        if has_room {
            ui.painter().galley(pos2(right, rect.center().y - class.size().y * 0.5), class, theme::WEAK);
        }
        self.click(ui, &response, id, rows, work);
        let response =
            if has_problem { response.on_hover_text(work.stage.problems_of(id).join("\n")) } else { response };
        response.context_menu(|ui| menu(ui, id, work));
    }

    fn click(&mut self, ui: &Ui, response: &egui::Response, id: EntryId, rows: &[Row], work: &mut Work) {
        let modifiers = ui.input(|input| input.modifiers);
        if response.clicked() && modifiers.shift {
            let ids = rows.iter().filter_map(|row| match row {
                Row::Entry { id, .. } => Some(*id),
                Row::Group { .. } => None,
            });
            let ids: Vec<_> = ids.collect();
            let place = |id| ids.iter().position(|other| *other == id);
            let from = self.anchor.and_then(place).unwrap_or(0);
            let to = place(id).unwrap_or(from);
            let between = &ids[from.min(to)..=from.max(to)];
            let again: HashSet<_> = between.iter().collect();
            work.chosen.retain(|id| !again.contains(id));
            work.chosen.extend(between);
        } else if response.clicked() {
            self.anchor = Some(id);
            work.choose(Some(id), modifiers.command);
        } else if response.secondary_clicked() && !work.is_chosen(id) {
            work.choose(Some(id), false);
        }
        if response.double_clicked() {
            work.order(Order::Focus);
        }
        // The list knows already what was chosen in it.
        self.seen = work.lead().filter(|_| response.clicked()).or(self.seen);
    }
}

/// What can be done with everything that is chosen.
pub fn menu(ui: &mut Ui, id: EntryId, work: &mut Work) {
    let Some(entry) = work.document.get(id).cloned() else { return };
    if menu_item(ui, "Show", "F", true) {
        work.order(Order::Focus);
    }
    if entry.data.is_level() && menu_item(ui, "Open this level", "", true) {
        work.order(Order::Open(entry.data.class.clone()));
    }
    if entry.data.class.ends_with(".rhai") && menu_item(ui, "Read the script", "", true) {
        work.order(Order::Read(entry.data.class.clone()));
    }
    ui.separator();
    if menu_item(ui, "Rename", "F2", work.chosen.len() == 1) {
        work.order(Order::Rename(id));
    }
    if menu_item(ui, "Duplicate", "Ctrl+D", true) {
        work.duplicate();
        work.document.pause();
    }
    if menu_item(ui, "Copy", "Ctrl+C", true) {
        work.order(Order::Copy);
    }
    if menu_item(ui, "Cut", "Ctrl+X", true) {
        work.order(Order::Cut);
    }
    ui.separator();
    if menu_item(ui, "Drop to the ground", "End", true) {
        work.drop_down();
    }
    if menu_item(ui, "Delete", "Del", true) {
        work.delete();
    }
}
