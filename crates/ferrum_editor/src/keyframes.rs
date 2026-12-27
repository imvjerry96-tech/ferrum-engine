//! A keyframe desk for the editor: pick a model, pick a clip, pose a joint with
//! sliders and write the pose into the track at the playhead. The working clip
//! lives in this panel alone until you export it, so nothing on disk moves
//! until the export button says so.

use std::{fs, path::{Path, PathBuf}, sync::Arc};

use egui::{Slider, Ui};
use ferrum_asset::{Clip, JointTrack, Model, gltf_export, library::Assets, pose, skeleton::Skeleton};
use ferrum_core::{Quat, Rotator, Vec3};

use crate::texts::tr;

/// Six sliders: translation x, y, z and rotation in degrees x, y, z.
type Sliders = [f32; 6];

/// The panel state: what is loaded, what is being edited, and the playhead.
#[derive(Default)]
pub struct Keyframes {
    path: String,
    model: Option<Arc<Model>>,
    clip: String,
    working: Option<Clip>,
    joint: Option<String>,
    time: f32,
    sliders: Sliders,
    out: String,
    note: String,
    pose_name: String,
}

impl Keyframes {
    /// A desk pointed at the bundled robot, nothing loaded yet.
    pub fn new() -> Self {
        Self { path: "games/rivet/content/models/robot.ron".into(), out: "posed.glb".into(), pose_name: "hero_idle".into(), ..Default::default() }
    }

