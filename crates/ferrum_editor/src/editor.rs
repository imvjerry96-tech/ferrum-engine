//! The editor as a whole: what is where, and what happens in which order.

use std::{error::Error, path::Path, sync::Arc, time::Instant};

use egui::{Align, Context, Event, Key, Layout, Modifiers, PlatformOutput, RawInput, RichText, Slider, Ui, vec2};
use ferrum_asset::Sound;
use ferrum_audio::{SoundInstance, SoundScene};
use ferrum_core::{Transform, Vec3};
use ferrum_engine::Datum;
use ferrum_launch::{Game, Input, Session, open_content};
use ferrum_render::{DebugView, Renderer, wgpu::*};

use crate::{
    browser::{Browser, paint_dragged},
    camera::Eye,
    console::{Console, show_problems},
    content::{Item, Kind},
    details::Details,
    dialogs::{Answer, Dialog},
    gizmo::Tool,
    icons,
    outliner::Outliner,
    painter::{Canvas, Painter},
    preferences::{Keeper, Place, Preferences},
    reader::{self, Reader},
    rules,
    texts::{Language, tr},
    theme,
    thumbnails::Thumbnails,
    viewport::{MOVE_STEPS, PICTURE, SCALE_STEPS, Snap, TURN_STEPS, Viewport},
    widgets::{IconButton, divider, menu_item, tab},
    work::{Order, Work},
};

const FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Content,
    Text,
    Log,
    Problems,
    Sequencer,
    Keys,
    Sculpt,
    MeshSculpt,
    Blueprint,
}

pub struct Editor {
    game: Game,
    pub ctx: Context,
    pub work: Work,
    pub viewport: Viewport,
    outliner: Outliner,
    details: Details,
    browser: Browser,
    console: Console,
    reader: Option<Reader>,
    sequencer: crate::sequencer::Sequencer,
    keyframes: crate::keyframes::Keyframes,
    mesh_sculpt: crate::mesh_sculpt::MeshSculpt,
    blueprint: crate::blueprint_page::BlueprintPage,
    pub pictures: Thumbnails,
    pub painter: Painter,
    /// What the view of the level is drawn into.
    picture: Option<Texture>,
    page: Page,
    /// The right panel is about the level instead of what is chosen in it.
    shows_rules: bool,
    dialog: Option<Dialog>,
    /// Something to tell, and since when.
    notice: Option<(String, bool, Instant)>,
    pub play: Option<Session>,
    /// A sound from the content, and how long it still goes on.
    listening: Option<(Arc<Sound>, u64, f32)>,
    keeper: Keeper,
    pub preferences: Preferences,
    pub view: DebugView,
    pub allow_ray_tracing: bool,
    /// Nobody wants to see the panels.
    is_alone: bool,
    /// The clipboard has to be read for that, which only the window can do.
    pub wants_paste: bool,
    pub wants_to_quit: bool,
    /// The image has nothing in common with the one before.
    has_jumped: bool,
    /// Smoothed, in seconds.
    frame_time: f32,
}

impl Editor {
    /// Opens a level, or the one that was open last.
    pub fn new(
        game: Game,
        content: Option<&Path>,
        level: Option<&str>,
        renderer: &Renderer,
        format: TextureFormat,
        file: Option<std::path::PathBuf>,
    ) -> Result<Self, Box<dyn Error>> {
        let assets = Arc::new(open_content(content.unwrap_or(game.content.as_ref())));
        let (keeper, preferences) = Keeper::load(file);
        preferences.language.set();
        let last = preferences.levels.get(game.title).filter(|level| assets.find(level).is_ok());
        let level = level.or(last.map(String::as_str)).unwrap_or(game.level);
        let work = Work::open(game, assets.clone(), level)?;
        let ctx = Context::default();
        theme::apply(&ctx);
        let mut editor = Self {
            game,
            ctx,
            work,
            viewport: Viewport::new(Eye::new(Eye::first_view(None))),
            outliner: Outliner::default(),
            details: Details::default(),
            browser: Browser::default(),
            console: Console::default(),
            reader: None,
            sequencer: crate::sequencer::Sequencer::new(),
            keyframes: crate::keyframes::Keyframes::new(),
            mesh_sculpt: crate::mesh_sculpt::MeshSculpt::new(),
    blueprint: crate::blueprint_page::BlueprintPage::new(),
            pictures: Thumbnails::new(renderer.gpu(), game, assets),
            painter: Painter::new(renderer.gpu(), format),
            picture: None,
            page: Page::Content,
            shows_rules: false,
            dialog: None,
            notice: None,
            play: None,
            listening: None,
            keeper,
            view: DebugView::Lit,
            allow_ray_tracing: true,
            is_alone: false,
            wants_paste: false,
            wants_to_quit: false,
            has_jumped: true,
            frame_time: 1.0 / 60.0,
            preferences,
        };
        editor.viewport.snaps = editor.preferences.snaps;
        editor.viewport.shows_icons = editor.preferences.shows_icons;
        editor.arrive();
        Ok(editor)
    }

    /// Looks at the level from where somebody has left it, or from its start.
    fn arrive(&mut self) {
        self.has_jumped = true;
        self.work.stage.follow(&self.work.document);
        let place = self.preferences.places.get(&self.place_name());
        self.viewport.eye = place.map_or_else(|| self.first_eye(), Place::eye);
        if !self.work.file.is_empty() {
            self.preferences.levels.insert(self.game.title.to_owned(), self.work.file.clone());
        }
    }

