//! Which files every shader is made of.

use std::{collections::HashSet, fmt::Write};

use ferrum_asset::{Effect, Material};

const COMMON: &str = include_str!("shaders/common.wgsl");
const DEVELOP: &str = include_str!("shaders/develop.wgsl");
const SKY_SAMPLING: &str = include_str!("shaders/sky_sampling.wgsl");
const BRDF: &str = include_str!("shaders/brdf.wgsl");
const GEOMETRY: &str = include_str!("shaders/geometry.wgsl");
const SURFACE: &str = include_str!("shaders/surface.wgsl");
const RAYS: &str = include_str!("shaders/rays.wgsl");
const ENABLE_RAYS: &str = "enable wgpu_ray_query;\n";
const ENABLE_ARRAYS: &str = "enable wgpu_binding_array;\n";
const LIGHT: &str = include_str!("shaders/light.wgsl");
const LIGHTING: &str = include_str!("shaders/lighting.wgsl");
const FOG: &str = include_str!("shaders/fog.wgsl");
const FOG_IN_VIEW: &str = include_str!("shaders/fog_in_view.wgsl");
const NO_RAYS: &str = include_str!("shaders/no_rays.wgsl");

pub(crate) fn sky() -> String {
    [COMMON, SKY_SAMPLING, include_str!("shaders/sky.wgsl")].concat()
}

pub(crate) fn brdf_table() -> String {
    [COMMON, BRDF, include_str!("shaders/brdf_table.wgsl")].concat()
}

pub(crate) fn cull() -> String {
    [COMMON, GEOMETRY, include_str!("shaders/cull.wgsl")].concat()
}

pub(crate) fn pyramid() -> String {
    [COMMON, include_str!("shaders/pyramid.wgsl")].concat()
}

pub(crate) fn skinning() -> String {
    [COMMON, GEOMETRY, include_str!("shaders/skinning.wgsl")].concat()
}

pub(crate) fn occlusion() -> String {
    [COMMON, include_str!("shaders/ambient_occlusion.wgsl")].concat()
}

pub(crate) fn denoise() -> String {
    [COMMON, include_str!("shaders/denoise.wgsl")].concat()
}

pub(crate) fn lighting_without_rays() -> String {
    [COMMON, SKY_SAMPLING, BRDF, NO_RAYS, LIGHT, FOG_IN_VIEW, LIGHTING].concat()
}

pub(crate) fn taa() -> String {
    [COMMON, include_str!("shaders/taa.wgsl")].concat()
}

pub(crate) fn bloom() -> String {
    [COMMON, include_str!("shaders/bloom.wgsl")].concat()
}

pub(crate) fn final_image() -> String {
    [COMMON, DEVELOP, include_str!("shaders/final.wgsl")].concat()
}

pub(crate) fn outline() -> String {
    [COMMON, GEOMETRY, include_str!("shaders/outline.wgsl")].concat()
}

pub(crate) fn interface() -> String {
    [COMMON, DEVELOP, include_str!("shaders/interface.wgsl")].concat()
}

const PARTICLES: &str = include_str!("shaders/particles.wgsl");
const PARTICLE_JOBS: &str = include_str!("shaders/particle_jobs.wgsl");
const PARTICLE_LOOK: &str = include_str!("shaders/particle_look.wgsl");
const PARTICLE_MOVE: &str = include_str!("shaders/particle_move.wgsl");
const TRACED_IMAGE: &str = include_str!("shaders/traced_image.wgsl");

/// `custom` is made by [`custom_updates`].
pub(crate) fn particle_move_without_rays(custom: &str) -> String {
    let touch = include_str!("shaders/particle_touch_depth.wgsl");
    [COMMON, PARTICLES, PARTICLE_JOBS, custom, PARTICLE_MOVE, touch].concat()
}

pub(crate) fn particle_models() -> String {
    let last = include_str!("shaders/particle_models.wgsl");
    [COMMON, GEOMETRY, PARTICLES, PARTICLE_JOBS, PARTICLE_LOOK, last].concat()
}

pub(crate) fn particle_sort() -> String {
    include_str!("shaders/particle_sort.wgsl").to_owned()
}

