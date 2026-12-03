use egui::{Color32, CornerRadius, Stroke, Visuals};

#[derive(Clone, Copy)]
#[allow(dead_code)]
pub struct Palette {
    pub surface: Color32,
    pub surface_alt: Color32,
    pub canvas: Color32,
    pub stroke: Color32,
    pub text: Color32,
    pub text_secondary: Color32,
    pub text_tertiary: Color32,
    pub accent: Color32,
    pub danger: Color32,
    pub code_bg: Color32,
    pub code_line: Color32,
}

impl Palette {
    pub fn light() -> Self {
        Self {
            surface: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            surface_alt: Color32::from_rgb(0xF7, 0xF9, 0xFC),
            canvas: Color32::from_rgb(0xF4, 0xF7, 0xFB),
            stroke: Color32::from_rgb(0xE4, 0xE8, 0xEE),
            text: Color32::from_rgb(0x1F, 0x2A, 0x37),
            text_secondary: Color32::from_rgb(0x5C, 0x6B, 0x7A),
            text_tertiary: Color32::from_rgb(0x98, 0xA2, 0xB3),
            accent: Color32::from_rgb(0x2F, 0x6F, 0xED),
            danger: Color32::from_rgb(0xD9, 0x2D, 0x20),
            code_bg: Color32::from_rgb(0xF8, 0xFA, 0xFC),
            code_line: Color32::from_rgb(0x98, 0xA2, 0xB3),
        }
    }

    pub fn dark() -> Self {
        Self {
            surface: Color32::from_rgb(0x20, 0x20, 0x20),
            surface_alt: Color32::from_rgb(0x2B, 0x2B, 0x2B),
            canvas: Color32::from_rgb(0x17, 0x17, 0x17),
            stroke: Color32::from_rgb(0x3A, 0x3A, 0x3A),
            text: Color32::from_rgb(0xF3, 0xF3, 0xF3),
            text_secondary: Color32::from_rgb(0xC8, 0xC8, 0xC8),
            text_tertiary: Color32::from_rgb(0x8E, 0x8E, 0x8E),
            accent: Color32::from_rgb(0x60, 0xCD, 0xFF),
            danger: Color32::from_rgb(0xFF, 0x99, 0xA4),
            code_bg: Color32::from_rgb(0xFA, 0xFA, 0xFA),
            code_line: Color32::from_rgb(0x9A, 0x9A, 0x9A),
        }
    }
}

pub fn apply(ctx: &egui::Context, dark: bool) {
    let palette = if dark { Palette::dark() } else { Palette::light() };
    let mut visuals = if dark { Visuals::dark() } else { Visuals::light() };
    visuals.window_fill = palette.surface;
    visuals.panel_fill = palette.surface;
    visuals.extreme_bg_color = palette.canvas;
    visuals.faint_bg_color = palette.surface_alt;
    let radius = CornerRadius::same(5);
    visuals.widgets.noninteractive.corner_radius = radius;
    visuals.widgets.noninteractive.bg_fill = palette.surface;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, palette.text);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, palette.stroke);
    for visual in [
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        visual.corner_radius = radius;
        visual.bg_stroke = Stroke::new(1.0, palette.stroke);
        visual.fg_stroke.color = palette.text;
    }
    visuals.widgets.inactive.weak_bg_fill = Color32::WHITE;
    visuals.widgets.inactive.bg_fill = palette.surface_alt;
    visuals.widgets.hovered.weak_bg_fill = palette.surface_alt;
    visuals.widgets.hovered.bg_fill = palette.surface_alt;
    visuals.widgets.active.bg_fill = palette.accent.linear_multiply(0.16);
    visuals.selection.bg_fill = palette.accent.linear_multiply(0.14);
    visuals.selection.stroke = Stroke::new(1.0, palette.accent);
    visuals.hyperlink_color = palette.accent;
    visuals.window_corner_radius = CornerRadius::same(5);
    visuals.menu_corner_radius = CornerRadius::same(5);
    ctx.set_visuals(visuals);
    ctx.data_mut(|data| data.insert_temp(egui::Id::unique("peek-palette"), palette));
}

pub fn palette(ui: &egui::Ui) -> Palette {
    ui.ctx()
        .data(|data| data.get_temp(egui::Id::unique("peek-palette")))
        .unwrap_or_else(Palette::light)
}

#[allow(dead_code)]
pub fn is_dark(ui: &egui::Ui) -> bool {
    ui.visuals().dark_mode
}