    fn first_eye(&self) -> Eye {
        let start = self.work.document.entries().iter().find(|entry| entry.data.class == "PlayerStart");
        let start = start.map(|entry| self.work.stage.place_of(&entry.data));
        let mut eye = Eye::new(Eye::first_view(start.map(|place| (place.translation, place.rotator()))));
        // Without a start, everything there is should be in the image.
        if start.is_none() {
            let entries = self.work.document.entries().iter();
            let bounds = entries.filter_map(|entry| self.work.stage.bounds_of(entry.id)).reduce(crate::stage::around);
            if let Some(bounds) = bounds.filter(|(min, max)| (*max - *min).max_element() < 1e6) {
                eye.show(bounds, &self.viewport.image());
                eye.arrive();
            }
        }
        eye
    }

    fn place_name(&self) -> String {
        format!("{}/{}", self.game.title, self.work.file)
    }

    fn remember(&mut self) {
        if !self.work.file.is_empty() {
            self.preferences.places.insert(self.place_name(), Place::from(&self.viewport.eye));
        }
        self.preferences.snaps = self.viewport.snaps;
        self.preferences.shows_icons = self.viewport.shows_icons;
        self.keeper.keep(&self.preferences);
    }

    /// Tells in the line at the bottom what has worked. Warnings from the log
    /// appear there on their own.
    fn tell(&mut self, text: String) {
        self.notice = Some((text, false, Instant::now()));
    }

    pub fn title(&self) -> String {
        let name = if self.work.file.is_empty() { tr("New level") } else { &self.work.file };
        let mark = if self.work.document.is_changed() { " •" } else { "" };
        format!("{name}{mark} | {} | Ferrum", self.game.title)
    }

    /// Everything that happens between two images. Returns what the system
    /// should do, such as change the pointer.
    pub fn frame(&mut self, input: RawInput, dt: f32, renderer: &mut Renderer, canvas: &Canvas) -> PlatformOutput {
        self.frame_time += (dt - self.frame_time) * 0.05;
        let changed = self.work.keep_up();
        if !changed.is_empty() {
            self.pictures.files_changed(&changed, self.work.catalog.items());
            if let Some(play) = &mut self.play {
                play.world.files_changed();
            }
        }
        self.console.keep_up();
        if let Some(warning) = self.console.take_warning() {
            self.notice = Some((warning, true, Instant::now()));
        }
        let ctx = self.ctx.clone();
        let output = ctx.run_ui(input, |ui| {
            let dt = if ctx.current_pass_index() == 0 { dt } else { 0.0 };
            self.layout(ui, dt);
        });
        for item in std::mem::take(&mut self.work.wishes) {
            self.viewport.bring(&item, &mut self.work);
        }
        for order in std::mem::take(&mut self.work.orders) {
            self.obey(order);
        }
        let is_quiet = !ctx.input(|input| input.pointer.any_down()) && !ctx.text_edit_focused();
        if is_quiet && !self.viewport.is_busy() {
            self.work.document.pause();
        }
        self.work.tidy();
        self.work.stage.follow(&self.work.document);
        self.draw_level(dt, renderer, canvas.scale);
        if let Some((_, _, rest)) = &mut self.listening {
            *rest -= dt;
        }
        self.listening.take_if(|(_, _, rest)| *rest <= 0.0);
        self.pictures.take_in(&mut self.painter);
        let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
        self.painter.paint(renderer.gpu(), canvas, &primitives, output.textures_delta);
        output.platform_output
    }

