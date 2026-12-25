//! How the editor looks: dark and quiet, so that the level stands out.

use std::{collections::BTreeMap, sync::Arc};

use egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Shadow, Stroke, Style,
    TextStyle, Theme, Visuals,
    epaint::text::{FontTweak, VariationCoords},
    style::{HandleShape, ScrollStyle, Selection, WidgetVisuals, Widgets},
    vec2,
};

pub const ACCENT: Color32 = Color32::from_rgb(232, 116, 59);
pub const ACCENT_DARK: Color32 = Color32::from_rgb(110, 58, 33);
pub const CHOSEN: Color32 = Color32::from_rgb(74, 47, 34);
/// Behind the lists and the fields for text.
pub const DEEP: Color32 = Color32::from_rgb(19, 20, 23);
pub const PANEL: Color32 = Color32::from_rgb(29, 30, 34);
pub const RAISED: Color32 = Color32::from_rgb(37, 39, 44);
pub const HOVERED: Color32 = Color32::from_rgb(50, 52, 59);
pub const LINE: Color32 = Color32::from_rgb(12, 13, 15);
pub const EDGE: Color32 = Color32::from_rgb(54, 57, 64);
pub const TEXT: Color32 = Color32::from_rgb(214, 217, 223);
pub const WEAK: Color32 = Color32::from_rgb(139, 144, 154);
pub const BRIGHT: Color32 = Color32::from_rgb(245, 246, 248);
pub const PROBLEM: Color32 = Color32::from_rgb(240, 98, 98);
pub const GOOD: Color32 = Color32::from_rgb(120, 196, 96);

pub const SMALL: f32 = 11.5;
pub const USUAL: f32 = 13.0;

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

fn fonts() -> FontDefinitions {
    let weight = |weight: f32| {
        let tweak = FontTweak { coords: VariationCoords::new([(b"wght", weight)]), ..FontTweak::default() };
        Arc::new(FontData::from_static(ferrum_ui::DEFAULT_FONT).tweak(tweak))
    };
    let code = Arc::new(FontData::from_static(include_bytes!("../fonts/AdwaitaMono.ttf")));
    let family = |name: &str| vec![name.to_owned()];
    FontDefinitions {
        font_data: BTreeMap::from([
            ("usual".to_owned(), weight(420.0)),
            ("bold".to_owned(), weight(640.0)),
            ("code".to_owned(), code),
        ]),
        families: BTreeMap::from([
            (FontFamily::Proportional, family("usual")),
            (FontFamily::Monospace, family("code")),
            (FontFamily::Name("bold".into()), family("bold")),
        ]),
    }
}

fn widget(fill: Color32, edge: Color32, text: Color32) -> WidgetVisuals {
    WidgetVisuals {
        bg_fill: fill,
        weak_bg_fill: fill,
        bg_stroke: Stroke::new(1.0, edge),
        corner_radius: CornerRadius::same(4),
        fg_stroke: Stroke::new(1.0, text),
        expansion: 0.0,
    }
}

fn visuals() -> Visuals {
    Visuals {
        widgets: Widgets {
            noninteractive: widget(PANEL, LINE, TEXT),
            inactive: widget(RAISED, EDGE.gamma_multiply(0.6), TEXT),
            hovered: widget(HOVERED, EDGE, BRIGHT),
            active: widget(ACCENT_DARK, ACCENT, BRIGHT),
            open: widget(HOVERED, EDGE, BRIGHT),
        },
        selection: Selection { bg_fill: CHOSEN, stroke: Stroke::new(1.0, ACCENT) },
        hyperlink_color: ACCENT,
        faint_bg_color: Color32::from_rgb(33, 34, 39),
        extreme_bg_color: DEEP,
        warn_fg_color: Color32::from_rgb(240, 180, 80),
        error_fg_color: PROBLEM,
        window_corner_radius: CornerRadius::same(6),
        menu_corner_radius: CornerRadius::same(6),
        window_fill: Color32::from_rgb(34, 35, 40),
        window_stroke: Stroke::new(1.0, EDGE),
        window_shadow: Shadow { offset: [0, 10], blur: 30, spread: 0, color: Color32::from_black_alpha(140) },
        popup_shadow: Shadow { offset: [0, 6], blur: 16, spread: 0, color: Color32::from_black_alpha(120) },
        panel_fill: PANEL,
        weak_text_color: Some(WEAK),
        slider_trailing_fill: true,
        handle_shape: HandleShape::Rect { aspect_ratio: 0.5 },
        indent_has_left_vline: false,
        ..Visuals::dark()
    }
}

pub fn apply(ctx: &Context) {
    ctx.set_fonts(fonts());
    ctx.set_theme(Theme::Dark);
    ctx.style_mut_of(Theme::Dark, |style: &mut Style| {
        style.visuals = visuals();
        style.text_styles = BTreeMap::from([
            (TextStyle::Small, FontId::proportional(SMALL)),
            (TextStyle::Body, FontId::proportional(USUAL)),
            (TextStyle::Button, FontId::proportional(USUAL)),
            (TextStyle::Monospace, FontId::monospace(USUAL)),
            (TextStyle::Heading, bold(15.0)),
        ]);
        style.spacing.item_spacing = vec2(6.0, 4.0);
        style.spacing.button_padding = vec2(7.0, 3.0);
        style.spacing.interact_size = vec2(24.0, 22.0);
        style.spacing.menu_margin = Margin::same(5);
        style.spacing.window_margin = Margin::same(12);
        style.spacing.icon_width = 15.0;
        style.spacing.icon_width_inner = 9.0;
        style.spacing.slider_width = 110.0;
        style.spacing.tooltip_width = 380.0;
        style.spacing.scroll = ScrollStyle { bar_width: 8.0, ..ScrollStyle::solid() };
        style.interaction.tooltip_delay = 0.45;
        style.interaction.selectable_labels = false;
        style.animation_time = 0.08;
    });
}