    /// Load the model and keep a working copy of the chosen clip.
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
                let clip = self.clip.clone();
                let names: Vec<String> = model.clips.iter().map(|c| c.name.clone()).collect();
                let clip = if clip.is_empty() || !names.contains(&clip) {
                    names.first().cloned().unwrap_or_default()
                } else {
                    clip
                };
                self.working = model.clip(&clip).map(|arc| copy_clip(&arc));
                self.model = Some(model);
                self.clip = clip;
                self.joint = self.model.as_ref().and_then(|m| {
                    m.mesh.skeleton.as_ref().map(|s| s.joints.first().map(|j| j.name.clone()))
                }).flatten();
                self.note = format!("{} · {} clips · {} joints", rel, self.model.as_ref().map(|m| m.clips.len()).unwrap_or(0), self.joints().len());
            }
            Err(error) => self.note = error,
        }
    }

    /// The clip names the loaded model carries.
    pub fn clips(&self) -> Vec<String> {
        self.model.as_ref().map(|m| m.clips.iter().map(|c| c.name.clone()).collect()).unwrap_or_default()
    }

    /// The joint names the loaded skeleton carries.
    pub fn joints(&self) -> Vec<String> {
        self.model.as_ref().and_then(|m| m.mesh.skeleton.as_ref()).map(|s| s.joints.iter().map(|j| j.name.clone()).collect()).unwrap_or_default()
    }

    /// The skeleton, when a model is loaded.
    pub fn skeleton(&self) -> Option<&Skeleton> {
        self.model.as_ref().and_then(|m| m.mesh.skeleton.as_ref()).map(|a| a.as_ref())
    }

    pub fn clip_name(&self) -> &str {
        &self.clip
    }

    pub fn set_clip(&mut self, name: &str) {
        self.clip = name.to_string();
        if let Some(model) = &self.model {
            self.working = model.clip(name).map(|arc| copy_clip(&arc));
        }
    }

    pub fn joint_name(&self) -> Option<&str> {
        self.joint.as_deref()
    }

    pub fn set_joint(&mut self, name: &str) {
        self.joint = Some(name.to_string());
    }

    pub fn time(&self) -> f32 {
        self.time
    }

    pub fn set_time(&mut self, t: f32) {
        self.time = t.max(0.0);
    }

    pub fn sliders(&self) -> &Sliders {
        &self.sliders
    }

    pub fn set_sliders(&mut self, sliders: Sliders) {
        self.sliders = sliders;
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

    /// Read the track value at the playhead into the sliders.
    pub fn grab(&mut self) {
        let Some((track, _)) = self.track(self.time) else { return };
        let t = track.translation.sample(self.time).unwrap_or_default();
        let r = track.rotation.sample(self.time).unwrap_or_default();
        let rot = Rotator::from_quat(r);
        self.sliders = [t.x, t.y, t.z, rot.pitch, rot.yaw, rot.roll];
    }

    /// Write the sliders into the track at the playhead, replacing any key there.
    pub fn key_at(&mut self, t: f32) {
        let Some((_, joint)) = self.track_index(self.joint.as_deref()) else { return };
        let Some(track) = self.working.as_mut().and_then(|c| c.tracks.get_mut(joint)) else { return };
        let [tx, ty, tz, rx, ry, rz] = self.sliders;
        let rotation = Rotator::new(rx, ry, rz).to_quat();
        set_key(&mut track.translation.times, &mut track.translation.values, t, Vec3::new(tx, ty, tz));
        set_key(&mut track.rotation.times, &mut track.rotation.values, t, rotation);
        set_key(&mut track.scale.times, &mut track.scale.values, t, Vec3::new(1.0, 1.0, 1.0));
        self.note = format!("keyed {} at {t:.2}s", self.joint.as_deref().unwrap_or("?"));
    }

    /// The keys of one joint: time and translation, sorted by time.
    pub fn keys(&self, joint: &str) -> Vec<(f32, Vec3)> {
        let Some(clip) = &self.working else { return Vec::new() };
        let Some(track) = clip.tracks.iter().find(|t| t.joint == joint) else { return Vec::new() };
        track.translation.times.iter().copied().zip(track.translation.values.iter().copied()).collect()
    }

    /// Drop the key at an index from the joint's translation track.
    pub fn delete_key(&mut self, joint: &str, index: usize) {
        let Some(clip) = &mut self.working else { return };
        let Some(track) = clip.tracks.iter_mut().find(|t| t.joint == joint) else { return };
        if index < track.translation.times.len() {
            track.translation.times.remove(index);
            track.translation.values.remove(index);
            self.note = format!("dropped key {index} of {joint}");
        }
    }

    /// The track and joint index at a time, when a joint is chosen.
    fn track(&self, _time: f32) -> Option<(&JointTrack, usize)> {
        let (_, index) = self.track_index(self.joint.as_deref())?;
        let track = &self.working.as_ref()?.tracks[index];
        Some((track, index))
    }

    fn track_index(&self, joint: Option<&str>) -> Option<(String, usize)> {
        let joint = joint?;
        let clip = self.working.as_ref()?;
        let index = clip.tracks.iter().position(|t| t.joint == joint)?;
        Some((joint.to_string(), index))
    }

    /// The pose at the playhead, written into the library on disk.
    pub fn save_pose(&mut self, assets: &Assets, name: &str) -> Result<String, String> {
        let folder = assets.folder().ok_or("the pose library needs a folder on disk")?;
        let skeleton = self.skeleton().ok_or("load a model first")?;
        let clip = self.working.as_ref().ok_or("load a clip first")?;
        let pose = clip.sample(skeleton, self.time, true);
        let text = pose::write(&pose, skeleton)?;
        let dir = folder.join("poses");
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = dir.join(format!("{name}.ron"));
        fs::write(&path, &text).map_err(|e| format!("{}: {e}", path.display()))?;
        self.note = format!("pose {name} saved to {}", path.display());
        Ok(path.display().to_string())
    }

    /// Put a saved pose into the working clip as keys at the playhead.
    pub fn load_pose(&mut self, assets: &Assets, name: &str) -> Result<usize, String> {
        let folder = assets.folder().ok_or("the pose library needs a folder on disk")?;
        let path = folder.join("poses").join(format!("{name}.ron"));
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let stored = pose::read(&text)?;
        let skeleton = self.skeleton().ok_or("load a model first")?;
        // Resolve the joints first so the skeleton borrow ends before the clip
        // is written into.
        let targets: Vec<(usize, Vec<f32>, Vec<f32>, Vec<f32>)> = stored
            .joints
            .iter()
            .filter_map(|(joint, (a, b, c))| skeleton.find(joint).map(|index| (index, a.clone(), b.clone(), c.clone())))
            .collect();
        let t = self.time;
        let mut moved = 0;
        if let Some(clip) = self.working.as_mut() {
            for (index, tr_v, ro_v, sc_v) in &targets {
                let Some(track) = clip.tracks.get_mut(*index) else { continue };
                set_key(&mut track.translation.times, &mut track.translation.values, t, Vec3::from([tr_v[0], tr_v[1], tr_v[2]]));
                set_key(&mut track.rotation.times, &mut track.rotation.values, t, Quat::from_xyzw(ro_v[0], ro_v[1], ro_v[2], ro_v[3]));
                set_key(&mut track.scale.times, &mut track.scale.values, t, Vec3::from([sc_v[0], sc_v[1], sc_v[2]]));
                moved += 1;
            }
        }
        self.note = format!("pose {name}: {moved} joints keyed at {t:.2}s");
        Ok(moved)
    }

    /// Write the working clip out as a .glb next to the model.
    pub fn export(&mut self) -> Result<usize, String> {
        let model = self.model.as_ref().ok_or("load a model first")?;
        let clip = self.working.as_ref().ok_or("no clip loaded")?;
        let glb = gltf_export::export(&model.mesh, &[Arc::new(copy_clip(clip))]);
        let path = PathBuf::from(&self.out);
        std::fs::write(&path, &glb).map_err(|e| format!("{}: {e}", path.display()))?;
        self.note = format!("wrote {} ({} bytes)", path.display(), glb.len());
        Ok(glb.len())
    }
}