    fn draw_level(&mut self, dt: f32, renderer: &mut Renderer, scale: f32) {
        let size = self.viewport.rect.size() * scale;
        let size = [size.x, size.y].map(|size| (size.round() as u32).clamp(16, 8192));
        let scene = match &mut self.play {
            Some(play) => {
                let goes_on = play.tick(dt, size);
                self.has_jumped |= std::mem::take(&mut play.has_jumped);
                let scene = play.scene(None);
                if !goes_on {
                    self.stop();
                }
                scene
            }
            None => {
                self.work.stage.show(dt);
                let mut scene = self.work.stage.scene(&self.work.chosen);
                scene.view = self.viewport.eye.view;
                self.work.scene = scene.clone();
                scene
            }
        };
        if self.picture.as_ref().is_none_or(|picture| [picture.width(), picture.height()] != size) {
            let gpu = renderer.gpu();
            let picture = gpu.device.create_texture(&TextureDescriptor {
                label: Some("level"),
                size: Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: FORMAT,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            self.painter.set_picture(gpu, PICTURE, &picture.create_view(&Default::default()));
            self.picture = Some(picture);
        }
        if std::mem::take(&mut self.has_jumped) {
            renderer.cut();
        }
        renderer.debug_view = self.view;
        renderer.allow_ray_tracing = self.preferences.ray_tracing && self.allow_ray_tracing;
        renderer.render(&scene, size);
        if let Some(picture) = &self.picture {
            renderer.show(&picture.create_view(&Default::default()), FORMAT);
        }
    }

    /// Draws the same moment again and again, until the image is free of noise.
    pub fn settle(&mut self, renderer: &mut Renderer) {
        let size = self.viewport.rect.size() * self.ctx.pixels_per_point();
        let size = [size.x, size.y].map(|size| (size.round() as u32).clamp(16, 8192));
        let scene = match &mut self.play {
            Some(play) => play.scene(None),
            None => self.work.scene.clone(),
        };
        (0..64).for_each(|_| renderer.render(&scene, size));
        if let Some(picture) = self.picture.as_ref().filter(|picture| [picture.width(), picture.height()] == size) {
            renderer.show(&picture.create_view(&Default::default()), FORMAT);
        }
    }

    // ---- Playing and listening ----

    fn start(&mut self, here: bool) {
        let name = if self.work.file.is_empty() { tr("New level") } else { &self.work.file };
        match Session::from_text(self.game, self.work.assets().clone(), name, &self.work.document.text()) {
            Ok(mut session) => {
                if let (true, Some(pawn)) = (here, session.world.player.pawn) {
                    let view = self.viewport.eye.view;
                    session.world.teleport(pawn, Transform::at(view.location));
                    session.world.player.control_rotation = view.rotation;
                }
                let language = if Language::now() == Language::Vietnamese { "vi" } else { "en" };
                if session.world.assets().languages().iter().any(|known| known == language) {
                    session.world.ui.set("settings.language", Datum::Text(language.to_owned()));
                }
                self.play = Some(session);
                self.has_jumped = true;
                self.listening = None;
            }
            Err(error) => {
                ferrum_core::warn!("{error}");
                self.page = Page::Problems;
            }
        }
    }

    pub fn stop(&mut self) {
        self.has_jumped |= self.play.take().is_some();
    }

    /// Something that the player does in the game.
    pub fn play_input(&mut self, input: Input) {
        if let Some(play) = &mut self.play {
            play.handle(input);
        }
    }

    /// What there is to hear.
    pub fn sound_scene(&mut self) -> SoundScene {
        if let Some(play) = &mut self.play {
            return play.sound_scene();
        }
        let sounds =
            self.listening.iter().map(|(sound, id, _)| SoundInstance::new(*id, sound.clone(), Vec3::X * sound.near));
        SoundScene { sounds: sounds.collect(), ..SoundScene::default() }
    }

    fn listen(&mut self, name: &str) {
        // The same sound again means that it is enough.
        if self.listening.as_ref().is_some_and(|(sound, ..)| sound.name == name) {
            self.listening = None;
            return;
        }
        match self.work.assets().sound(name) {
            Ok(sound) => {
                let id = self.listening.as_ref().map_or(0, |(_, id, _)| *id) + 1;
                let length = sound.length().unwrap_or(20.0);
                self.listening = Some((sound, id, length));
            }
            Err(error) => ferrum_core::warn!("{error}"),
        }
    }

    // ---- Orders ----

    fn obey(&mut self, order: Order) {
        let is_leaving = matches!(order, Order::New | Order::Open(_) | Order::Quit);
        if is_leaving && self.work.document.is_changed() {
            self.dialog = Some(Dialog::unsaved(order));
            return;
        }
        match order {
            Order::New => self.replace(Work::new(self.game, self.work.assets().clone())),
            Order::Open(file) => match Work::open(self.game, self.work.assets().clone(), &file) {
                Ok(work) => self.replace(work),
                Err(error) => ferrum_core::warn!("{error}"),
            },
            Order::Save if self.work.file.is_empty() => self.dialog = Some(Dialog::save_as(&self.work)),
            Order::Save => self.save(),
            Order::SaveAs => self.dialog = Some(Dialog::save_as(&self.work)),
            Order::Play { here } => {
                self.stop();
                self.start(here);
            }
            Order::Stop => self.stop(),
            Order::Focus => {
                if let Some(bounds) = self.work.chosen_bounds() {
                    self.viewport.eye.show(bounds, &self.viewport.image());
                }
            }
            Order::Copy => self.ctx.copy_text(self.work.copy()),
            Order::Cut => {
                self.ctx.copy_text(self.work.copy());
                self.work.delete();
            }
            Order::Paste => self.wants_paste = true,
            Order::Rename(id) => {
                self.preferences.open[0] = true;
                self.outliner.rename(id, &self.work);
            }
            Order::Locate(name) => {
                if let Some(item) = self.work.catalog.find(&name).cloned() {
                    self.page = Page::Content;
                    self.preferences.open[2] = true;
                    self.browser.locate(&item);
                }
            }
            Order::Read(file) => self.read(&file),
            Order::OpenOutside(file) => self.open_outside(&file),
            Order::Listen(name) => self.listen(&name),
            Order::Quit => self.wants_to_quit = true,
        }
    }

    fn save(&mut self) {
        match self.work.save() {
            Ok(()) => {
                let text = format!("{} {}", tr("Saved"), self.work.file);
                ferrum_core::note!("{text}");
                self.tell(text);
            }
            Err(error) => ferrum_core::warn!("{error}"),
        }
    }

    fn replace(&mut self, work: Work) {
        self.remember();
        self.stop();
        self.work = work;
        self.arrive();
    }

    fn read(&mut self, file: &str) {
        if self.reader.as_ref().is_some_and(|reader| reader.is_changed() && reader.file != file) {
            self.page = Page::Text;
            self.preferences.open[2] = true;
            return ferrum_core::warn!("{}", tr("Save this file first, or take back what you have changed."));
        }
        match Reader::open(file, &self.work) {
            Ok(reader) => {
                if self.reader.as_ref().is_none_or(|reader| reader.file != file) {
                    self.reader = Some(reader);
                }
                self.page = Page::Text;
                self.preferences.open[2] = true;
            }
            Err(error) => ferrum_core::warn!("{error}"),
        }
    }

    fn open_outside(&mut self, file: &str) {
        let Some(path) = self.work.assets().folder().map(|folder| folder.join(file)) else { return };
        let program = match () {
            () if cfg!(windows) => "explorer",
            () if cfg!(target_os = "macos") => "open",
            () => "xdg-open",
        };
        if let Err(error) = std::process::Command::new(program).arg(&path).spawn() {
            ferrum_core::warn!("{program}: {error}");
        }
    }

    // ---- Layout ----

    fn layout(&mut self, ui: &mut Ui, dt: f32) {
        let is_idle = self.dialog.is_none() && !ui.ctx().text_edit_focused();
        self.shortcuts(ui, is_idle);
        let bar = |margin| egui::Frame::new().fill(theme::PANEL).inner_margin(margin);
        egui::Panel::top("menus")
            .exact_size(30.0)
            .frame(bar(egui::Margin::symmetric(8, 3)))
            .show(ui, |ui| self.menus(ui));
        egui::Panel::top("tools")
            .exact_size(38.0)
            .frame(bar(egui::Margin::symmetric(8, 5)))
            .show(ui, |ui| self.tools(ui));
        let line = bar(egui::Margin::symmetric(10, 3));
        egui::Panel::bottom("status").exact_size(25.0).frame(line).show(ui, |ui| self.status(ui));
        let open = if self.is_alone { [false; 3] } else { self.preferences.open };
        let sizes = self.preferences.sizes;
        let panel = bar(egui::Margin { left: 6, right: 6, top: 2, bottom: 4 });
        if open[2] {
            // The view needs its place in small windows, too.
            let most = (ui.available_height() * 0.45).max(150.0);
            let below = egui::Panel::bottom("below").resizable(true).default_size(sizes[2]);
            let below = below.size_range(120.0..=most);
            let shown = below.show(ui, |ui| self.below(ui, dt));
            self.preferences.sizes[2] = shown.response.rect.height().round();
        }
        if open[0] {
            let left = egui::Panel::left("left").frame(panel).default_size(sizes[0]).size_range(180.0..=520.0);
            let shown = left.show(ui, |ui| {
                // Panels are as large as what is in them, unless told otherwise.
                ui.take_available_space();
                ui.horizontal(|ui| tab(ui, "Level", Some(self.work.document.entries().len()), true));
                self.outliner.show(ui, &mut self.work);
            });
            self.preferences.sizes[0] = shown.response.rect.width().round();
        }
        if open[1] {
            let right = egui::Panel::right("right").frame(panel).default_size(sizes[1]).size_range(260.0..=620.0);
            let shown = right.show(ui, |ui| {
                ui.take_available_space();
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    if tab(ui, "Details", None, !self.shows_rules) {
                        self.shows_rules = false;
                    }
                    if tab(ui, "Whole level", None, self.shows_rules) {
                        self.shows_rules = true;
                    }
                });
                if self.shows_rules {
                    rules::show(ui, &mut self.work, &mut self.pictures);
                } else {
                    self.details.show(ui, &mut self.work, &mut self.pictures);
                }
            });
            self.preferences.sizes[1] = shown.response.rect.width().round();
        }
        egui::CentralPanel::no_frame().show(ui, |ui| self.middle(ui, dt));
        paint_dragged(
            ui,
            ui.input(|input| input.pointer.latest_pos()).is_some_and(|at| self.viewport.rect.contains(at)),
            &mut self.pictures,
        );
        if let Some(dialog) = &mut self.dialog
            && let Some(answer) = dialog.show(ui.ctx(), &mut self.work)
        {
            self.dialog = None;
            self.answer(answer);
        }
    }

