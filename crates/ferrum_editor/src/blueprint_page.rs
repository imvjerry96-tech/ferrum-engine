//! The blueprint tab: a canvas of boxes and wires you wire by hand.
//!
//! Pull from one box's out pin to another box's in pin to connect them; drag a
//! box to move it; the Run button walks the graph in time and shows what it
//! said and where it moved. The graph is saved as RON like everything else.

use std::{fs, path::PathBuf};

use egui::{Color32, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Ui, Vec2};
use ferrum_core::Vec3;
use ferrum_engine::blueprint::{Graph, Kind, Node, Runner, Wire};

use crate::texts::tr;

/// A box on the canvas, in pixels.
const BOX: Vec2 = Vec2::new(150.0, 44.0);

pub struct BlueprintPage {
    pub graph: Graph,
    runner: Runner,
    selected: Option<u32>,
    /// The node a wire is being pulled from, if any.
    pulling: Option<u32>,
    /// The node being dragged, if any.
    dragging: Option<u32>,
    prev_down: bool,
    running: bool,
    moved: Vec3,
    file: PathBuf,
}

impl BlueprintPage {
    pub fn new() -> Self {
        Self {
            graph: Graph {
                nodes: vec![
                    Node { id: 0, kind: Kind::Begin, text: String::new(), seconds: 0.0, move_by: [0.0; 3], x: 20.0, y: 20.0 },
                    Node { id: 1, kind: Kind::Print, text: "hello".into(), seconds: 0.0, move_by: [0.0; 3], x: 220.0, y: 20.0 },
                    Node { id: 2, kind: Kind::Wait, text: String::new(), seconds: 1.0, move_by: [0.0; 3], x: 420.0, y: 20.0 },
                    Node { id: 3, kind: Kind::Print, text: "world".into(), seconds: 0.0, move_by: [0.0; 3], x: 420.0, y: 100.0 },
                    Node { id: 4, kind: Kind::Move, text: String::new(), seconds: 0.0, move_by: [0.0, 0.0, 100.0], x: 220.0, y: 100.0 },
                ],
                wires: vec![
                    Wire { from: 0, to: 1 },
                    Wire { from: 1, to: 2 },
                    Wire { from: 2, to: 3 },
                    Wire { from: 3, to: 4 },
                ],
            },
            runner: Runner::default(),
            selected: None,
            pulling: None,
            dragging: None,
            prev_down: false,
            running: false,
            moved: Vec3::ZERO,
            file: PathBuf::from("games/rivet/content/blueprints/demo.ron"),
        }
    }

    /// The centre of a node's in pin, on screen.
    fn pin_in(&self, canvas: Rect, node: &Node) -> Pos2 {
        Pos2::new(canvas.min.x + node.x, canvas.min.y + node.y + BOX.y / 2.0)
    }

    /// The centre of a node's out pin, on screen.
    fn pin_out(&self, canvas: Rect, node: &Node) -> Pos2 {
        Pos2::new(canvas.min.x + node.x + BOX.x, canvas.min.y + node.y + BOX.y / 2.0)
    }

    fn add(&mut self, kind: Kind) {
        let id = self.graph.nodes.iter().map(|node| node.id).max().map_or(0, |id| id + 1);
        let y = 20.0 + (self.graph.nodes.len() as f32 * 12.0) % 300.0;
        self.graph.nodes.push(Node { id, kind, text: String::new(), seconds: 1.0, move_by: [0.0, 0.0, 100.0], x: 40.0, y });
        self.selected = Some(id);
    }

    fn delete(&mut self, id: u32) {
        self.graph.nodes.retain(|node| node.id != id);
        self.graph.wires.retain(|wire| wire.from != id && wire.to != id);
        if self.selected == Some(id) {
            self.selected = None;
        }
    }