/// Shaders that look at materials.
#[derive(Clone)]
pub(crate) struct Materials {
    /// The hardware can choose between many pictures.
    pub pictures: bool,
    /// Made by [`custom_surfaces`].
    pub custom: String,
}

impl Materials {
    fn pictures(&self) -> [&'static str; 2] {
        if self.pictures {
            [ENABLE_ARRAYS, include_str!("shaders/textures.wgsl")]
        } else {
            ["", include_str!("shaders/no_textures.wgsl")]
        }
    }

    pub fn raster(&self) -> String {
        let [enable, pictures] = self.pictures();
        [enable, COMMON, GEOMETRY, pictures, include_str!("shaders/raster.wgsl")].concat()
    }

    pub fn resolve(&self) -> String {
        let [enable, pictures] = self.pictures();
        let last = include_str!("shaders/resolve.wgsl");
        [enable, COMMON, BRDF, GEOMETRY, pictures, SURFACE, &self.custom, last].concat()
    }

    pub fn indirect(&self) -> String {
        self.with_rays(&[include_str!("shaders/indirect.wgsl")])
    }

    pub fn lighting(&self) -> String {
        self.with_rays(&["@group(1) @binding(14) var scene: acceleration_structure;\n", LIGHT, FOG_IN_VIEW, LIGHTING])
    }

    /// Things that let light through. `two_sources` is about blending.
    pub fn translucent(&self, rays: bool, two_sources: bool) -> String {
        let [enable, pictures] = self.pictures();
        let last = include_str!("shaders/translucent.wgsl");
        let blend = blending(two_sources);
        if rays {
            let scene = "@group(1) @binding(10) var scene: acceleration_structure;\n";
            let shader = self.with_rays(&[scene, LIGHT, FOG_IN_VIEW, TRACED_IMAGE, blend[1], last]);
            return blend[0].to_owned() + &shader;
        }
        let shared = [blend[0], enable, COMMON, SKY_SAMPLING, BRDF, GEOMETRY, pictures, SURFACE, &self.custom];
        shared.concat() + &[NO_RAYS, LIGHT, FOG_IN_VIEW, blend[1], last].concat()
    }

    pub fn particle_move(&self, custom: &str) -> String {
        let touch = include_str!("shaders/particle_touch_rays.wgsl");
        // Materials only matter for the holes in fences and leaves.
        let plain = Self { pictures: self.pictures, custom: custom_surfaces([]) };
        let sky = "@group(1) @binding(5) var sky_view: texture_2d<f32>;\n@group(1) @binding(6) var<storage, read> sky_light: SkyLight;\n";
        plain.with_rays(&[sky, PARTICLES, PARTICLE_JOBS, custom, PARTICLE_MOVE, touch])
    }

    pub fn particle_list(&self, rays: bool) -> String {
        let last = include_str!("shaders/particle_list.wgsl");
        let shared = [PARTICLES, PARTICLE_JOBS, PARTICLE_LOOK, LIGHT];
        if rays {
            let scene = "@group(1) @binding(11) var scene: acceleration_structure;\n";
            let plain = Self { pictures: self.pictures, custom: custom_surfaces([]) };
            return plain.with_rays(&[scene, &shared.concat(), TRACED_IMAGE, last]);
        }
        [COMMON, SKY_SAMPLING, BRDF, NO_RAYS, &shared.concat(), "@group(1) @binding(11) var depth_buffer: texture_depth_2d;\n", last].concat()
    }

    pub fn particle_draw(&self, two_sources: bool) -> String {
        let [enable, pictures] = self.pictures();
        let blend = blending(two_sources);
        let last = include_str!("shaders/particle_draw.wgsl");
        let shared = [blend[0], enable, COMMON, SKY_SAMPLING, BRDF, NO_RAYS, LIGHT, FOG_IN_VIEW, pictures, blend[1]];
        shared.concat() + &[PARTICLES, PARTICLE_LOOK, last].concat()
    }

    pub fn fog(&self, rays: bool) -> String {
        if rays {
            let scene = "@group(1) @binding(7) var scene: acceleration_structure;\n";
            let plain = Self { pictures: self.pictures, custom: custom_surfaces([]) };
            return plain.with_rays(&[scene, LIGHT, FOG]);
        }
        [COMMON, SKY_SAMPLING, BRDF, NO_RAYS, LIGHT, FOG, "@group(1) @binding(7) var depth_buffer: texture_depth_2d;\n"].concat()
    }