    fn answer(&mut self, answer: Answer) {
        match answer {
            Answer::Nothing => {}
            Answer::Do(order) => self.work.order(order),
            Answer::SaveThen(order) => {
                if self.work.file.is_empty() {
                    self.dialog = Some(Dialog::save_as(&self.work));
                } else {
                    self.save();
                    if !self.work.document.is_changed() {
                        self.work.order(order);
                    }
                }
            }
            Answer::ForgetThen(order) => {
                self.work.document.was_saved();
                self.work.order(order);
            }
            Answer::SaveAs(file) => {
                self.work.file = file;
                self.save();
                self.arrive_at_file();
            }
        }
    }

    fn arrive_at_file(&mut self) {
        self.preferences.levels.insert(self.game.title.to_owned(), self.work.file.clone());
    }

    fn middle(&mut self, ui: &mut Ui, dt: f32) {
        if self.play.is_some() {
            self.viewport.rect = ui.available_rect_before_wrap();
            let whole = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
            let rect = self.viewport.rect;
            ui.painter().image(PICTURE, rect, whole, egui::Color32::WHITE);
            let line = egui::Stroke::new(2.0, theme::ACCENT);
            ui.painter().rect_stroke(rect, 0.0, line, egui::StrokeKind::Inside);
            return;
        }
        if self.sequencer.previewing() {
            if let Some((location, rotation)) = self.sequencer.preview_camera() {
                self.viewport.eye.view.location = location;
                self.viewport.eye.view.rotation = rotation;
            }
        }
        let response = self.viewport.show(ui, &mut self.work, dt);
        let work = &mut self.work;
        response.context_menu(|ui| {
            if let Some(id) = work.lead() {
                crate::outliner::menu(ui, id, work);
                ui.separator();
            }
            ui.menu_button(tr("Add"), |ui| add_menu(ui, work));
            if menu_item(ui, "Paste", "Ctrl+V", true) {
                work.order(Order::Paste);
            }
            if menu_item(ui, "Play from here", "", true) {
                work.order(Order::Play { here: true });
            }
        });
    }

