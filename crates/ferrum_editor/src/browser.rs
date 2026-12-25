//! Everything the game is made of, to look through and to drag into the level.

use egui::{
    Color32, CursorIcon, DragAndDrop, FontId, Rect, Response, ScrollArea, Sense, Stroke, StrokeKind, Ui, WidgetInfo,
    accesskit::Role,
    pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};

use ferrum_engine::{ActorEntry, Value};

use crate::{
    content::{Item, Kind},
    details::{color_of, paint_picture},
    icons,
    texts::tr,
    theme,
    thumbnails::Thumbnails,
    widgets::{empty, matches, menu_item, search},
    work::{Order, Work},
};

const TILE: egui::Vec2 = vec2(92.0, 122.0);
/// The folder of what has no file.
const BUILT_IN: &str = "engine";

#[derive(Default)]
pub struct Browser {
    words: String,
    /// The folder that is open, or everything.
    folder: String,
    chosen: Option<Item>,
    /// To be brought into sight.
    target: bool,
}

impl Browser {
    /// Shows where something is.
    pub fn locate(&mut self, item: &Item) {
        self.words.clear();
        self.folder = folder_of(item).to_owned();
        self.chosen = Some(item.clone());
        self.target = true;
    }

    pub fn show(&mut self, ui: &mut Ui, work: &mut Work, pictures: &mut Thumbnails) {
        egui::Panel::left("folders").resizable(true).default_size(150.0).size_range(100.0..=320.0).show(ui, |ui| {
            self.folders(ui, work);
        });
        let frame = egui::Frame::new().inner_margin(egui::Margin { left: 8, right: 2, top: 2, bottom: 0 });
        egui::CentralPanel::default_margins().frame(frame).show(ui, |ui| {
            ui.horizontal(|ui| {
                search(ui, "find content", &mut self.words, 230.0);
                let path = match (&self.words[..], &self.folder[..]) {
                    ("", "") => tr("Everything").to_owned(),
                    ("", folder) => folder.to_owned(),
                    _ => tr("Found everywhere").to_owned(),
                };
                ui.label(egui::RichText::new(path).color(theme::WEAK));
                if let Some(item) = &self.chosen {
                    ui.label(egui::RichText::new(&item.name).color(theme::TEXT));
                }
            });
            ui.add_space(2.0);
            self.tiles(ui, work, pictures);
        });
    }

