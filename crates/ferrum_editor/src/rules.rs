//! What holds for the level as a whole.

use egui::{DragValue, RichText, ScrollArea, Ui};
use ferrum_engine::{GameMode, Streaming};

use crate::{
    details::{asset_field, row, text_field},
    texts::tr,
    theme,
    thumbnails::Thumbnails,
    work::Work,
};

pub fn show(ui: &mut Ui, work: &mut Work, pictures: &mut Thumbnails) {
    let mut level = work.document.settings();
    let usual = GameMode::default();
    let mut is_changed = false;
    let mut set = |is_new: bool| is_changed |= is_new;
    ScrollArea::vertical().auto_shrink(false).id_salt("rules").show(ui, |ui| {
        ui.set_max_width(ui.available_width() - 4.0);
        let help = tr("What players may get to see");
        row(ui, tr("Name"), help, false, |ui| {
            let new = text_field(ui, &level.name);
            set(new.is_some());
            level.name = new.unwrap_or_else(|| level.name.clone());
        });
        title(ui, tr("Rules of the game"));
        let mode = &mut level.game_mode;
        for (label, help, asset, value) in [
            ("Player", "What the player is, put where the PlayerStart stands", "class", &mut mode.default_pawn),
            ("Music", "Played from the beginning", "sound", &mut mode.music),
            ("Menu", "What the Escape key shows", "widget", &mut mode.menu),
        ] {
            let reset = row(ui, tr(label), tr(help), !value.is_empty(), |ui| {
                ui.push_id(label, |ui| {
                    if let Some(new) = asset_field(ui, asset, value, work, pictures) {
                        *value = new;
                        set(true);
                    }
                });
            });
            if reset {
                value.clear();
                set(true);
            }
        }
        let help = tr("Whatever falls below this height is gone, in centimetres");
        let reset = row(ui, tr("Lowest place"), help, mode.kill_z != usual.kill_z, |ui| {
            set(ui.add(DragValue::new(&mut mode.kill_z).speed(10.0).suffix(" cm")).changed());
        });
        if reset {
            mode.kill_z = usual.kill_z;
            set(true);
        }
        let help = tr("Whether F6 saves the game and F7 goes on from there");
        let reset = row(ui, tr("Quick save"), help, mode.quick_save != usual.quick_save, |ui| {
            set(ui.checkbox(&mut mode.quick_save, "").changed());
        });
        if reset {
            mode.quick_save = usual.quick_save;
            set(true);
        }
        title(ui, tr("Always on the screen"));
        let mut gone = None;
        for (index, widget) in mode.hud.iter_mut().enumerate() {
            let label = format!("{}", index + 1);
            let reset = row(ui, &label, "", true, |ui| {
                ui.push_id(index, |ui| {
                    if let Some(new) = asset_field(ui, "widget", widget, work, pictures) {
                        *widget = new;
                        set(true);
                    }
                });
            });
            if reset {
                gone = Some(index);
            }
        }
        if let Some(index) = gone {
            mode.hud.remove(index);
            set(true);
        }
        // An empty line for the next one.
        row(ui, "+", tr("Shows another one"), false, |ui| {
            ui.push_id("another", |ui| {
                if let Some(new) = asset_field(ui, "widget", "", work, pictures).filter(|new| !new.is_empty()) {
                    mode.hud.push(new);
                    set(true);
                }
            });
        });
        title(ui, tr("Size"));
        let help = tr("Only keeps what is near the player. For levels that are too big to be there all at once.");
        row(ui, tr("Load by distance"), help, false, |ui| {
            let mut is_on = level.streaming.is_some();
            if ui.checkbox(&mut is_on, "").changed() {
                level.streaming = is_on.then_some(Streaming { reach: 20_000.0 });
                set(true);
            }
        });
        if let Some(streaming) = &mut level.streaming {
            row(ui, tr("Reach"), tr("How close the player has to be for it to be there"), false, |ui| {
                set(ui
                    .add(DragValue::new(&mut streaming.reach).speed(100.0).range(100.0..=1e7).suffix(" cm"))
                    .changed());
            });
        }
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            let count = work.stage.world.actor_count();
            ui.label(RichText::new(format!("{count} {}", tr("actors"))).color(theme::WEAK));
        });
    });
    if is_changed {
        work.document.set_settings("Level settings", &level);
    }
}

fn title(ui: &mut Ui, text: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(text).font(theme::bold(12.0)).color(theme::WEAK));
    ui.add_space(1.0);
}
