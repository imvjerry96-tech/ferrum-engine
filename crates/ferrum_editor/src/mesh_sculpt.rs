//! A sculpt desk for the editor's mesh sculpt page: pick a model, push its
//! vertices with a falloff brush, reset, and export the result as a .glb. The
//! working vertices live in this panel until the export button says so.

use std::{path::{Path, PathBuf}, sync::Arc};
use crate::texts::tr;

use egui::{Slider, Ui};
use ferrum_asset::{
    Mesh, Model, gltf_export, library::Assets, mesh::Vertex, sculpt::stroke,
};

/// The panel state: what is loaded, the brush, and the working vertices.
#[derive(Default)]
pub struct MeshSculpt {
    path: String,
    model: Option<Arc<Model>>,
    working: Option<Vec<Vertex>>,
    /// The cache name the model was loaded under, for publishing.
    rel: String,
    original: Option<Vec<Vertex>>,
    center: [f32; 3],
    radius: f32,
    amount: f32,
    out: String,
    note: String,
}

impl MeshSculpt {
    /// A desk pointed at the bundled robot, nothing loaded yet.
    pub fn new() -> Self {
        Self { path: "games/rivet/content/models/robot.ron".into(), rel: String::new(), radius: 30.0, amount: 10.0, out: "sculpted.glb".into(), ..Default::default() }
    }

    /// Load the model and keep a working copy of its vertices.
    pub fn load(&mut self) {
        let abs = PathBuf::from(&self.path);
        let guessed = guess_root(&abs);
        let root = guessed.canonicalize().unwrap_or(guessed);
        let rel = match abs.canonicalize().ok().and_then(|a| a.strip_prefix(&root).ok().map(|r| r.to_path_buf())) {
            Some(rel) => rel.to_string_lossy().replace('\\', "/"),
            None => {
                self.note = format!("{} is not inside {}", self.path, root.display());
                return;
            }
        };
        let assets = Assets::from_folder(&root);
        match assets.model(&rel) {
            Ok(model) => {
                self.rel = rel.clone();
                let center = model.mesh.bounds.center;
                self.center = [center.x, center.y, center.z];
                self.working = Some(model.mesh.vertices.clone());
                self.original = Some(model.mesh.vertices.clone());
                self.model = Some(model);
                self.note = format!("{} · {} vertices", rel, self.working.as_ref().map(|v| v.len()).unwrap_or(0));
            }
            Err(error) => self.note = error,
        }
    }

    pub fn center(&self) -> [f32; 3] {
        self.center
    }

    pub fn set_center(&mut self, center: [f32; 3]) {
        self.center = center;
    }

    pub fn radius(&self) -> f32 {
        self.radius
    }

    pub fn set_radius(&mut self, radius: f32) {
        self.radius = radius;
    }

    pub fn amount(&self) -> f32 {
        self.amount
    }

    pub fn set_amount(&mut self, amount: f32) {
        self.amount = amount;
    }

    pub fn note(&self) -> &str {
        &self.note
    }

    pub fn out_path(&self) -> &str {
        &self.out
    }

    pub fn set_out(&mut self, path: &str) {
        self.out = path.to_string();
    }

    /// Push the working vertices once with the current brush.
    pub fn push(&mut self) -> usize {
        let Some(vertices) = self.working.as_mut() else { return 0 };
        let center = ferrum_core::Vec3::from(self.center);
        let moved = stroke(vertices, center, self.radius, self.amount);
        if moved > 0 {
            if let Some(model) = &self.model {
                ferrum_asset::sculpt::repack_normals(vertices, &model.mesh.indices);
            }
        }
        self.note = format!("{moved} vertices moved");
        moved
    }

    /// Throw the working vertices away and start from the file again.
    pub fn reset(&mut self) {
        if let Some(original) = &self.original {
            self.working = Some(original.clone());
            self.note = "back to the file".to_string();
        }
    }

    /// The sculpted vertices as a mesh the exporter can take.
    fn sculpted_mesh(&self) -> Result<Mesh, String> {
        let model = self.model.as_ref().ok_or("load a model first")?;
        let working = self.working.as_ref().ok_or("no vertices loaded")?;
        Ok(model.mesh.with_vertices(working.clone()))
    }

    /// Put the sculpted vertices back into the asset cache so the viewport
    /// redraws the new shape at once, the way terrain paint swaps the ground.
    pub fn publish(&mut self, assets: &Assets) -> Result<(), String> {
        let Some(working) = self.working.as_ref() else { return Ok(()) };
        let made = assets.model_sculpted(&self.rel, working)?;
        self.note = format!("{} · {} vertices published", self.rel, made.mesh.vertices.len());
        Ok(())
    }

    /// Write the sculpted mesh out as a .glb.
    pub fn export(&mut self) -> Result<usize, String> {
        let mesh = self.sculpted_mesh()?;
        let glb = gltf_export::export(&mesh, &[]);
        let path = PathBuf::from(&self.out);
        std::fs::write(&path, &glb).map_err(|e| format!("{}: {e}", path.display()))?;
        self.note = format!("wrote {} ({} bytes)", path.display(), glb.len());
        Ok(glb.len())
    }
}

/// The content folder: the parent of `models/` when the file sits inside it.
fn guess_root(file: &Path) -> PathBuf {
    match file.parent().and_then(|p| p.file_name()) {
        Some(name) if name == "models" => {
            file.parent().and_then(Path::parent).unwrap_or(file.parent().unwrap_or(Path::new("."))).to_owned()
        }
        _ => file.parent().unwrap_or(Path::new(".")).to_owned(),
    }
}

