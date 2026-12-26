//! What surfaces look like.

use std::{
    fmt,
    sync::{Arc, LazyLock},
};

use ferrum_core::{Vec2, Vec3, Vec4};
use serde::Deserialize;

use crate::{AssetId, Texture, TextureSet, formula::hex_color};

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
pub enum Blend {
    #[default]
    Opaque,
    /// Pixels are there or not, as in leaves and fences.
    Masked,
    /// Glass, water, smoke.
    Translucent,
}

/// How pictures are laid over a surface.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
pub enum Mapping {
    /// By the texture coordinates of the mesh, repeated this many times.
    Uv { repeat: (f32, f32) },
    /// By the place in the world, repeating every `size` centimetres. Boxes of
    /// any size get bricks of the same size.
    World { size: f32 },
}

impl Default for Mapping {
    fn default() -> Self {
        Self::Uv { repeat: (1.0, 1.0) }
    }
}

/// Several materials that share one surface, like the grass, rock and sand of
/// a landscape. Where two meet, the one that stands out higher covers the other.
#[derive(Clone)]
pub struct Layers {
    /// Up to [`MAX_LAYERS`], all laid over the world.
    pub materials: Vec<Arc<Material>>,
    /// How much there is of each: four to a picture that covers all of the
    /// surface once.
    pub weights: [Option<Arc<Texture>>; 2],
    /// Which way the ground faces (x and y), and how much light gets there.
    pub shape: Option<Arc<Texture>>,
}

pub const MAX_LAYERS: usize = 8;

pub struct Material {
    pub id: AssetId,
    pub name: String,
    /// Multiplied with the picture. The fourth number is opacity.
    pub base_color: Vec4,
    pub metallic: f32,
    pub roughness: f32,
    /// Light given off, in the same unit as the light of the sun and lamps.
    pub emissive: Vec3,
    /// How bright a side that faces away from the light is, compared to the one
    /// that faces it. Leaves have about 0.5.
    pub thin: f32,
    /// How much light wraps around the edge of the terminator. Skin has about
    /// 0.7; everything else keeps a flat cut at 0.
    pub wrap: f32,
    /// How far, in cm, wind moves a point one metre above the ground.
    pub sway: f32,
    /// How much patches a few metres wide differ in colour, from 0 to 1. Hides
    /// that pictures repeat on large surfaces.
    pub variation: f32,
    pub normal_strength: f32,
    /// How deep hollows in the pictures look, compared to what the pictures say.
    /// 0 for flat pictures with nothing but light and shade.
    pub depth: f32,
    pub textures: TextureSet,
    pub blend: Blend,
    pub two_sided: bool,
    pub mapping: Mapping,
    /// Bends light passing through; 1 for none, 1.33 for water, 1.5 for glass.
    pub refraction: f32,
    /// How far light gets, in cm, until it has taken on the colour. Zero is for
    /// things as thin as a window, water has a few metres.
    pub absorption: f32,
    /// WGSL code with a function `surface` that can change everything above.
    pub shader: Option<Arc<str>>,
    /// Numbers for the shader.
    pub parameters: [f32; 8],
    /// Takes the place of the colours and textures above.
    pub layers: Option<Layers>,
    /// What it is made of, such as `stone` or `grass`. Tells sounds and effects
    /// what a step on it is like.
    pub surface: String,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            id: AssetId::new(),
            name: "plain".to_owned(),
            base_color: Vec4::ONE,
            metallic: 0.0,
            roughness: 0.6,
            emissive: Vec3::ZERO,
            thin: 0.0,
            wrap: 0.0,
            sway: 0.0,
            variation: 0.0,
            normal_strength: 1.0,
            depth: 1.0,
            textures: TextureSet::default(),
            blend: Blend::Opaque,
            two_sided: false,
            mapping: Mapping::default(),
            refraction: 1.0,
            absorption: 0.0,
            shader: None,
            parameters: [0.0; 8],
            layers: None,
            surface: String::new(),
        }
    }
}

impl fmt::Debug for Material {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Material({})", self.name)
    }
}

impl Material {
    /// Leaves colour, metalness and roughness to the object that uses it.
    pub fn plain() -> Arc<Self> {
        static PLAIN: LazyLock<Arc<Material>> = LazyLock::new(Arc::default);
        PLAIN.clone()
    }

    pub fn is_plain(&self) -> bool {
        self.id == Self::plain().id
    }

    pub fn uv_scale(&self) -> Vec2 {
        match self.mapping {
            Mapping::Uv { repeat } => repeat.into(),
            Mapping::World { size } => Vec2::splat(1.0 / size.max(0.1)),
        }
    }
}

/// A colour in a text file: `"#a0b0c0"` as on the web, or three linear numbers.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum ColorText {
    Linear(f32, f32, f32),
    Web(String),
}

impl ColorText {
    pub fn to_vec3(&self) -> Result<Vec3, String> {
        match self {
            Self::Linear(r, g, b) => Ok(Vec3::new(*r, *g, *b)),
            Self::Web(text) => {
                hex_color(text).map(Vec3::from).ok_or_else(|| format!("colours look like #a0b0c0, not {text}"))
            }
        }
    }
}

