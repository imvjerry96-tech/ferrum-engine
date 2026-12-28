use ferrum_core::LinearColor;
use ferrum_object::Object;

use crate::Component;

/// Sunlight. Shines along the component's forward axis.
#[derive(Object)]
pub struct DirectionalLightComponent {
    #[property(category = "Light", min = 0.0)]
    pub intensity: f32,
    #[property(category = "Light")]
    pub color: LinearColor,
    /// Apparent size of the sun in degrees. Larger means softer shadows.
    #[property(category = "Light", min = 0.0, max = 5.0)]
    pub source_angle: f32,
    /// Shadows further from the camera than this are not drawn. Larger makes
    /// all of them coarser.
    #[property(category = "Shadow", min = 1000.0)]
    pub shadow_distance: f32,
    /// How bright its beams are in fog. 1 is what real fog does.
    #[property(category = "Fog", min = 0.0)]
    pub volumetric_scattering_intensity: f32,
}

impl Default for DirectionalLightComponent {
    fn default() -> Self {
        Self {
            intensity: 10.0,
            color: LinearColor::WHITE,
            source_angle: 0.5357,
            shadow_distance: 20_000.0,
            volumetric_scattering_intensity: 1.0,
        }
    }
}

impl Component for DirectionalLightComponent {}

/// A lamp that shines in all directions.
#[derive(Object)]
pub struct PointLightComponent {
    /// Whether it is lit.
    #[property(category = "Light")]
    pub visible: bool,
    #[property(category = "Light", min = 0.0)]
    pub intensity: f32,
    #[property(category = "Light")]
    pub color: LinearColor,
    /// Distance at which the light has faded to nothing.
    #[property(category = "Light", min = 1.0)]
    pub attenuation_radius: f32,
    /// Size of the lamp. Larger lamps cast softer shadows.
    #[property(category = "Light", min = 0.0)]
    pub source_radius: f32,
    /// How brightly fog glows around it. 1 is what real fog does.
    #[property(category = "Fog", min = 0.0)]
    pub volumetric_scattering_intensity: f32,
}

impl Default for PointLightComponent {
    fn default() -> Self {
        Self {
            visible: true,
            intensity: 20.0,
            color: LinearColor::WHITE,
            attenuation_radius: 1000.0,
            source_radius: 4.0,
            volumetric_scattering_intensity: 1.0,
        }
    }
}

impl Component for PointLightComponent {
    fn range(&self) -> f32 {
        self.attenuation_radius
    }
}

/// A lamp that shines into a cone along the component's forward axis.
#[derive(Object)]
pub struct SpotLightComponent {
    /// Whether it is lit.
    #[property(category = "Light")]
    pub visible: bool,
    #[property(category = "Light", min = 0.0)]
    pub intensity: f32,
    #[property(category = "Light")]
    pub color: LinearColor,
    /// Distance at which the light has faded to nothing.
    #[property(category = "Light", min = 1.0)]
    pub attenuation_radius: f32,
    /// Size of the lamp. Larger lamps cast softer shadows.
    #[property(category = "Light", min = 0.0)]
    pub source_radius: f32,
    /// Up to this angle from the middle the light is at its brightest.
    #[property(category = "Light", min = 0.0, max = 89.0)]
    pub inner_cone_angle: f32,
    /// Beyond this angle from the middle there is no light.
    #[property(category = "Light", min = 1.0, max = 89.0)]
    pub outer_cone_angle: f32,
    /// How bright its beam is in fog. 1 is what real fog does.
    #[property(category = "Fog", min = 0.0)]
    pub volumetric_scattering_intensity: f32,
}

impl Default for SpotLightComponent {
    fn default() -> Self {
        Self {
            visible: true,
            intensity: 40.0,
            color: LinearColor::WHITE,
            attenuation_radius: 1500.0,
            source_radius: 4.0,
            inner_cone_angle: 15.0,
            outer_cone_angle: 35.0,
            volumetric_scattering_intensity: 1.0,
        }
    }
}

impl Component for SpotLightComponent {
    fn range(&self) -> f32 {
        self.attenuation_radius
    }
}

/// Physically based sky, plus fog that thickens towards the ground.
#[derive(Object)]
pub struct SkyAtmosphereComponent {
    /// Brightness of the sky compared to a real one under the same sun.
    #[property(category = "Atmosphere", min = 0.0)]
    pub luminance: f32,
    /// How bright the stars are. They only show where the sky is dark enough.
    #[property(category = "Atmosphere", min = 0.0)]
    pub stars: f32,
    /// Fog thickness at ground level. Zero turns fog off.
    #[property(category = "Fog", min = 0.0)]
    pub fog_density: f32,
    /// How quickly fog thins out with height.
    #[property(category = "Fog", min = 0.001)]
    pub fog_height_falloff: f32,
    /// Shows the beams of the sun and of lamps in the fog, and the shadows
    /// between them.
    #[property(category = "Fog")]
    pub volumetric_fog: bool,
    /// Up to this distance from the camera beams can be seen.
    #[property(category = "Fog", min = 1000.0)]
    pub volumetric_fog_distance: f32,
    /// 0 sends light on in all directions, nearly 1 mostly straight ahead: the
    /// fog is brightest around the lamp or the sun then.
    #[property(category = "Fog", min = -0.9, max = 0.9)]
    pub fog_scattering_distribution: f32,
    /// Fraction of light the planet's surface reflects back up.
    #[property(category = "Atmosphere")]
    pub ground_albedo: LinearColor,
}

impl Default for SkyAtmosphereComponent {
    fn default() -> Self {
        Self {
            luminance: 1.0,
            stars: 1.0,
            fog_density: 0.02,
            fog_height_falloff: 0.2,
            volumetric_fog: true,
            volumetric_fog_distance: 8000.0,
            fog_scattering_distribution: 0.4,
            ground_albedo: LinearColor::new(0.3, 0.3, 0.3),
        }
    }
}

impl Component for SkyAtmosphereComponent {}

/// Settings of the final image. One of these is enough for a level.
#[derive(Object)]
pub struct PostProcess {
    /// Brightness of the final image, in stops.
    #[property(category = "Exposure", min = -10.0, max = 10.0)]
    pub exposure_compensation: f32,
    #[property(category = "Bloom", min = 0.0, max = 1.0)]
    pub bloom_intensity: f32,
    #[property(category = "Ambient Occlusion", min = 0.0, max = 1.0)]
    pub ambient_occlusion: f32,
    /// Bounce light with ray tracing, on hardware that supports it.
    #[property(category = "Global Illumination")]
    pub ray_traced_gi: bool,
    /// How far the final image is graded towards the Omega Protocol's
    /// radioactive crimson sky. Zero is the normal look, one is full
    /// last-stand.
    #[property(category = "Omega", min = 0.0, max = 1.0)]
    pub crimson: f32,
}

impl Default for PostProcess {
    fn default() -> Self {
        Self { exposure_compensation: 0.0, bloom_intensity: 0.04, ambient_occlusion: 1.0, ray_traced_gi: true, crimson: 0.0 }
    }
}

impl Component for PostProcess {}