    /// Draws the canvas and takes the mouse.
    pub fn show(&mut self, ui: &mut Ui, dt: f32) {
        if self.running {
            self.runner.run(&self.graph, &mut self.moved, dt);
            if self.runner.done() {
                self.running = false;
            }
        }

        ui.horizontal(|ui| {
            ui.menu_button(tr("Add"), |ui| {
                for kind in [Kind::Print, Kind::Wait, Kind::Move] {
                    let label = match kind {
                        Kind::Print => "Print",
                        Kind::Wait => "Wait",
                        Kind::Move => "Move",
                        Kind::Begin => "Begin",
                    };
                    if ui.button(tr(label)).clicked() {
                        self.add(kind);
                        ui.close();
                    }
                }
            });
            if ui.button(if self.running { tr("Stop") } else { tr("Run") }).clicked() {
                self.running = !self.running;
            }
            if ui.button(tr("Reset run")).clicked() {
                self.runner = Runner::default();
                self.moved = Vec3::ZERO;
            }
            if ui.button(tr("Load")).clicked() {
                if let Ok(text) = fs::read_to_string(&self.file) {
                    if let Ok(graph) = ron::from_str(&text) {
                        self.graph = graph;
                        self.runner = Runner::default();
                        self.moved = Vec3::ZERO;
                        self.selected = None;
                    }
                }
            }
            if ui.button(tr("Save graph")).clicked() {
                if let Some(parent) = self.file.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                if let Ok(text) = ron::ser::to_string_pretty(&self.graph, ron::ser::PrettyConfig::new()) {
                    let _ = fs::write(&self.file, text);
                }
            }
            ui.label(self.file.display().to_string());
        });

        let (canvas, _canvas) = ui.allocate_at_least(Vec2::new(720.0, 150.0), Sense::drag());
        let at = ui.input(|input| input.pointer.interact_pos()).unwrap_or(canvas.center());
        let down = ui.input(|input| input.pointer.button_down(egui::PointerButton::Primary));
        let pressed = down && !self.prev_down;
        let released = !down && self.prev_down;
        self.prev_down = down;

        if pressed && canvas.contains(at) {
            let mut grabbed: Option<(u32, bool)> = None;
            for node in self.graph.nodes.iter().rev() {
                let top = Pos2::new(canvas.min.x + node.x, canvas.min.y + node.y);
                if Rect::from_min_size(top, BOX).contains(at) {
                    grabbed = Some((node.id, (at - self.pin_out(canvas, node)).length() < 8.0));
                    break;
                }
            }
            match grabbed {
                Some((id, true)) => self.pulling = Some(id),
                Some((id, false)) => {
                    self.dragging = Some(id);
                    self.selected = Some(id);
                }
                None => self.selected = None,
            }
        }
        if self.dragging.is_some() && down {
            let delta = ui.input(|input| input.pointer.delta());
            if let Some(id) = self.dragging {
                if let Some(node) = self.graph.nodes.iter_mut().find(|node| node.id == id) {
                    node.x += delta.x;
                    node.y += delta.y;
                }
            }
        }
        if released {
            if let Some(from) = self.pulling {
                let mut target = None;
                for node in self.graph.nodes.iter() {
                    if node.id != from && (at - self.pin_in(canvas, node)).length() < 8.0 {
                        target = Some(node.id);
                        break;
                    }
                }
                if let Some(to) = target {
                    if !self.graph.wires.iter().any(|wire| wire.from == from && wire.to == to) {
                        self.graph.wires.push(Wire { from, to });
                    }
                }
            }
            self.pulling = None;
            self.dragging = None;
        }

        // Wires first, then boxes on top.
        let stroke = Stroke::new(1.5, Color32::from_gray(180));
        for wire in &self.graph.wires {
            if let (Some(from), Some(to)) = (self.graph.node(wire.from), self.graph.node(wire.to)) {
                ui.painter().add(Shape::line_segment([self.pin_out(canvas, from), self.pin_in(canvas, to)], stroke));
            }
        }
        if let Some(from) = self.pulling {
            if let Some(from) = self.graph.node(from) {
                ui.painter().add(Shape::line_segment([self.pin_out(canvas, from), at], stroke));
            }
        }
        for node in &self.graph.nodes {
            let top = Pos2::new(canvas.min.x + node.x, canvas.min.y + node.y);
            let rect = Rect::from_min_size(top, BOX);
            let fill = if self.selected == Some(node.id) {
                Color32::from_rgb(70, 60, 40)
            } else {
                Color32::from_gray(45)
            };
            ui.painter().rect(rect, 5.0, fill, Stroke::new(1.0, Color32::from_gray(120)), StrokeKind::Inside);
            ui.painter().add(Shape::circle_filled(self.pin_in(canvas, node), 5.0, Color32::from_gray(200)));
            ui.painter().add(Shape::circle_filled(self.pin_out(canvas, node), 5.0, Color32::from_rgb(220, 160, 60)));
            let title = if node.text.is_empty() {
                format!("{:?}", node.kind)
            } else {
                format!("{:?} · {}", node.kind, node.text)
            };
            ui.put(Rect::from_min_size(Pos2::new(top.x + 8.0, top.y + 8.0), Vec2::new(BOX.x - 16.0, 16.0)), |ui: &mut Ui| {
                ui.label(RichText::new(title).size(13.0))
            });
        }

        ui.label(tr("Pull a wire from pin to pin."));
        if let Some(id) = self.selected {
            let mut taken = false;
            if let Some(node) = self.graph.nodes.iter_mut().find(|node| node.id == id) {
                taken = true;
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{:?}", node.kind)).strong());
                    match node.kind {
                        Kind::Print => {
                            ui.text_edit_singleline(&mut node.text);
                        }
                        Kind::Wait => {
                            ui.add(egui::DragValue::new(&mut node.seconds).suffix(" s"));
                        }
                        Kind::Move => {
                            for slot in &mut node.move_by {
                                ui.add(egui::DragValue::new(slot).suffix(" cm"));
                            }
                        }
                        Kind::Begin => {}
                    }
                });
            }
            if taken && ui.button(tr("Delete node")).clicked() {
                self.delete(id);
            }
        }
        ui.horizontal(|ui| {
            ui.label(tr("Lines said:"));
            ui.label(self.runner.lines().join("  ·  "));
        });
        ui.label(format!("Moved: {:.0} {:.0} {:.0}", self.moved.x, self.moved.y, self.moved.z));
    }
}