/// A material as written in a `.ron` file. Everything has a default.
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MaterialText {
    pub base_color: ColorText,
    pub opacity: f32,
    /// Default 0, or 1 when a texture says where the metal is.
    pub metallic: Option<f32>,
    /// Default 0.6, or 1 when a texture says how rough places are.
    pub roughness: Option<f32>,
    pub emissive: ColorText,
    pub emissive_strength: f32,
    pub thin: f32,
    pub wrap: f32,
    pub sway: f32,
    pub variation: f32,
    pub normal_strength: f32,
    pub depth: f32,
    /// A file with formulas that paints all pictures at once.
    pub texture: Option<String>,
    pub color_map: Option<String>,
    pub normal_map: Option<String>,
    /// Occlusion, roughness and metalness in red, green and blue, as in glTF.
    pub surface_map: Option<String>,
    pub emissive_map: Option<String>,
    pub blend: Blend,
    pub two_sided: bool,
    pub mapping: Mapping,
    pub refraction: f32,
    pub absorption: f32,
    /// A WGSL file with a function `surface`.
    pub shader: Option<String>,
    pub parameters: Vec<f32>,
    /// What it is made of. Any name that sounds and effects ask for.
    pub surface: String,
}

impl Default for MaterialText {
    fn default() -> Self {
        Self {
            base_color: ColorText::Linear(1.0, 1.0, 1.0),
            opacity: 1.0,
            metallic: None,
            roughness: None,
            emissive: ColorText::Linear(0.0, 0.0, 0.0),
            emissive_strength: 1.0,
            thin: 0.0,
            wrap: 0.0,
            sway: 0.0,
            variation: 0.0,
            normal_strength: 1.0,
            depth: 1.0,
            texture: None,
            color_map: None,
            normal_map: None,
            surface_map: None,
            emissive_map: None,
            blend: Blend::Opaque,
            two_sided: false,
            mapping: Mapping::default(),
            refraction: 1.0,
            absorption: 0.0,
            shader: None,
            parameters: Vec::new(),
            surface: String::new(),
        }
    }
}

/// Image files that become one of the pictures of a surface.
#[derive(Clone, Copy, Debug)]
pub enum Map<'a> {
    Colors(&'a str),
    Normals(&'a str),
    /// What is not colour or direction. Follows from the normals, too.
    Surface(Option<&'a str>, Option<&'a str>),
}

impl MaterialText {
    /// `paint` loads a file of formulas, `picture` images, `read` a text file.
    pub fn build(
        &self,
        name: &str,
        paint: impl Fn(&str) -> Result<TextureSet, String>,
        picture: impl Fn(Map) -> Result<Arc<Texture>, String>,
        read: impl Fn(&str) -> Result<String, String>,
    ) -> Result<Material, String> {
        let mut textures = self.texture.as_deref().map(paint).transpose()?.unwrap_or_default();
        let mapped = textures.surface.is_some() || self.surface_map.is_some();
        let (normal, surface) = (self.normal_map.as_deref(), self.surface_map.as_deref());
        for (map, slot) in [
            (self.color_map.as_deref().map(Map::Colors), &mut textures.color),
            (normal.map(Map::Normals), &mut textures.normal),
            ((normal.or(surface).is_some()).then_some(Map::Surface(surface, normal)), &mut textures.surface),
            (self.emissive_map.as_deref().map(Map::Colors), &mut textures.emissive),
        ] {
            if let Some(map) = map {
                *slot = Some(picture(map)?);
            }
        }
        if normal.is_some() {
            // The heights belonged to the normals that were painted.
            (textures.height, textures.relief) = (None, 0.0);
        }
        if self.parameters.len() > 8 {
            return Err(format!("a shader takes up to 8 parameters, not {}", self.parameters.len()));
        }
        let mut parameters = [0.0; 8];
        parameters[..self.parameters.len()].copy_from_slice(&self.parameters);
        let glow = self.emissive.to_vec3()?;
        // A picture of glowing parts is enough to make them glow.
        let glow = if glow == Vec3::ZERO && textures.emissive.is_some() { Vec3::ONE } else { glow };
        Ok(Material {
            id: AssetId::new(),
            name: name.to_owned(),
            base_color: self.base_color.to_vec3()?.extend(self.opacity),
            metallic: self.metallic.unwrap_or(if mapped { 1.0 } else { 0.0 }),
            roughness: self.roughness.unwrap_or(if mapped { 1.0 } else { 0.6 }),
            emissive: glow * self.emissive_strength,
            thin: self.thin,
            wrap: self.wrap,
            sway: self.sway,
            variation: self.variation,
            normal_strength: self.normal_strength,
            depth: self.depth,
            textures,
            blend: self.blend,
            two_sided: self.two_sided,
            mapping: self.mapping,
            refraction: self.refraction,
            absorption: self.absorption,
            shader: self.shader.as_deref().map(read).transpose()?.map(Arc::from),
            parameters,
            layers: None,
            surface: self.surface.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_material_can_ask_for_skin_wrap() {
        let plain: MaterialText = ron::from_str("(base_color: (0.5, 0.5, 0.5))").unwrap();
        let wrapped: MaterialText = ron::from_str("(base_color: (0.5, 0.5, 0.5), wrap: 0.7)").unwrap();
        assert_eq!(plain.wrap, 0.0);
        assert_eq!(wrapped.wrap, 0.7);
    }
}