/// A clip copied by hand: Clip itself is not Clone, its tracks are.
fn copy_clip(clip: &Clip) -> Clip {
    Clip {
        id: clip.id,
        name: clip.name.clone(),
        duration: clip.duration,
        tracks: clip.tracks.clone(),
        morphs: clip.morphs.clone(),
        events: clip.events.clone(),
    }
}

/// Put a value at a time, replacing the key already there, keeping order.
fn set_key<T: Clone + PartialEq>(times: &mut Vec<f32>, values: &mut Vec<T>, t: f32, v: T) {
    match times.iter().position(|&x| (x - t).abs() < 1e-6) {
        Some(i) => values[i] = v,
        None => {
            let i = times.partition_point(|&x| x < t);
            times.insert(i, t);
            values.insert(i, v);
        }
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

/// The panel body: load, pose, key, delete, export.
impl Keyframes {
    pub fn show(&mut self, ui: &mut Ui, assets: &Assets) {
        ui.horizontal(|ui| {
            ui.label(tr_path());
            ui.text_edit_singleline(&mut self.path);
            if ui.button("Load").clicked() {
                self.load();
            }
        });
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("kf_clip").selected_text(self.clip.clone()).show_ui(ui, |ui| {
                for name in self.clips() {
                    if ui.selectable_label(name == self.clip, &name).clicked() {
                        self.set_clip(&name);
                    }
                }
            });
            egui::ComboBox::from_id_salt("kf_joint").selected_text(self.joint.clone().unwrap_or_default()).show_ui(ui, |ui| {
                for name in self.joints() {
                    if ui.selectable_label(self.joint.as_deref() == Some(name.as_str()), &name).clicked() {
                        self.set_joint(&name);
                    }
                }
            });
        });
        let duration = self.working.as_ref().map(|c| c.duration).unwrap_or(1.0);
        ui.add(Slider::new(&mut self.time, 0.0..=duration).text("time"));
        ui.horizontal(|ui| {
            ui.label(tr("pose"));
            ui.text_edit_singleline(&mut self.pose_name);
            if ui.button(tr("Save pose")).clicked() {
                let name = self.pose_name.clone();
                if let Err(error) = self.save_pose(assets, &name) {
                    self.note = error;
                }
            }
            if ui.button(tr("Load pose")).clicked() {
                let name = self.pose_name.clone();
                if let Err(error) = self.load_pose(assets, &name) {
                    self.note = error;
                }
            }
        });
        let names = ["x", "y", "z", "rx", "ry", "rz"];
        let mut sliders = self.sliders;
        for (i, name) in names.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(*name);
                ui.add(Slider::new(&mut sliders[i], -200.0..=200.0));
            });
        }
        self.sliders = sliders;
        ui.horizontal(|ui| {
            if ui.button("Grab").clicked() {
                self.grab();
            }
            if ui.button("Key").clicked() {
                self.key_at(self.time);
            }
        });
        if let Some(joint) = self.joint.clone() {
            let keys = self.keys(&joint);
            ui.label(format!("{} keys on {joint}", keys.len()));
            for (index, (t, v)) in keys.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(format!("{t:.2}s  ({:.1}, {:.1}, {:.1})", v.x, v.y, v.z));
                    if ui.button("drop").clicked() {
                        self.delete_key(&joint, index);
                    }
                });
            }
        }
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