    fn below(&mut self, ui: &mut Ui, dt: f32) {
        let problems = self.work.stage.problems().count() + self.work.broken.len();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for (page, title, count) in [
                (Page::Content, "Content", None),
                (Page::Text, "Text", None),
                (Page::Log, "Log", Some(self.console.news()).filter(|count| *count > 0 && self.page != Page::Log)),
                (Page::Problems, "Problems", Some(problems).filter(|count| *count > 0)),
                (Page::Sequencer, "Sequencer", None),
                (Page::Keys, "Keys", None),
                (Page::Sculpt, "Sculpt", None),
                (Page::MeshSculpt, "Sculpt Mesh", None),
                (Page::Blueprint, "Blueprint", None),
            ] {
                if tab(ui, title, count, self.page == page) {
                    self.page = page;
                }
            }
        });
        match self.page {
            Page::Content => {
                self.browser.show(ui, &mut self.work, &mut self.pictures);
            }
            Page::Text => match &mut self.reader {
                Some(reader) => {
                    if reader.show(ui, &self.work) {
                        self.save_text();
                    }
                }
                None => reader::show_nothing(ui),
            },
            Page::Log => self.console.show(ui),
            Page::Problems => show_problems(ui, &mut self.work),
            Page::Sequencer => self.sequencer.show(ui, dt),
            Page::Keys => self.keyframes.show(ui, &self.work.assets()),
            Page::Sculpt => self.sculpt_ui(ui),
            Page::MeshSculpt => self.mesh_sculpt.show(ui, &mut self.viewport, &self.work.assets()),
            Page::Blueprint => self.blueprint.show(ui, dt),
        }
    }

    /// Controls for the sculpt brush: turn it on, set its size and strength.
    fn sculpt_ui(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.toggle_value(&mut self.viewport.sculpt_on, tr("Sculpt"));
            ui.add(Slider::new(&mut self.viewport.sculpt_radius, 50.0..=1000.0).suffix(" cm"));
            ui.add(Slider::new(&mut self.viewport.sculpt_amount, -200.0..=200.0).suffix(" cm"));
            if ui.button(tr("Reset paint")).clicked() {
                self.viewport.clear_paint();
            }
        });
        ui.label(tr("Turn Sculpt on, then drag in the viewport to raise or lower the ground under the pointer."));
    }

    fn save_text(&mut self) {
        let Some(reader) = &mut self.reader else { return };
        match reader.save(&self.work) {
            Ok(()) => {
                let text = format!("{} {}", tr("Saved"), reader.file);
                self.tell(text);
            }
            Err(error) => ferrum_core::warn!("{error}"),
        }
    }

    fn menus(&mut self, ui: &mut Ui) {
        let work = &mut self.work;
        egui::MenuBar::new().ui(ui, |ui| {
            ui.spacing_mut().button_padding = vec2(8.0, 3.0);
            ui.menu_button(tr("File"), |ui| {
                if menu_item(ui, "New level", "Ctrl+N", true) {
                    work.order(Order::New);
                }
                if menu_item(ui, "Open a level…", "Ctrl+O", true) {
                    self.dialog = Some(Dialog::open());
                }
                ui.separator();
                if menu_item(ui, "Save", "Ctrl+S", true) {
                    work.order(Order::Save);
                }
                if menu_item(ui, "Save as…", "Ctrl+Shift+S", true) {
                    work.order(Order::SaveAs);
                }
                let has_file = !work.file.is_empty();
                if menu_item(ui, "Read the level as text", "", has_file) {
                    work.order(Order::Read(work.file.clone()));
                }
                ui.separator();
                if menu_item(ui, "Quit", "Ctrl+Q", true) {
                    work.order(Order::Quit);
                }
            });
            ui.menu_button(tr("Edit"), |ui| edit_menu(ui, work));
            ui.menu_button(tr("Add"), |ui| add_menu(ui, work));
            ui.menu_button(tr("View"), |ui| {
                if menu_item(ui, "Show what is chosen", "F", !work.chosen.is_empty()) {
                    work.order(Order::Focus);
                }
                ui.checkbox(&mut self.viewport.shows_icons, tr("Icons of lamps, sounds and the like (G)"));
                ui.checkbox(&mut self.preferences.ray_tracing, tr("Ray tracing"));
                ui.separator();
                let names = ["List of the level", "Details", "Content"];
                for (name, is_open) in names.into_iter().zip(&mut self.preferences.open) {
                    ui.checkbox(is_open, tr(name));
                }
                if menu_item(ui, "Nothing but the level", "F11", true) {
                    self.is_alone = !self.is_alone;
                }
                ui.separator();
                for (language, name) in [(Language::English, "English"), (Language::Vietnamese, "Tiếng Việt")] {
                    if ui.radio(Language::now() == language, name).clicked() {
                        language.set();
                        self.preferences.language = language;
                    }
                }
            });
            ui.menu_button(tr("Help"), |ui| {
                if menu_item(ui, "Keys and mouse", "F1", true) {
                    self.dialog = Some(Dialog::Keys);
                }
            });
            let name = if work.file.is_empty() { tr("New level") } else { &work.file };
            let mark = if work.document.is_changed() { " •" } else { "" };
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(format!("{name}{mark}")).color(theme::WEAK));
            });
        });
    }

    fn tools(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.x = 2.0;
        ui.horizontal_centered(|ui| {
            let is_playing = self.play.is_some();
            let is_changed = self.work.document.is_changed();
            let color = if is_changed { theme::ACCENT } else { theme::TEXT };
            if IconButton::new(icons::SAVE, "Save (Ctrl+S)").color(color).show(ui).clicked() {
                self.work.order(Order::Save);
            }
            let [undo, redo] = self.work.document.next_steps();
            ui.add_enabled_ui(undo.is_some(), |ui| {
                if IconButton::new(icons::UNDO, "Undo (Ctrl+Z)").show(ui).clicked() {
                    self.work.undo(false);
                }
            });
            ui.add_enabled_ui(redo.is_some(), |ui| {
                if IconButton::new(icons::REDO, "Redo (Ctrl+Y)").show(ui).clicked() {
                    self.work.undo(true);
                }
            });
            divider(ui);
            for (tool, icon, label) in [
                (Tool::Select, icons::SELECT, "Select (Q)"),
                (Tool::Move, icons::MOVE, "Move (W)"),
                (Tool::Turn, icons::TURN, "Turn (E)"),
                (Tool::Scale, icons::SCALE, "Scale (R)"),
            ] {
                if IconButton::new(icon, label).on(self.viewport.tool == tool).show(ui).clicked() {
                    self.viewport.tool = tool;
                }
            }
            let (icon, label) = if self.viewport.is_local {
                (icons::LOCAL, "Along the axes of the thing (X)")
            } else {
                (icons::WORLD, "Along the axes of the world (X)")
            };
            if IconButton::new(icon, label).show(ui).clicked() {
                self.viewport.is_local = !self.viewport.is_local;
            }
            divider(ui);
            let [moving, turning, scaling] = &mut self.viewport.snaps;
            snap_button(ui, moving, icons::GRID, "Steps for moving", MOVE_STEPS, " cm");
            snap_button(ui, turning, icons::ANGLE, "Steps for turning", TURN_STEPS, "°");
            snap_button(ui, scaling, icons::SCALE, "Steps for scaling", SCALE_STEPS, "");
            divider(ui);
            let add = IconButton::new(icons::PLUS, "Add something").text(tr("Add")).arrow().show(ui);
            egui::Popup::menu(&add).show(|ui| add_menu(ui, &mut self.work));
            divider(ui);
            if is_playing {
                let button = IconButton::new(icons::STOP, "Stop (F5)").text(tr("Stop")).color(theme::PROBLEM);
                if button.show(ui).clicked() {
                    self.work.order(Order::Stop);
                }
            } else {
                let button = IconButton::new(icons::PLAY, "Play (F5)").text(tr("Play")).color(theme::GOOD);
                if button.show(ui).clicked() {
                    self.work.order(Order::Play { here: false });
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let name = format!("{:?}", self.view);
                let button = IconButton::new(icons::EYE, "What the view shows").text(name).arrow();
                let button = button.on(self.view != DebugView::Lit).show(ui);
                egui::Popup::menu(&button).show(|ui| {
                    for view in DebugView::ALL {
                        if ui.selectable_label(self.view == view, format!("{view:?}")).clicked() {
                            self.view = view;
                        }
                    }
                });
                let speed = format!("{}/s", crate::overlay::length(self.viewport.eye.speed));
                let button = IconButton::new(icons::SPEED, "How fast the camera flies").text(speed).arrow().show(ui);
                egui::Popup::menu(&button).show(|ui| {
                    for speed in [100.0, 200.0, 400.0, 800.0, 1600.0, 4000.0, 10_000.0, 40_000.0] {
                        let is_set = (self.viewport.eye.speed - speed).abs() < 0.5;
                        let text = format!("{}/s", crate::overlay::length(speed));
                        if ui.selectable_label(is_set, text).clicked() {
                            self.viewport.eye.speed = speed;
                        }
                    }
                });
            });
        });
    }

    fn status(&mut self, ui: &mut Ui) {
        self.notice
            .take_if(|(_, is_problem, since)| since.elapsed().as_secs_f32() > if *is_problem { 12.0 } else { 5.0 });
        let small = |text: &str| RichText::new(text).size(theme::SMALL);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let rate = format!("{:.0} FPS", 1.0 / self.frame_time.max(1e-4));
            ui.label(small(&rate).color(theme::WEAK));
            ui.add_space(8.0);
            let count = self.work.stage.world.actor_count();
            ui.label(small(&format!("{count} {}", tr("actors"))).color(theme::WEAK));
            if !self.work.chosen.is_empty() {
                ui.add_space(8.0);
                let chosen = format!("{} {}", self.work.chosen.len(), tr("chosen"));
                ui.label(small(&chosen).color(theme::ACCENT));
            }
            ui.add_space(12.0);
            let (text, color) = match &self.notice {
                Some((text, true, _)) => (text.lines().next().unwrap_or_default(), theme::PROBLEM),
                Some((text, false, _)) => (text.as_str(), theme::GOOD),
                None if self.play.is_some() => {
                    (tr("Click into the view to play. Shift+F1 frees the mouse, F5 stops."), theme::WEAK)
                }
                None if self.work.chosen.is_empty() => (
                    tr("Right mouse button and WASD: fly.  Click: choose.  Drag things here from the content."),
                    theme::WEAK,
                ),
                None => (
                    tr("W E R: move, turn, scale.  Alt while pulling: copy.  F: show.  End: down to the ground."),
                    theme::WEAK,
                ),
            };
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(egui::Label::new(small(text).color(color)).truncate());
            });
        });
    }

    fn shortcuts(&mut self, ui: &Ui, is_idle: bool) {
        let pressed = |modifiers: Modifiers, key: Key| ui.input_mut(|input| input.consume_key(modifiers, key));
        let shift = Modifiers::COMMAND | Modifiers::SHIFT;
        // These work wherever the keyboard is.
        if pressed(Modifiers::NONE, Key::F5) {
            let order = if self.play.is_some() { Order::Stop } else { Order::Play { here: false } };
            self.work.order(order);
        }
        if pressed(Modifiers::NONE, Key::F1) {
            self.dialog = Some(Dialog::Keys);
        }
        if pressed(Modifiers::NONE, Key::F11) {
            self.is_alone = !self.is_alone;
        }
        if pressed(shift, Key::S) {
            self.work.order(Order::SaveAs);
        }
        if pressed(Modifiers::COMMAND, Key::S) {
            if self.page == Page::Text && !is_idle && self.reader.as_ref().is_some_and(Reader::is_changed) {
                self.save_text();
            } else {
                self.work.order(Order::Save);
            }
        }
        if self.play.is_some() || self.dialog.is_some() {
            return;
        }
        if pressed(Modifiers::COMMAND, Key::O) {
            self.dialog = Some(Dialog::open());
        }
        if pressed(Modifiers::COMMAND, Key::N) {
            self.work.order(Order::New);
        }
        if pressed(Modifiers::COMMAND, Key::Q) {
            self.work.order(Order::Quit);
        }
        if !is_idle {
            return;
        }
        if pressed(shift, Key::Z) || pressed(Modifiers::COMMAND, Key::Y) {
            self.work.undo(true);
        }
        if pressed(Modifiers::COMMAND, Key::Z) {
            self.work.undo(false);
        }
        if pressed(Modifiers::COMMAND, Key::D) {
            self.work.duplicate();
            self.work.document.pause();
        }
        if pressed(Modifiers::COMMAND, Key::A) {
            self.work.chosen = self.work.document.entries().iter().map(|entry| entry.id).collect();
        }
        if pressed(Modifiers::NONE, Key::Delete) || pressed(Modifiers::NONE, Key::Backspace) {
            self.work.delete();
        }
        if pressed(Modifiers::NONE, Key::F2)
            && let Some(id) = self.work.lead()
        {
            self.work.order(Order::Rename(id));
        }
        if pressed(Modifiers::NONE, Key::End) {
            self.work.drop_down();
        }
        let events = ui.input(|input| input.events.clone());
        for event in events {
            match event {
                Event::Copy => self.work.order(Order::Copy),
                Event::Cut => self.work.order(Order::Cut),
                Event::Paste(text) => {
                    if let Err(error) = self.work.paste(&text) {
                        ferrum_core::warn!("{error}");
                    }
                }
                _ => {}
            }
        }
        // While flying, letters are for moving.
        if ui.input(|input| input.pointer.any_down()) {
            return;
        }
        if pressed(Modifiers::NONE, Key::Escape) {
            self.work.chosen.clear();
        }
        if pressed(Modifiers::NONE, Key::F) {
            self.work.order(Order::Focus);
        }
        if pressed(Modifiers::NONE, Key::G) {
            self.viewport.shows_icons = !self.viewport.shows_icons;
        }
        if pressed(Modifiers::NONE, Key::X) {
            self.viewport.is_local = !self.viewport.is_local;
        }
        for (key, tool) in [(Key::Q, Tool::Select), (Key::W, Tool::Move), (Key::E, Tool::Turn), (Key::R, Tool::Scale)] {
            if pressed(Modifiers::NONE, key) {
                self.viewport.tool = tool;
            }
        }
        for (key, by) in [(Key::OpenBracket, -1), (Key::CloseBracket, 1)] {
            if pressed(Modifiers::NONE, key) {
                let which = [Tool::Move, Tool::Turn, Tool::Scale].iter().position(|tool| *tool == self.viewport.tool);
                let which = which.unwrap_or(0);
                next_step(&mut self.viewport.snaps[which], [MOVE_STEPS, TURN_STEPS, SCALE_STEPS][which], by);
            }
        }
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        self.remember();
    }
}

