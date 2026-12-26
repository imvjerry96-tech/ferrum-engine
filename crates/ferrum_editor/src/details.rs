//! Everything that can be set about what is chosen.

use std::collections::{BTreeMap, HashSet};

use egui::{
    Align, Color32, ComboBox, CornerRadius, DragValue, FontId, Layout, Popup, PopupCloseBehavior, Rect, Response,
    RichText, ScrollArea, Sense, Stroke, TextEdit, Ui, WidgetInfo, accesskit::Role,
    color_picker::color_edit_button_rgb, pos2, vec2,
};
use ferrum_engine::{ActorEntry, Property, Value, Vec3};

use crate::{
    content::{Item, Kind},
    document::EntryId,
    gizmo::COLORS,
    icons,
    overlay::icon_of,
    stage::Field,
    texts::tr,
    theme,
    thumbnails::Thumbnails,
    widgets::{IconButton, SMALL_BUTTON, empty, matches, search},
    work::{Order, Work},
};

/// How many of many things are asked whether they agree.
const MOST_ASKED: usize = 40;
const ROW: f32 = 24.0;

#[derive(Default)]
pub struct Details {
    words: String,
    closed: HashSet<String>,
    /// Typed for the name, until it is finished.
    name: Option<(EntryId, String)>,
}

/// What somebody has changed about a value.
enum Change {
    Whole(Value),
    /// One of three numbers. The others stay as they are, which matters when
    /// several things are changed at once.
    Axis(usize, f32),
}

impl Change {
    fn apply(&self, old: &Value) -> Value {
        match (self, old) {
            (Self::Whole(value), _) => value.clone(),
            (Self::Axis(axis, number), Value::Vector(old)) => {
                let mut new = *old;
                new[*axis] = *number;
                Value::Vector(new)
            }
            (Self::Axis(..), _) => old.clone(),
        }
    }
}

impl Details {
    pub fn show(&mut self, ui: &mut Ui, work: &mut Work, pictures: &mut Thumbnails) {
        let Some(lead) = work.lead().and_then(|id| work.document.get(id)).cloned() else {
            return empty(ui, tr("Nothing is chosen"));
        };
        self.head(ui, lead.id, &lead.data, work);
        let problems = work.stage.problems_of(lead.id).join("\n");
        if !problems.is_empty() {
            let frame = egui::Frame::new().fill(theme::PROBLEM.gamma_multiply(0.14)).corner_radius(5).inner_margin(8);
            frame.show(ui, |ui| ui.label(RichText::new(problems).color(theme::PROBLEM)));
        }
        search(ui, "find properties", &mut self.words, ui.available_width());
        ui.add_space(2.0);
        ScrollArea::vertical().auto_shrink(false).id_salt(lead.id).show(ui, |ui| {
            // Leaves the bar for scrolling alone.
            ui.set_max_width(ui.available_width() - 4.0);
            self.place(ui, &lead.data, work);
            let fields = work.stage.fields(lead.id);
            if fields.is_empty() {
                self.raw(ui, lead.id, &lead.data, work);
            } else {
                self.fields(ui, lead.id, &fields, work, pictures);
            }
            ui.add_space(12.0);
        });
    }