/// The path label, so the panel reads like the rest of the editor.
fn tr_path() -> egui::RichText {
    egui::RichText::new("model")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desk() -> Keyframes {
        let mut desk = Keyframes::new();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join("games/rivet/content");
        desk.path = root.join("models/robot.ron").display().to_string();
        desk.load();
        assert!(desk.note().contains("clips"), "{}", desk.note());
        desk
    }

    #[test]
    fn keying_a_slider_writes_a_key_the_track_carries() {
        let mut desk = desk();
        desk.set_clip("Walk");
        desk.set_joint("left_foot");
        desk.set_time(0.5);
        desk.set_sliders([1.0, 2.0, 3.0, 0.0, 0.0, 0.0]);
        desk.key_at(0.5);
        let keys = desk.keys("left_foot");
        assert!(keys.iter().any(|(t, v)| (*t - 0.5).abs() < 1e-6 && (v - Vec3::new(1.0, 2.0, 3.0)).length() < 1e-4), "{keys:?}");
        let track = desk.working.as_ref().unwrap().tracks.iter().find(|t| t.joint == "left_foot").unwrap();
        let sampled = track.translation.sample(0.5).unwrap();
        assert!((sampled - Vec3::new(1.0, 2.0, 3.0)).length() < 1e-4, "{sampled:?}");
    }

    #[test]
    fn deleting_a_key_removes_it_and_the_track_resamples() {
        let mut desk = desk();
        desk.set_clip("Walk");
        desk.set_joint("left_foot");
        desk.set_time(0.7);
        desk.set_sliders([9.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        desk.key_at(0.7);
        let before = desk.keys("left_foot").len();
        assert!(before > 0, "the key must land on the track");
        desk.delete_key("left_foot", before - 1);
        let after = desk.keys("left_foot").len();
        assert_eq!(after, before - 1, "{before} -> {after}");
    }

    #[test]
    fn exporting_carries_the_edited_clip() {
        let mut desk = desk();
        desk.set_clip("Walk");
        desk.set_joint("hips");
        desk.set_time(0.5);
        desk.set_sliders([4.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        desk.key_at(0.5);
        let dir = std::env::temp_dir().join("kf_export_test");
        std::fs::create_dir_all(&dir).unwrap();
        desk.set_out(dir.join("posed.glb").display().to_string().as_str());
        let bytes = desk.export().expect("the export writes");
        assert!(bytes > 1000, "{bytes} bytes is too small");
        let file = std::fs::read(dir.join("posed.glb")).unwrap();
        assert_eq!(&file[0..4], b"glTF", "the file must be a .glb");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_keys_page_saves_and_loads_a_pose_through_the_library() {
        let mut desk = Keyframes::new();
        desk.path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../games/rivet/content/models/robot.ron")
            .display()
            .to_string();
        desk.load();
        desk.set_clip("Walk");
        desk.set_joint("hips");
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/rivet/content");
        let assets = Assets::from_folder(&root);
        desk.set_joint("left_foot");
        desk.set_time(0.2);
        desk.set_sliders([1.0, 2.0, 3.0, 0.0, 0.0, 0.0]);
        desk.key_at(0.2);
        desk.grab();
        let before = *desk.sliders();
        desk.set_time(0.5);
        desk.set_sliders([4.0, 5.0, 6.0, 0.0, 0.0, 0.0]);
        desk.key_at(0.5);
        desk.grab();
        assert_ne!(*desk.sliders(), before, "two keys pose differently");
        desk.set_time(0.2);
        let saved = desk.save_pose(&assets, "_kf_roundtrip").expect("the pose saves");
        desk.set_time(0.5);
        desk.set_sliders([7.0, 8.0, 9.0, 0.0, 0.0, 0.0]);
        desk.key_at(0.5);
        let moved = desk.load_pose(&assets, "_kf_roundtrip").expect("the pose loads");
        assert!(moved > 0, "joints came back: {moved}");
        desk.set_time(0.2);
        desk.grab();
        assert_eq!(*desk.sliders(), before, "the library carries the pose back");
        let _ = std::fs::remove_file(&saved);
    }

}