    fn folders(&mut self, ui: &mut Ui, work: &Work) {
        let mut folders: Vec<&str> = work.catalog.items().iter().map(folder_of).collect();
        folders.sort_unstable();
        folders.dedup();
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical().auto_shrink(false).id_salt("folders").show(ui, |ui| {
            let files = folders.iter().copied().filter(|folder| !matches!(*folder, "" | BUILT_IN));
            for folder in ["", BUILT_IN].into_iter().chain(files) {
                let depth = folder.matches('/').count();
                let title = match folder {
                    "" => tr("Everything"),
                    BUILT_IN => tr("Built in"),
                    _ => folder.rsplit('/').next().unwrap_or(folder),
                };
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 23.0), Sense::click());
                let is_open = self.folder == folder && self.words.is_empty();
                response.widget_info(|| WidgetInfo::selected(Role::TreeItem, true, is_open, title));
                let fill = match () {
                    () if is_open => theme::CHOSEN,
                    () if response.hovered() => theme::RAISED,
                    () => Color32::TRANSPARENT,
                };
                ui.painter().rect_filled(rect.shrink2(vec2(1.0, 0.5)), 4.0, fill);
                let left = rect.min.x + 8.0 + depth as f32 * 12.0;
                let icon = Rect::from_min_size(pos2(left, rect.center().y - 7.0), vec2(14.0, 14.0));
                let color = if is_open { theme::ACCENT } else { theme::WEAK };
                icons::paint(ui.painter(), icon, if folder.is_empty() { icons::LAYERS } else { icons::FOLDER }, color);
                let color = if is_open { theme::BRIGHT } else { theme::TEXT };
                let font = FontId::proportional(theme::USUAL);
                let place = pos2(left + 20.0, rect.center().y);
                ui.painter().with_clip_rect(rect).text(place, egui::Align2::LEFT_CENTER, title, font, color);
                if response.clicked() {
                    folder.clone_into(&mut self.folder);
                    self.words.clear();
                }
            }
        });
    }

    fn tiles(&mut self, ui: &mut Ui, work: &mut Work, pictures: &mut Thumbnails) {
        let is_there = |item: &&Item| {
            if self.words.trim().is_empty() {
                let folder = folder_of(item);
                let rest = folder.strip_prefix(self.folder.as_str());
                rest.is_some_and(|rest| self.folder.is_empty() || rest.is_empty() || rest.starts_with('/'))
            } else {
                matches(&format!("{} {}", item.name, tr(item.kind.title())), &self.words)
            }
        };
        let mut items: Vec<Item> = work.catalog.items().iter().filter(is_there).cloned().collect();
        // What can be put into a level comes first.
        items.sort_by_key(|item| item.kind);
        if items.is_empty() {
            return empty(ui, tr("Nothing found"));
        }
        let gap = 6.0;
        let columns = ((ui.available_width() - 10.0) / (TILE.x + gap)).floor().max(1.0) as usize;
        ui.spacing_mut().item_spacing = vec2(gap, gap);
        let mut area = ScrollArea::vertical().auto_shrink(false).id_salt("tiles");
        if std::mem::take(&mut self.target)
            && let Some(place) = items.iter().position(|item| Some(item) == self.chosen.as_ref())
        {
            area = area.vertical_scroll_offset((place / columns) as f32 * (TILE.y + gap));
        }
        area.show_rows(ui, TILE.y, items.len().div_ceil(columns), |ui, range| {
            for row in range {
                ui.horizontal(|ui| {
                    for item in items.iter().skip(row * columns).take(columns) {
                        self.tile(ui, item, work, pictures);
                    }
                });
            }
        });
    }

    fn tile(&mut self, ui: &mut Ui, item: &Item, work: &mut Work, pictures: &mut Thumbnails) {
        let (rect, response) = ui.allocate_exact_size(TILE, Sense::click_and_drag());
        let is_chosen = self.chosen.as_ref() == Some(item);
        response.widget_info(|| WidgetInfo::selected(Role::ListItem, true, is_chosen, &item.name));
        let (fill, edge) = match () {
            () if is_chosen => (theme::CHOSEN, theme::ACCENT),
            () if response.hovered() => (theme::HOVERED, theme::EDGE),
            () => (theme::RAISED, Color32::TRANSPARENT),
        };
        ui.painter().rect(rect, 6.0, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
        let picture = Rect::from_min_size(rect.min + vec2(4.0, 4.0), vec2(TILE.x - 8.0, TILE.x - 8.0));
        paint_picture(ui, picture, item, pictures);
        let strip = Rect::from_min_size(picture.left_bottom() - vec2(0.0, 2.0), vec2(picture.width(), 2.0));
        ui.painter().rect_filled(strip, 0.0, color_of(item.kind).gamma_multiply(0.85));
        // Two lines are enough for most names.
        let mut job =
            LayoutJob::simple(item.title().to_owned(), FontId::proportional(theme::SMALL), theme::TEXT, TILE.x - 10.0);
        job.wrap = TextWrapping { max_width: TILE.x - 10.0, max_rows: 2, break_anywhere: true, ..Default::default() };
        job.halign = egui::Align::Center;
        let text = ui.painter().layout_job(job);
        ui.painter().galley(pos2(rect.center().x, picture.max.y + 4.0), text, theme::TEXT);

        self.act(ui, &response, item, work);
    }

    fn act(&mut self, ui: &Ui, response: &Response, item: &Item, work: &mut Work) {
        let can_be_placed =
            !matches!(item.kind, Kind::Painting | Kind::Picture | Kind::Font | Kind::Text | Kind::Material);
        if can_be_placed || item.kind == Kind::Material {
            response.dnd_set_drag_payload(item.clone());
        }
        if response.clicked() || response.secondary_clicked() || response.drag_started() {
            self.chosen = Some(item.clone());
        }
        if response.double_clicked() {
            match item.kind {
                Kind::Level => work.order(Order::Open(item.name.clone())),
                Kind::Sound | Kind::Music => work.order(Order::Listen(item.name.clone())),
                Kind::Picture | Kind::Font => work.order(Order::OpenOutside(item.name.clone())),
                Kind::Shape | Kind::Class => work.wishes.push(item.clone()),
                _ => work.order(Order::Read(item.name.clone())),
            }
        }
        response.context_menu(|ui| {
            if menu_item(ui, "Put into the view", "", can_be_placed) {
                work.wishes.push(item.clone());
            }
            if item.kind == Kind::Level && menu_item(ui, "Open this level", "", true) {
                work.order(Order::Open(item.name.clone()));
            }
            if item.kind.fits("sound") && menu_item(ui, "Listen", "", true) {
                work.order(Order::Listen(item.name.clone()));
            }
            let is_file = !matches!(item.kind, Kind::Shape | Kind::Class);
            if menu_item(ui, "Read the file", "", item.kind.is_text()) {
                work.order(Order::Read(item.name.clone()));
            }
            if menu_item(ui, "Open in another program", "", is_file) {
                work.order(Order::OpenOutside(item.name.clone()));
            }
            ui.separator();
            if menu_item(ui, "Copy the path", "", true) {
                ui.copy_text(item.name.clone());
            }
            let users = || {
                let names = work.document.entries().iter().filter(|entry| uses(&entry.data, &item.name));
                names.map(|entry| entry.id).collect::<Vec<_>>()
            };
            if menu_item(ui, "Choose what uses it", "", true) {
                work.chosen = users();
            }
        });
        let hint = if item.name.contains('/') { item.name.clone() } else { tr(item.kind.title()).to_owned() };
        response.clone().on_hover_text(format!("{hint}\n{}", tr(item.kind.title())));
        // What is dragged follows the pointer until it is over the level.
        if response.dragged() && DragAndDrop::has_payload_of_type::<Item>(ui.ctx()) {
            ui.set_cursor_icon(CursorIcon::Grabbing);
        }
    }
}

fn uses(data: &ActorEntry, name: &str) -> bool {
    data.class == name || data.properties.values().any(|value| matches!(value, Value::Text(text) if text == name))
}

fn folder_of(item: &Item) -> &str {
    match item.kind {
        Kind::Shape | Kind::Class => BUILT_IN,
        _ => item.name.rsplit_once('/').map_or("", |(folder, _)| folder),
    }
}

/// A picture of what is dragged, beside the pointer.
pub fn paint_dragged(ui: &mut Ui, over_view: bool, pictures: &mut Thumbnails) {
    let Some(item) = DragAndDrop::payload::<Item>(ui.ctx()) else { return };
    let Some(at) = ui.input(|input| input.pointer.latest_pos()) else { return };
    if over_view && item.kind != Kind::Material {
        return;
    }
    let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("dragged"));
    ui.scope_builder(egui::UiBuilder::new().layer_id(layer), |ui| {
        ui.set_clip_rect(ui.ctx().content_rect());
        let rect = Rect::from_min_size(at + vec2(12.0, 8.0), vec2(56.0, 56.0));
        ui.painter().rect_filled(rect.expand(2.0), 6.0, theme::ACCENT);
        paint_picture(ui, rect, &item, pictures);
    });
}