    fn head(&mut self, ui: &mut Ui, id: EntryId, data: &ActorEntry, work: &mut Work) {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
            ui.painter().rect_filled(rect, 6.0, theme::RAISED);
            icons::paint(ui.painter(), rect.shrink(6.0), icon_of(data), theme::ACCENT);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                if work.chosen.len() > 1 {
                    ui.label(RichText::new(format!("{} {}", work.chosen.len(), tr("chosen"))).font(theme::bold(14.0)));
                } else {
                    let mut name = match &self.name {
                        Some((typed, name)) if *typed == id => name.clone(),
                        _ => data.name.clone(),
                    };
                    let hint = RichText::new(work.label(id)).color(theme::WEAK);
                    let edit = TextEdit::singleline(&mut name).font(theme::bold(14.0)).hint_text(hint);
                    let edit = ui.add(edit.desired_width(f32::INFINITY).margin(vec2(5.0, 2.0)));
                    edit.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, tr("Name")));
                    if edit.has_focus() {
                        self.name = Some((id, name));
                    } else if edit.lost_focus() {
                        self.name = None;
                        let name = name.trim().to_owned();
                        if name != data.name && !ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                            work.rename(id, &name);
                        }
                    }
                }
                let shown = ui.add(egui::Label::new(RichText::new(&data.class).small().color(theme::WEAK)).truncate());
                if let Some(class) =
                    work.stage.actors_of(id).first().and_then(|actor| work.stage.world.class_of(*actor))
                    && !data.is_level()
                {
                    shown.on_hover_text(plain(class_doc(class.doc)));
                }
            });
        });
        ui.add_space(4.0);
    }

    /// A heading that opens and closes. Whether what is below should be shown.
    fn section(&mut self, ui: &mut Ui, title: &str, is_closed_at_first: bool) -> bool {
        // Remembers what is not as it is at first.
        let is_open = self.closed.contains(title) == is_closed_at_first;
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 25.0), Sense::click());
        response.widget_info(|| WidgetInfo::selected(Role::TreeItem, true, is_open, title));
        let fill = if response.hovered() { theme::HOVERED } else { theme::RAISED };
        ui.painter().rect_filled(rect, CornerRadius::same(4), fill);
        let arrow = Rect::from_center_size(pos2(rect.min.x + 12.0, rect.center().y), vec2(10.0, 10.0));
        icons::paint(ui.painter(), arrow, if is_open { icons::DOWN } else { icons::RIGHT }, theme::WEAK);
        let place = pos2(rect.min.x + 23.0, rect.center().y);
        ui.painter().text(place, egui::Align2::LEFT_CENTER, title, theme::bold(12.0), theme::TEXT);
        if response.clicked() && !self.closed.remove(title) {
            self.closed.insert(title.to_owned());
        }
        is_open
    }

    fn place(&mut self, ui: &mut Ui, lead: &ActorEntry, work: &mut Work) {
        let names = ["Place", "Location", "Rotation", "Scale", "On the ground", "Reach"];
        if !matches(&names.map(|name| format!("{name} {}", tr(name))).join(" "), &self.words)
            || !self.section(ui, tr("Place"), false)
        {
            return;
        }
        let steps =
            [("Location", 1.0, ["X", "Y", "Z"]), ("Rotation", 0.5, ["P", "Y", "R"]), ("Scale", 0.01, ["X", "Y", "Z"])];
        let read =
            |entry: &ActorEntry, which: usize| -> Vec3 { [entry.location, entry.rotation, entry.scale][which].into() };
        for (which, (label, speed, axes)) in steps.into_iter().enumerate() {
            let values: Vec<_> = self.all(work).iter().map(|entry| read(entry, which)).collect();
            let now = read(lead, which);
            let usual = if which == 2 { Vec3::ONE } else { Vec3::ZERO };
            let help =
                ["Where it is, in centimetres", "Pitch, yaw and roll in degrees", "How big it is along its own axes"]
                    [which];
            let mut change = None;
            let reset = row(ui, tr(label), tr(help), now != usual, |ui| {
                change =
                    vector(ui, now, |axis| values.iter().any(|value| value[axis] != now[axis]), axes, COLORS, speed);
            });
            if reset {
                work.document.change("Reset", &work.chosen, |_, entry| match which {
                    0 => entry.location = usual.into(),
                    1 => entry.rotation = usual.into(),
                    _ => entry.scale = usual.into(),
                });
            } else if let Some((axis, number)) = change {
                work.document.change(["Move", "Turn", "Scale"][which], &work.chosen, |_, entry| {
                    let mut value = read(entry, which);
                    value[axis] = number;
                    match which {
                        0 => entry.location = value.into(),
                        1 => entry.rotation = value.into(),
                        _ => entry.scale = value.into(),
                    }
                });
            }
        }
        let help = tr("Measures its height from the landscape below, and follows it");
        row(ui, tr("On the ground"), help, false, |ui| {
            let mut is_on = lead.on_ground;
            if ui.checkbox(&mut is_on, "").accessible_name(row_label(ui)).changed() {
                let stage = &work.stage;
                // It should not jump when the way of measuring changes.
                work.document.change("On the ground", &work.chosen, |_, entry| {
                    let height = stage.place_of(entry).translation.z;
                    entry.on_ground = is_on;
                    entry.location.2 += height - stage.place_of(entry).translation.z;
                });
            }
        });
        if work.document.settings().streaming.is_some() {
            let help = tr("How close the player has to be for it to be there");
            let reset = row(ui, tr("Reach"), help, lead.reach.is_some(), |ui| {
                let mut reach = lead.reach.unwrap_or(0.0);
                let shown = if lead.reach.is_some() { "" } else { tr("as usual") };
                let field = DragValue::new(&mut reach).speed(100.0).range(0.0..=f32::INFINITY);
                let field = if shown.is_empty() {
                    field.suffix(" cm")
                } else {
                    field.custom_formatter(|_, _| shown.to_owned())
                };
                if ui.add(field).changed() {
                    work.document.change("Reach", &work.chosen, |_, entry| entry.reach = Some(reach));
                }
            });
            if reset {
                work.document.change("Reset", &work.chosen, |_, entry| entry.reach = None);
            }
        }
        ui.add_space(4.0);
    }

    /// The entries that are chosen, or some of them if there are many.
    fn all<'a>(&self, work: &'a Work) -> Vec<&'a ActorEntry> {
        work.chosen.iter().rev().take(MOST_ASKED).filter_map(|id| Some(&work.document.get(*id)?.data)).collect()
    }

    fn fields(&mut self, ui: &mut Ui, lead: EntryId, fields: &[Field], work: &mut Work, pictures: &mut Thumbnails) {
        // Sections in the order in which they first appear.
        let has_parts = fields.iter().map(Field::owner).collect::<HashSet<_>>().len() > 1;
        let mut sections: Vec<(String, Vec<&Field>)> = Vec::new();
        let mut numbers = BTreeMap::new();
        for field in fields {
            let (actor, part) = field.owner();
            let title = match (actor, part, field.property.category) {
                ("", _, category) if !has_parts => category.to_owned(),
                ("", "", category) => category.to_owned(),
                ("", part, category) if part == category => part.to_owned(),
                ("", part, category) => format!("{part}  ·  {category}"),
                (actor, "", _) => actor.to_owned(),
                (actor, part, _) => format!("{actor}  ·  {part}"),
            };
            if !matches(&format!("{title} {}", field.property.name), &self.words) {
                continue;
            }
            let number = *numbers.entry(title.clone()).or_insert_with(|| {
                sections.push((title, Vec::new()));
                sections.len() - 1
            });
            sections[number].1.push(field);
        }
        let others: Vec<_> = work.chosen.iter().rev().filter(|id| **id != lead).take(MOST_ASKED).copied().collect();
        let others: Vec<_> = others.into_iter().map(|id| (id, work.stage.fields(id))).collect();
        // Levels have so much inside that it would be hard to find anything.
        let is_big = sections.len() > 12 && self.words.is_empty();
        for (title, fields) in &sections {
            if !self.section(ui, title, is_big) {
                continue;
            }
            for field in fields {
                self.field(ui, lead, field, &others, work, pictures);
            }
            ui.add_space(4.0);
        }
    }

    fn field(
        &self,
        ui: &mut Ui,
        lead: EntryId,
        field: &Field,
        others: &[(EntryId, Vec<Field>)],
        work: &mut Work,
        pictures: &mut Thumbnails,
    ) {
        let name = field.name();
        let Some(value) = work.stage.value(field) else { return };
        let same = |fields: &[Field]| fields.iter().find(|other| other.name() == name).cloned();
        let same: Vec<_> = others.iter().filter_map(|(_, fields)| work.stage.value(&same(fields)?)).collect();
        // What only some of them have cannot be set for all.
        if same.len() < others.len() {
            return;
        }
        let entry = work.document.get(lead).map(|entry| entry.data.properties.contains_key(&name));
        let is_set = entry.unwrap_or(false);
        let mut change = None;
        let reset = row(ui, &readable(field.property.name), &help(field.property), is_set, |ui| {
            ui.push_id(&name, |ui| {
                change = edit(ui, field.property, &value, &same, work, pictures);
            });
        });
        let chosen = work.chosen.clone();
        if reset {
            work.document.change("Reset", &chosen, |_, entry| drop(entry.properties.remove(&name)));
        } else if let Some(change) = change {
            let usual: BTreeMap<EntryId, Option<Value>> = chosen
                .iter()
                .map(|id| {
                    let class = work.document.get(*id).map(|entry| entry.data.class.clone()).unwrap_or_default();
                    // Nobody knows what is usual inside of other levels.
                    let is_level = class.ends_with(".ron");
                    (*id, if is_level { None } else { work.stage.usual(&class).get(&name).cloned() })
                })
                .collect();
            let stage = &work.stage;
            let now = |id| {
                let fields = stage.fields(id);
                stage.value(fields.iter().find(|other| other.name() == name)?)
            };
            let values: BTreeMap<_, _> = chosen.iter().filter_map(|id| Some((*id, change.apply(&now(*id)?)))).collect();
            work.document.change("Edit", &chosen, |id, entry| {
                let Some(new) = values.get(&id) else { return };
                // What is as usual does not need to be written down.
                if usual.get(&id).is_some_and(|usual| usual.as_ref() == Some(new)) {
                    entry.properties.remove(&name);
                } else {
                    entry.properties.insert(name.clone(), new.clone());
                }
            });
        }
    }

    /// The properties as they are written, for entries that nobody understands.
    fn raw(&mut self, ui: &mut Ui, id: EntryId, data: &ActorEntry, work: &mut Work) {
        if data.properties.is_empty() || !self.section(ui, tr("As written in the file"), false) {
            return;
        }
        for (name, value) in &data.properties {
            let reset = row(ui, name, "", true, |ui| {
                ui.label(RichText::new(crate::document::written(value)).color(theme::WEAK));
            });
            if reset {
                work.document.change("Reset", &[id], |_, entry| drop(entry.properties.remove(name)));
            }
        }
    }
}