fn next_step(snap: &mut Snap, steps: &[f32], by: i32) {
    let now = steps.iter().position(|step| *step >= snap.step).unwrap_or(steps.len() - 1) as i32;
    snap.step = steps[(now + by).clamp(0, steps.len() as i32 - 1) as usize];
    snap.is_on = true;
}

/// Turns steps on and off, with a list of them beside it.
fn snap_button(ui: &mut Ui, snap: &mut Snap, icon: icons::Icon, label: &'static str, steps: &[f32], unit: &str) {
    if IconButton::new(icon, label).on(snap.is_on).show(ui).clicked() {
        snap.is_on = !snap.is_on;
    }
    let text = RichText::new(format!("{}{unit}", snap.step)).size(theme::SMALL);
    let color = if snap.is_on { theme::TEXT } else { theme::WEAK };
    let button = ui.add(egui::Button::new(text.color(color)).frame(false));
    egui::Popup::menu(&button).show(|ui| {
        for step in steps {
            if ui.selectable_label(snap.step == *step, format!("{step}{unit}")).clicked() {
                *snap = Snap { is_on: true, step: *step };
            }
        }
    });
}

fn edit_menu(ui: &mut Ui, work: &mut Work) {
    let steps = work.document.next_steps();
    for (step, label, keys, redo) in [(steps[0], "Undo", "Ctrl+Z", false), (steps[1], "Redo", "Ctrl+Y", true)] {
        let what = step.map_or_else(String::new, |step| format!(": {}", tr(step)));
        let shortcut = RichText::new(keys).size(theme::SMALL).color(theme::WEAK);
        let button = egui::Button::new(format!("{}{what}", tr(label))).shortcut_text(shortcut);
        if ui.add_enabled(step.is_some(), button.min_size(vec2(210.0, 24.0))).clicked() {
            work.undo(redo);
            ui.close();
        }
    }
    ui.separator();
    let has_chosen = !work.chosen.is_empty();
    if menu_item(ui, "Cut", "Ctrl+X", has_chosen) {
        work.order(Order::Cut);
    }
    if menu_item(ui, "Copy", "Ctrl+C", has_chosen) {
        work.order(Order::Copy);
    }
    if menu_item(ui, "Paste", "Ctrl+V", true) {
        work.order(Order::Paste);
    }
    if menu_item(ui, "Duplicate", "Ctrl+D", has_chosen) {
        work.duplicate();
        work.document.pause();
    }
    if menu_item(ui, "Delete", "Del", has_chosen) {
        work.delete();
    }
    ui.separator();
    if menu_item(ui, "Choose everything", "Ctrl+A", true) {
        work.chosen = work.document.entries().iter().map(|entry| entry.id).collect();
    }
    if menu_item(ui, "Drop to the ground", "End", has_chosen) {
        work.drop_down();
    }
}