    fn with_rays(&self, last: &[&str]) -> String {
        let [enable, pictures] = self.pictures();
        let shared = [ENABLE_RAYS, enable, COMMON, SKY_SAMPLING, BRDF, GEOMETRY, pictures, SURFACE, &self.custom, RAYS];
        shared.concat() + &last.concat()
    }
}

/// What a shader needs for blending, and how it hands over its result.
fn blending(two_sources: bool) -> [&'static str; 2] {
    if two_sources {
        ["enable dual_source_blending;\n", include_str!("shaders/blend_two.wgsl")]
    } else {
        ["", include_str!("shaders/blend_one.wgsl")]
    }
}

/// Joins the code of materials into one function that picks by number.
pub(crate) fn custom_surfaces<'a>(codes: impl IntoIterator<Item = (u32, &'a str)>) -> String {
    join(codes, "surface(s, place)", "custom_surface(number: u32, s: Surface, place: Place) -> Surface", "s")
}

/// The same for the code of particles.
pub(crate) fn custom_updates<'a>(codes: impl IntoIterator<Item = (u32, &'a str)>) -> String {
    let head = "custom_update(number: u32, p: Particle, e: Emitter, dt: f32) -> Particle";
    join(codes, "update(p, e, dt)", head, "p")
}

fn join<'a>(codes: impl IntoIterator<Item = (u32, &'a str)>, call: &str, head: &str, default: &str) -> String {
    let (mut functions, mut cases) = (String::new(), String::new());
    let (name, arguments) = call.split_once('(').unwrap_or((call, ")"));
    for (number, code) in codes {
        let suffix = format!("_m{number}");
        functions += &rename(code, &suffix);
        functions.push('\n');
        let _ = writeln!(cases, "        case {number}u: {{ return {name}{suffix}({arguments}; }}");
    }
    format!(
        "{functions}fn {head} {{\n    switch number {{\n{cases}        default: {{ return {default}; }}\n    }}\n}}\n"
    )
}

/// Adds a suffix to every name that the code declares, so that code from
/// different files fits into one shader.
fn rename(code: &str, suffix: &str) -> String {
    let words = words(code);
    let mut declared = HashSet::new();
    for pair in words.windows(2) {
        if matches!(pair[0].1, "fn" | "struct" | "const" | "alias" | "override") {
            declared.insert(pair[1].1);
        }
    }
    let mut out = String::with_capacity(code.len() * 2);
    let mut end = 0;
    for (at, word) in words {
        out += &code[end..at];
        end = at + word.len();
        out += word;
        // Fields of a struct may share their name with a function.
        if declared.contains(word) && !code[..at].ends_with('.') {
            out += suffix;
        }
    }
    out + &code[end..]
}

/// All words of some code with their places, without those in comments.
fn words(code: &str) -> Vec<(usize, &str)> {
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut words = Vec::new();
    let mut at = 0;
    while let Some(c) = code[at..].chars().next() {
        let rest = &code[at..];
        at += if rest.starts_with("//") {
            rest.find('\n').unwrap_or(rest.len())
        } else if rest.starts_with("/*") {
            rest.find("*/").map_or(rest.len(), |end| end + 2)
        } else if is_word(c) {
            let len = rest.find(|c| !is_word(c)).unwrap_or(rest.len());
            words.push((at, &rest[..len]));
            len
        } else {
            c.len_utf8()
        };
    }
    words
}

/// Looks for mistakes without a graphics card. Errors name the line.
/// The same for code that belongs to a material.
pub(crate) fn check_surface(code: &str) -> Result<(), String> {
    check(&Materials { pictures: false, custom: custom_surfaces([(1, code)]) }.resolve())
}

/// The same for code that belongs to an emitter.
pub(crate) fn check_update(code: &str) -> Result<(), String> {
    check(&particle_move_without_rays(&custom_updates([(1, code)])))
}

/// Says what is wrong with the shaders of a material, if it has any.
pub fn check_material(material: &Material) -> Result<(), String> {
    material.shader.as_deref().map_or(Ok(()), check_surface)
}