/// Where the label of the row that is being drawn is kept, so that all fields
/// in it have a name for tests and screen readers.
const ROW_LABEL: &str = "label of the row";

fn row_label(ui: &Ui) -> String {
    ui.data(|data| data.get_temp(egui::Id::unique(ROW_LABEL))).unwrap_or_default()
}

/// A name on the left, something to change it by on the right, and an arrow
/// that brings the usual value back. Returns whether that was clicked.
pub fn row(ui: &mut Ui, label: &str, help: &str, can_reset: bool, content: impl FnOnce(&mut Ui)) -> bool {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, ROW), Sense::hover());
    let split = rect.min.x + (width * 0.36).clamp(92.0, 190.0);
    let name = Rect::from_min_max(pos2(rect.min.x + 10.0, rect.min.y), pos2(split, rect.max.y));
    let color = if can_reset { theme::BRIGHT } else { theme::TEXT.gamma_multiply(0.85) };
    let mut text = ui.painter().layout_no_wrap(label.to_owned(), FontId::proportional(theme::USUAL), color);
    if text.size().x > name.width() {
        let mut job =
            egui::text::LayoutJob::simple_singleline(label.to_owned(), FontId::proportional(theme::USUAL), color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(name.width() - 2.0);
        text = ui.painter().layout_job(job);
    }
    ui.painter().galley(pos2(name.min.x, name.center().y - text.size().y * 0.5), text, color);
    let hover = ui.interact(name, ui.scope_id().with((label, "help")), Sense::hover());
    if !help.is_empty() {
        hover.on_hover_text(help);
    }
    let field = Rect::from_min_max(pos2(split + 4.0, rect.min.y), pos2(rect.max.x - 20.0, rect.max.y));
    let layout = Layout::left_to_right(Align::Center);
    let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(field).layout(layout).id_salt(label));
    inside.set_clip_rect(ui.clip_rect().intersect(field.expand(2.0)));
    inside.ctx().data_mut(|data| data.insert_temp(egui::Id::unique(ROW_LABEL), label.to_owned()));
    content(&mut inside);
    if !can_reset {
        return false;
    }
    let arrow = Rect::from_center_size(pos2(rect.max.x - 9.0, rect.center().y), vec2(16.0, 16.0));
    let response = ui.interact(arrow, ui.scope_id().with((label, "reset")), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{} {label}", tr("Reset"))));
    let color = if response.hovered() { theme::BRIGHT } else { theme::WEAK };
    icons::paint(ui.painter(), arrow.shrink(1.5), icons::RESET, color);
    response.on_hover_text(tr("Back to the usual value")).clicked()
}