/// The panel body: load, brush, push, reset, export.
impl MeshSculpt {
    /// One stroke at an explicit centre, the drag brush's entry point.
    pub fn push_at(&mut self, centre: ferrum_core::Vec3, radius: f32, amount: f32) -> usize {
        let Some(working) = &mut self.working else { return 0 };
        let moved = ferrum_asset::sculpt::stroke(working, centre, radius, amount);
        if moved > 0 {
            if let Some(model) = &self.model {
                ferrum_asset::sculpt::repack_normals(working, &model.mesh.indices);
            }
        }
        moved
    }

    /// Apply the stroke centres the viewport queued, one stroke each.
    pub fn drain(&mut self, points: &[ferrum_core::Vec3], radius: f32, amount: f32) -> usize {
        points.iter().map(|p| self.push_at(*p, radius, amount)).sum()
    }

    pub fn show(&mut self, ui: &mut Ui, viewport: &mut crate::viewport::Viewport, assets: &Assets) {
        ui.horizontal(|ui| {
            ui.label("model");
            ui.text_edit_singleline(&mut self.path);
            if ui.button("Load").clicked() {
                self.load();
            }
        });
        let mut center = self.center;
        let names = ["x", "y", "z"];
        for (i, name) in names.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(*name);
                ui.add(Slider::new(&mut center[i], -200.0..=200.0));
            });
        }
        self.center = center;
        ui.toggle_value(&mut viewport.mesh_sculpt_on, tr("Drag sculpt"));
        ui.add(Slider::new(&mut viewport.mesh_sculpt_radius, 1.0..=200.0).text("radius"));
        ui.add(Slider::new(&mut viewport.mesh_sculpt_amount, -100.0..=100.0).text("amount"));
        if !viewport.mesh_sculpt_points.is_empty() {
            let queued = viewport.mesh_sculpt_points.drain(..).collect::<Vec<_>>();
            let moved = self.drain(&queued, viewport.mesh_sculpt_radius, viewport.mesh_sculpt_amount);
            if let Err(error) = self.publish(assets) {
                self.note = error;
            } else {
                self.note = format!("{moved} vertices moved under the brush");
            }
        }
        ui.horizontal(|ui| {
            if ui.button("Push").clicked() {
                self.push();
                if let Err(error) = self.publish(assets) {
                    self.note = error;
                }
            }
            if ui.button("Reset").clicked() {
                self.reset();
            }
        });
        ui.horizontal(|ui| {
            ui.label("out");
            ui.text_edit_singleline(&mut self.out);
            if ui.button("Export .glb").clicked() {
                if let Err(error) = self.export() {
                    self.note = error;
                }
            }
        });
        ui.label(self.note.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desk() -> MeshSculpt {
        let mut desk = MeshSculpt::new();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join("games/rivet/content");
        desk.path = root.join("models/robot.ron").display().to_string();
        desk.load();
        assert!(desk.note().contains("vertices"), "{}", desk.note());
        desk
    }

    #[test]
    fn a_push_moves_vertices_and_a_reset_puts_them_back() {
        let mut desk = desk();
        let before = desk.working.clone().unwrap();
        let moved = desk.push();
        assert!(moved > 0, "the robot has vertices near its centre");
        let after = desk.working.clone().unwrap();
        assert_ne!(before, after, "the push must move something");
        desk.reset();
        assert_eq!(desk.working, Some(before), "reset restores the file");
    }

    #[test]
    fn exporting_carries_a_glb_of_the_sculpted_mesh() {
        let mut desk = desk();
        desk.push();
        let dir = std::env::temp_dir().join("mesh_sculpt_test");
        std::fs::create_dir_all(&dir).unwrap();
        desk.set_out(dir.join("sculpted.glb").display().to_string().as_str());
        let bytes = desk.export().expect("the export writes");
        assert!(bytes > 1000, "{bytes} bytes is too small");
        let file = std::fs::read(dir.join("sculpted.glb")).unwrap();
        assert_eq!(&file[0..4], b"glTF", "the file must be a .glb");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_queued_drag_stroke_moves_vertices_and_reset_puts_them_back() {
        let mut desk = desk();
        let before = desk.working.clone().unwrap();
        let centre = ferrum_core::Vec3::new(0.0, 0.0, 90.0);
        let moved = desk.drain(&[centre, centre], 200.0, 10.0);
        assert!(moved > 0, "the brush touched something: {moved}");
        assert!(desk.working.as_ref().unwrap() != &before, "the vertices moved");
        desk.reset();
        assert!(desk.working.as_ref().unwrap() == &before, "reset restores the file");
    }

    #[test]
    fn publishing_puts_the_sculpted_vertices_back_into_the_cache() {
        let mut desk = desk();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join("games/rivet/content");
        let assets = Assets::from_folder(&root);
        let before = assets.changes();
        let centre = ferrum_core::Vec3::new(0.0, 0.0, 90.0);
        let moved = desk.drain(&[centre], 200.0, 10.0);
        assert!(moved > 0, "the brush touched something: {moved}");
        desk.publish(&assets).expect("the swap goes through");
        assert!(assets.changes() > before, "the editor hears about the swap");
        let after = assets.model("models/robot.ron").expect("the cached model");
        let original = desk.original.as_ref().unwrap();
        assert!(after.mesh.vertices != *original, "the cache carries the sculpt");
    }
}
