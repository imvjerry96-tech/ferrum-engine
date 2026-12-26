//! What the files of a game are for.

use crate::{Assets, ron_text};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Level,
    Model,
    Script,
    Effect,
    Sound,
    Music,
    Material,
    Terrain,
    Motion,
    /// A named pose in the library, one transform per joint.
    Pose,
    Widget,
    /// Pictures of a surface, painted by formulas.
    Painting,
    Picture,
    Font,
    Text,
    /// Built into the engine or the game, without a file.
    Shape,
    Class,
}

impl Kind {
    pub fn title(self) -> &'static str {
        match self {
            Self::Level => "Level",
            Self::Model => "Model",
            Self::Script => "Script",
            Self::Effect => "Effect",
            Self::Sound => "Sound",
            Self::Music => "Music",
            Self::Material => "Material",
            Self::Terrain => "Landscape",
            Self::Motion => "Motion",
            Self::Pose => "Pose",
            Self::Widget => "Interface",
            Self::Painting => "Texture",
            Self::Picture => "Picture",
            Self::Font => "Font",
            Self::Text => "Text",
            Self::Shape => "Shape",
            Self::Class => "Class",
        }
    }

    /// Whether it can be written down as text.
    pub fn is_text(self) -> bool {
        !matches!(self, Self::Picture | Self::Font | Self::Shape | Self::Class)
    }

    /// Whether properties for this sort of content, such as `mesh`, take it.
    pub fn fits(self, asset: &str) -> bool {
        match asset {
            "mesh" => matches!(self, Self::Model | Self::Shape),
            "material" => self == Self::Material,
            "effect" => self == Self::Effect,
            "sound" => matches!(self, Self::Sound | Self::Music),
            "motion" => self == Self::Motion,
            "terrain" => self == Self::Terrain,
            "widget" => self == Self::Widget,
            "class" => matches!(self, Self::Class | Self::Script),
            _ => false,
        }
    }

    /// Tells by its name, or else by what is in it.
    pub fn of(assets: &Assets, name: &str) -> Self {
        let folder = name.split('/').next().unwrap_or_default();
        match name.rsplit_once('.').map_or("", |(_, ending)| ending) {
            "rhai" => Kind::Script,
            "glb" | "gltf" => Kind::Model,
            "png" | "jpg" | "jpeg" | "webp" | "tga" => Kind::Picture,
            "ttf" | "otf" => Kind::Font,
            "wav" | "ogg" | "flac" | "mp3" => Kind::Sound,
            "song" => Kind::Music,
            "txt" if folder == "textures" => Kind::Painting,
            "ron" => assets.read_text(name).map_or(Kind::Text, |text| kind_of_text(&text)),
            _ => Kind::Text,
        }
    }
}

fn kind_of_text(text: &str) -> Kind {
    let parts = ron_text::parts(text);
    let has = |keys: &[&str]| parts.iter().filter_map(|part| part.key.clone()).any(|key| keys.contains(&&text[key]));
    match () {
        () if has(&["actors", "game_mode"]) => Kind::Level,
        () if has(&["emitters"]) => Kind::Effect,
        () if has(&["joints"]) && !has(&["parts"]) => Kind::Pose,
        () if has(&["parts", "joints"]) => Kind::Model,
        () if has(&["states"]) => Kind::Motion,
        () if has(&["formulas"]) => Kind::Terrain,
        () if has(&["root", "styles"]) => Kind::Widget,
        () if has(&["waves"]) => Kind::Sound,
        () if has(&[
            "base_color",
            "metallic",
            "roughness",
            "texture",
            "mapping",
            "emissive",
            "shader",
            "color_map",
        ]) =>
        {
            Kind::Material
        }
        // `layers` alone can only be a sound.
        () if has(&["layers"]) => Kind::Sound,
        () => Kind::Text,
    }
}