/// Three numbers side by side. Returns which one was changed to what.
fn vector(
    ui: &mut Ui,
    now: Vec3,
    differs: impl Fn(usize) -> bool,
    names: [&str; 3],
    colors: [Color32; 3],
    speed: f32,
) -> Option<(usize, f32)> {
    let label = row_label(ui);
    let gap = 4.0;
    let width = (ui.available_width() - 2.0 * gap) / 3.0;
    ui.spacing_mut().item_spacing.x = gap;
    let mut change = None;
    for axis in 0..3 {
        let mut value = now[axis];
        let field = number(&mut value, speed, differs(axis));
        let response = ui.add_sized(vec2(width, ROW - 3.0), field);
        let response = response.accessible_name(format!("{label} {}", names[axis]));
        // A strip in the colour of the axis, as on the handles in the view.
        let strip = Rect::from_min_size(response.rect.min + vec2(0.0, 2.0), vec2(2.5, response.rect.height() - 4.0));
        ui.painter().rect_filled(strip, 1.0, colors[axis]);
        if response.changed() {
            change = Some((axis, value));
        }
    }
    change
}

/// A field for a number, which can be typed or pulled at.
fn number(value: &mut f32, speed: f32, is_mixed: bool) -> DragValue<'_> {
    let field = DragValue::new(value).speed(speed).max_decimals(3).update_while_editing(false);
    if is_mixed { field.custom_formatter(|_, _| "—".to_owned()) } else { field }
}