/// Everything that can be put into a level without dragging it there.
fn add_menu(ui: &mut Ui, work: &mut Work) {
    let mut wanted: Option<Item> = None;
    let mut list = |ui: &mut Ui, items: &[Item]| {
        for item in items {
            let (icon, title) = (item.icon(), item.title());
            let button = egui::Button::new(format!("       {title}")).min_size(vec2(190.0, 24.0));
            let response = ui.add(button);
            let place = egui::Rect::from_center_size(response.rect.left_center() + vec2(13.0, 0.0), vec2(14.0, 14.0));
            icons::paint(ui.painter(), place, icon, crate::details::color_of(item.kind));
            if response.clicked() {
                wanted = Some(item.clone());
                ui.close();
            }
        }
    };
    let of = |work: &Work, kind: Kind| -> Vec<Item> {
        work.catalog.items().iter().filter(|item| item.kind == kind).cloned().collect()
    };
    let engine = [
        "PointLight",
        "SpotLight",
        "PlayerStart",
        "DirectionalLight",
        "SkyAtmosphere",
        "PostProcessVolume",
        "LabelActor",
        "PhysicsConstraint",
    ];
    let class = |name: &str| Item { kind: Kind::Class, name: name.to_owned() };
    let (shapes, scripts) = (of(work, Kind::Shape), of(work, Kind::Script));
    let known = ferrum_engine::ClassRegistry::default();
    let is_own = |item: &Item| known.classes().all(|class| class.name != item.name);
    let own: Vec<_> = of(work, Kind::Class).into_iter().filter(is_own).collect();
    let levels: Vec<_> = of(work, Kind::Level).into_iter().filter(|item| item.name != work.file).collect();
    ui.menu_button(tr("Shapes"), |ui| list(ui, &shapes));
    ui.menu_button(tr("Lamps, joints and others"), |ui| list(ui, &engine.map(class)));
    ui.menu_button(tr("From this game"), |ui| list(ui, &own));
    ui.menu_button(tr("Scripts"), |ui| list(ui, &scripts));
    ui.menu_button(tr("Other levels"), |ui| list(ui, &levels));
    ui.separator();
    ui.label(RichText::new(tr("Or drag something here from the content.")).size(theme::SMALL).color(theme::WEAK));
    if let Some(item) = wanted {
        work.wishes.push(item);
    }
}