/// Says what is wrong with the shaders of an effect, if it has any.
pub fn check_effect(effect: &Effect) -> Result<(), String> {
    effect.emitters.iter().filter_map(|emitter| emitter.shader.as_deref()).try_for_each(check_update)
}

fn check(source: &str) -> Result<(), String> {
    use wgpu::naga::{front::wgsl, valid};
    let mut parser = wgsl::Frontend::new();
    parser.set_options(wgsl::Options { capabilities: valid::Capabilities::all(), ..wgsl::Options::new() });
    let module = parser.parse(source).map_err(|e| e.emit_to_string(source))?;
    let mut validator = valid::Validator::new(valid::ValidationFlags::all(), valid::Capabilities::all());
    validator.validate(&module).map(|_| ()).map_err(|e| e.emit_to_string(source))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs no graphics card, and names the line that is wrong.
    #[test]
    fn shaders_are_valid() {
        let rich = Materials { pictures: true, custom: custom_surfaces([(1, WAVES), (2, WAVES)]) };
        let poor = Materials { pictures: false, custom: custom_surfaces([]) };
        let shaders = [
            ("sky", sky()),
            ("BRDF table", brdf_table()),
            ("culling", cull()),
            ("depth pyramid", pyramid()),
            ("skinning", skinning()),
            ("raster", rich.raster()),
            ("raster without pictures", poor.raster()),
            ("resolve", rich.resolve()),
            ("resolve without pictures", poor.resolve()),
            ("ambient occlusion", occlusion()),
            ("indirect light", rich.indirect()),
            ("indirect light without pictures", poor.indirect()),
            ("denoise", denoise()),
            ("lighting", rich.lighting()),
            ("lighting without rays", lighting_without_rays()),
            ("fog", rich.fog(true)),
            ("fog without rays", poor.fog(false)),
            ("see-through surfaces", rich.translucent(true, true)),
            ("see-through surfaces on simple hardware", poor.translucent(false, false)),
            ("moving particles", rich.particle_move(&custom_updates([(1, SPIRAL), (2, SPIRAL)]))),
            ("moving particles without rays", particle_move_without_rays(&custom_updates([]))),
            ("particle models", particle_models()),
            ("light of particles", rich.particle_list(true)),
            ("light of particles without rays", poor.particle_list(false)),
            ("sorting particles", particle_sort()),
            ("drawing particles", rich.particle_draw(true)),
            ("drawing particles on simple hardware", poor.particle_draw(false)),
            ("temporal anti-aliasing", taa()),
            ("bloom", bloom()),
            ("final image", final_image()),
            ("outlines", outline()),
        ];
        let problems: String = shaders
            .iter()
            .filter_map(|(name, source)| check(source).err().map(|error| format!("--- {name}\n{error}\n")))
            .collect();
        assert!(problems.is_empty(), "{problems}");
    }

    const SPIRAL: &str = "
        fn update(p: Particle, e: Emitter, dt: f32) -> Particle {
            var out = p;
            out.velocity += cross(p.velocity, vec3f(0.0, 0.0, 1.0)) * dt * e.parameters[0].x;
            return out;
        }
    ";

    const WAVES: &str = "
        const SPEED = 2.0;
        // The fn below shares its name with a field.
        fn color(x: f32) -> vec3f { return vec3f(x, 0.0, 1.0 - x); }
        fn surface(s: Surface, place: Place) -> Surface {
            var out = s;
            out.color = s.color * color(fract(place.uv.x + place.time * SPEED));
            return out;
        }
    ";

    #[test]
    fn code_of_materials_is_renamed() {
        let renamed = rename(WAVES, "_m7");
        assert!(renamed.contains("fn color_m7(x: f32)") && renamed.contains("s.color * color_m7(fract("), "{renamed}");
        assert!(renamed.contains("const SPEED_m7") && renamed.contains("// The fn below"), "{renamed}");
        assert!(renamed.contains("fn surface_m7(s: Surface, place: Place) -> Surface {"), "{renamed}");
    }

    #[test]
    fn mistakes_name_their_line() {
        let wrong = "fn surface(s: Surface, place: Place) -> Surface {\n    return s.colour;\n}\n";
        let materials = Materials { pictures: false, custom: custom_surfaces([(1, wrong)]) };
        let error = check(&materials.resolve()).unwrap_err();
        assert!(error.contains("colour"), "{error}");
    }
}