fn edit(
    ui: &mut Ui,
    property: &Property,
    value: &Value,
    others: &[Value],
    work: &mut Work,
    pictures: &mut Thumbnails,
) -> Option<Change> {
    let is_mixed = others.iter().any(|other| other != value);
    let whole = |value| Some(Change::Whole(value));
    match value {
        Value::Bool(now) => {
            let mut now = *now;
            let mark = if is_mixed { "—" } else { "" };
            let response = ui.checkbox(&mut now, mark).accessible_name(row_label(ui));
            response.changed().then_some(Change::Whole(Value::Bool(now)))
        }
        Value::Int(now) => {
            let mut now = *now;
            let range =
                property.min.map_or(i64::MIN, |min| min as i64)..=property.max.map_or(i64::MAX, |max| max as i64);
            let field = DragValue::new(&mut now).range(range).speed(0.1).update_while_editing(false);
            let response =
                ui.add_sized(vec2(ui.available_width().min(110.0), ROW - 3.0), field).accessible_name(row_label(ui));
            response.changed().then_some(Change::Whole(Value::Int(now)))
        }
        Value::Float(now) => {
            let mut new = *now as f32;
            let (min, max) = (property.min.unwrap_or(f64::MIN) as f32, property.max.unwrap_or(f64::MAX) as f32);
            let is_bounded = property.min.is_some() && property.max.is_some();
            // Large values move faster.
            let speed = if is_bounded { (max - min) / 300.0 } else { (new.abs() * 0.01).max(0.01) };
            let field = number(&mut new, speed, is_mixed).range(min..=max);
            let width = ui.available_width().min(if is_bounded { 160.0 } else { 110.0 });
            let response = ui.add_sized(vec2(width, ROW - 3.0), field).accessible_name(row_label(ui));
            if is_bounded && !response.has_focus() {
                let part = ((*now as f32 - min) / (max - min)).clamp(0.0, 1.0);
                let rect = response.rect;
                let line = Rect::from_min_size(rect.left_bottom() - vec2(0.0, 2.5), vec2(rect.width() * part, 2.5));
                ui.painter().rect_filled(line, 1.0, theme::ACCENT.gamma_multiply(0.8));
            }
            // Numbers of 32 bits have too many digits as numbers of 64.
            response.changed().then(|| Change::Whole(Value::Float(tidy(new))))
        }
        Value::Vector(now) if property.kind == "color" => {
            let mut rgb = now.to_array();
            let response = color_edit_button_rgb(ui, &mut rgb);
            if response.changed() {
                return whole(Value::Vector(Vec3::from_array(rgb.map(|part| (part * 1e4).round() / 1e4))));
            }
            let plain = [theme::WEAK; 3];
            let differs = |axis: usize| others.iter().any(|x| matches!(x, Value::Vector(x) if x[axis] != now[axis]));
            vector(ui, *now, differs, ["R", "G", "B"], plain, 0.005).map(|(axis, value)| Change::Axis(axis, value))
        }
        Value::Vector(now) => {
            let names = if property.kind == "rotator" { ["P", "Y", "R"] } else { ["X", "Y", "Z"] };
            let differs = |axis: usize| others.iter().any(|x| matches!(x, Value::Vector(x) if x[axis] != now[axis]));
            vector(ui, *now, differs, names, COLORS, 0.5).map(|(axis, value)| Change::Axis(axis, value))
        }
        Value::Text(now) if !property.choices.is_empty() => {
            let shown = if is_mixed { "—" } else { now };
            choice_field(ui, property.choices, shown).and_then(|choice| whole(Value::Text(choice)))
        }
        Value::Text(now) if property.asset == "actor" => {
            let shown = if is_mixed { "—" } else { now };
            actor_field(ui, shown, work).and_then(|name| whole(Value::Text(name)))
        }
        Value::Text(now) if !property.asset.is_empty() => {
            let shown = if is_mixed { "—" } else { now };
            asset_field(ui, property.asset, shown, work, pictures).and_then(|name| whole(Value::Text(name)))
        }
        Value::Text(now) => text_field(ui, if is_mixed { "" } else { now }).and_then(|text| whole(Value::Text(text))),
    }
}

fn tidy(value: f32) -> f64 {
    value.to_string().parse().unwrap_or(f64::from(value))
}

/// Text that counts once the field is left.
pub fn text_field(ui: &mut Ui, now: &str) -> Option<String> {
    let id = ui.make_persistent_id("text");
    let mut text = ui.data(|data| data.get_temp::<String>(id)).unwrap_or_else(|| now.to_owned());
    let response = ui.add(TextEdit::singleline(&mut text).id(id.with("edit")).desired_width(f32::INFINITY));
    let response = response.accessible_name(row_label(ui));
    if response.has_focus() {
        ui.data_mut(|data| data.insert_temp(id, text));
        return None;
    }
    if response.lost_focus() {
        ui.data_mut(|data| data.remove::<String>(id));
        let is_given_up = ui.input(|input| input.key_pressed(egui::Key::Escape));
        return (!is_given_up && text != now).then_some(text);
    }
    None
}

/// One of a few words.
fn choice_field(ui: &mut Ui, choices: &[&str], now: &str) -> Option<String> {
    let list = ComboBox::from_id_salt("choice").selected_text(now).width(ui.available_width());
    let list = list.show_ui(ui, |ui| {
        let is_it = |choice: &&&str| ui.selectable_label(choice.eq_ignore_ascii_case(now), **choice).clicked();
        choices.iter().find(is_it).map(|choice| (*choice).to_owned())
    });
    list.response.accessible_name(row_label(ui));
    list.inner.flatten()
}

/// Another actor of the level, by its name.
fn actor_field(ui: &mut Ui, now: &str, work: &Work) -> Option<String> {
    let title = if now.is_empty() { tr("None") } else { now };
    let list = ComboBox::from_id_salt("actor").selected_text(title).width(ui.available_width());
    let list = list.close_behavior(PopupCloseBehavior::CloseOnClickOutside).height(340.0);
    let id = ui.make_persistent_id("words for an actor");
    let list = list.show_ui(ui, |ui| {
        ui.set_min_width(220.0);
        let before = ui.data(|data| data.get_temp::<String>(id));
        let is_new = before.is_none();
        let mut words = before.unwrap_or_default();
        let field = search(ui, "find actor", &mut words, 220.0);
        if is_new {
            field.request_focus();
        }
        let mut chosen = ui.selectable_label(now.is_empty(), tr("None")).clicked().then(String::new);
        let names = work.names().into_iter().filter(|name| matches(name, &words));
        for name in names.take(200) {
            if ui.selectable_label(name == now, &name).clicked() {
                chosen = Some(name);
            }
        }
        ui.data_mut(|data| data.insert_temp(id, words));
        if chosen.is_some() {
            ui.close();
        }
        chosen
    });
    if list.inner.is_none() {
        ui.data_mut(|data| data.remove::<String>(id));
    }
    list.response.accessible_name(row_label(ui));
    list.inner.flatten().filter(|name| name != now)
}

/// Something from the content of the game. It can be chosen from a list or
/// dropped onto the field.
pub fn asset_field(ui: &mut Ui, asset: &str, now: &str, work: &mut Work, pictures: &mut Thumbnails) -> Option<String> {
    let item = work.catalog.find(now).cloned();
    let can_read = item.as_ref().is_some_and(|item| item.kind.is_text());
    let mut chosen = None;
    ui.spacing_mut().item_spacing.x = 3.0;
    let buttons = usize::from(item.is_some()) + usize::from(can_read);
    let width = ui.available_width() - buttons as f32 * (SMALL_BUTTON + 3.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, ROW - 2.0), Sense::click());
    let label = row_label(ui);
    response.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, &label));
    // Something of the right kind hovers over it.
    let guest = response.dnd_hover_payload::<Item>().filter(|item| item.kind.fits(asset));
    if guest.is_some()
        && let Some(item) = response.dnd_release_payload::<Item>()
    {
        chosen = Some(item.name.clone());
    }
    let is_open = Popup::is_id_open(ui.ctx(), Popup::default_response_id(&response));
    let edge = if guest.is_some() || is_open { theme::ACCENT } else { theme::EDGE.gamma_multiply(0.6) };
    let fill = if response.hovered() || is_open { theme::HOVERED } else { theme::RAISED };
    ui.painter().rect(rect, 4.0, fill, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
    let picture = Rect::from_min_size(rect.min + vec2(2.0, 2.0), vec2(rect.height() - 4.0, rect.height() - 4.0));
    let known = item.as_ref().map(|item| (item.kind, item.title().to_owned()));
    if let Some(item) = &item {
        paint_picture(ui, picture, item, pictures);
    }
    let text = match &known {
        Some((_, title)) => title.clone(),
        None if now.is_empty() => tr("None").to_owned(),
        None => now.to_owned(),
    };
    // A file that is not there.
    let color = match () {
        () if now.is_empty() || now == "—" => theme::WEAK,
        () if known.is_none() && !now.contains('#') => theme::PROBLEM,
        () => theme::TEXT,
    };
    let clip = ui.clip_rect().intersect(rect.with_max_x(rect.max.x - 16.0));
    let place = pos2(if known.is_some() { picture.max.x + 6.0 } else { rect.min.x + 7.0 }, rect.center().y);
    ui.painter().with_clip_rect(clip).text(
        place,
        egui::Align2::LEFT_CENTER,
        text,
        FontId::proportional(theme::USUAL),
        color,
    );
    let arrow = Rect::from_center_size(pos2(rect.max.x - 10.0, rect.center().y + 1.0), vec2(9.0, 9.0));
    icons::paint(ui.painter(), arrow, icons::DOWN, theme::WEAK);
    let response = if now.is_empty() || known.is_none() { response } else { response.on_hover_text(now) };
    if let Some(name) = picker(ui, &response, asset, now, work, pictures) {
        chosen = Some(name);
    }
    if known.is_some() && IconButton::new(icons::LOCATE, "Show it in the content").small().show(ui).clicked() {
        work.order(Order::Locate(now.to_owned()));
    }
    if can_read && IconButton::new(icons::SCRIPT, "Read the file").small().show(ui).clicked() {
        work.order(Order::Read(now.to_owned()));
    }
    chosen
}

/// The list to choose from.
fn picker(
    ui: &Ui,
    response: &Response,
    asset: &str,
    now: &str,
    work: &Work,
    pictures: &mut Thumbnails,
) -> Option<String> {
    let mut chosen = None;
    let menu = Popup::menu(response).close_behavior(PopupCloseBehavior::CloseOnClickOutside).width(300.0);
    let was_open = Popup::is_id_open(ui.ctx(), Popup::default_response_id(response));
    menu.show(|ui| {
        let id = ui.make_persistent_id("words");
        let mut words =
            if was_open { ui.data(|data| data.get_temp::<String>(id)).unwrap_or_default() } else { String::new() };
        let field = search(ui, "find content", &mut words, 290.0);
        if !was_open || response.clicked() {
            field.request_focus();
        }
        let fits = |item: &&Item| item.kind.fits(asset) && matches(&item.name, &words);
        let items: Vec<_> = work.catalog.items().iter().filter(fits).collect();
        ui.data_mut(|data| data.insert_temp(id, words));
        let enters = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        if enters {
            chosen = items.first().map(|item| item.name.clone());
        }
        if asset != "mesh" && ui.selectable_label(now.is_empty(), tr("None")).clicked() {
            chosen = Some(String::new());
        }
        ui.spacing_mut().item_spacing.y = 1.0;
        ScrollArea::vertical().max_height(340.0).min_scrolled_height(340.0).show_rows(
            ui,
            36.0,
            items.len(),
            |ui, range| {
                ui.set_min_width(290.0);
                for item in &items[range] {
                    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
                    response.widget_info(|| WidgetInfo::labeled(Role::ListBoxOption, true, &item.name));
                    let fill = match () {
                        () if item.name == now => theme::CHOSEN,
                        () if response.hovered() => theme::HOVERED,
                        () => Color32::TRANSPARENT,
                    };
                    ui.painter().rect_filled(rect, 4.0, fill);
                    paint_picture(ui, Rect::from_min_size(rect.min + vec2(2.0, 2.0), vec2(32.0, 32.0)), item, pictures);
                    let left = rect.min.x + 42.0;
                    let font = FontId::proportional(theme::USUAL);
                    ui.painter().text(
                        pos2(left, rect.min.y + 11.0),
                        egui::Align2::LEFT_CENTER,
                        item.title(),
                        font,
                        theme::TEXT,
                    );
                    let font = FontId::proportional(theme::SMALL);
                    ui.painter().text(
                        pos2(left, rect.min.y + 26.0),
                        egui::Align2::LEFT_CENTER,
                        &item.name,
                        font,
                        theme::WEAK,
                    );
                    if response.clicked() {
                        chosen = Some(item.name.clone());
                    }
                }
            },
        );
        if chosen.is_some() {
            ui.close();
        }
    });
    chosen.filter(|name| name != now)
}

/// The thumbnail of something, or else an icon.
pub fn paint_picture(ui: &Ui, rect: Rect, item: &Item, pictures: &mut Thumbnails) {
    let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    match pictures.picture(item) {
        Some(id) => {
            let mut mesh = egui::epaint::RectShape::filled(rect, 3.0, Color32::WHITE);
            mesh.brush = Some(std::sync::Arc::new(egui::epaint::Brush { fill_texture_id: id, uv: whole }));
            ui.painter().add(mesh);
        }
        None => {
            ui.painter().rect_filled(rect, 3.0, theme::DEEP);
            let size = (rect.height() * 0.62).min(34.0);
            icons::paint(
                ui.painter(),
                Rect::from_center_size(rect.center(), vec2(size, size)),
                item.icon(),
                color_of(item.kind),
            );
        }
    }
}

/// Kinds of content are easier to tell apart by colour.
pub fn color_of(kind: Kind) -> Color32 {
    let [r, g, b] = match kind {
        Kind::Level => [236, 160, 84],
        Kind::Model | Kind::Shape => [110, 170, 235],
        Kind::Script | Kind::Class => [150, 200, 120],
        Kind::Effect => [240, 130, 90],
        Kind::Sound | Kind::Music => [240, 200, 90],
        Kind::Material => [120, 200, 150],
        Kind::Terrain => [160, 190, 110],
        Kind::Motion | Kind::Pose => [200, 140, 230],
        Kind::Widget => [100, 200, 220],
        Kind::Painting | Kind::Picture => [230, 120, 150],
        Kind::Font | Kind::Text => [160, 166, 178],
    };
    Color32::from_rgb(r, g, b)
}

/// `cast_shadow` becomes `Cast shadow`.
pub fn readable(name: &str) -> String {
    let text = name.replace('_', " ");
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

fn help(property: &Property) -> String {
    let range = match (property.min, property.max) {
        (Some(min), Some(max)) => format!("\n{} {min} … {max}", tr("From")),
        (Some(min), None) => format!("\n{} {min}", tr("At least")),
        (None, Some(max)) => format!("\n{} {max}", tr("At most")),
        (None, None) => String::new(),
    };
    format!("{}{range}\n{}", plain(property.doc), property.name).trim().to_owned()
}

fn class_doc(doc: &str) -> &str {
    doc.split("\n\n").next().unwrap_or_default()
}

/// Without the marks of the code's documentation.
fn plain(doc: &str) -> String {
    doc.replace("[`", "").replace("`]", "").replace('`', "")
}
