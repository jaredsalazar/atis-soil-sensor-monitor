use eframe::egui::{self, Color32, RichText};

pub(crate) fn deep_green() -> Color32 {
    Color32::from_rgb(56, 99, 46)
}
pub(crate) fn leaf_teal() -> Color32 {
    Color32::from_rgb(46, 125, 91)
}
pub(crate) fn bright_green() -> Color32 {
    Color32::from_rgb(91, 160, 74)
}
pub(crate) fn lime() -> Color32 {
    Color32::from_rgb(157, 181, 53)
}
pub(crate) fn soil_brown() -> Color32 {
    Color32::from_rgb(139, 94, 52)
}
pub(crate) fn dark_brown() -> Color32 {
    Color32::from_rgb(63, 42, 23)
}
pub(crate) fn cream() -> Color32 {
    Color32::from_rgb(228, 234, 198)
}
pub(crate) fn danger() -> Color32 {
    Color32::from_rgb(176, 45, 38)
}
pub(crate) fn warning() -> Color32 {
    Color32::from_rgb(138, 75, 8)
}
pub(crate) fn muted_text() -> Color32 {
    Color32::from_rgb(83, 77, 70)
}
pub(crate) fn surface_subtle() -> Color32 {
    Color32::from_rgb(247, 248, 244)
}
pub(crate) fn border() -> Color32 {
    Color32::from_rgb(225, 231, 218)
}

pub(crate) mod spacing {
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 16.0;
    pub const XL: f32 = 24.0;
}

pub(crate) const FONT_SMALL: f32 = 12.0;
pub(crate) const FONT_BODY: f32 = 14.0;
pub(crate) const FONT_VALUE: f32 = 20.0;
pub(crate) const CORNER_RADIUS: f32 = 6.0;

pub(crate) fn apply(ctx: &egui::Context) {
    ctx.set_visuals(egui::Visuals::light());
    ctx.style_mut(|style| {
        style.visuals.panel_fill = Color32::WHITE;
        style.visuals.window_fill = Color32::WHITE;
        style.visuals.selection.bg_fill = deep_green();
        style.visuals.widgets.active.bg_fill = deep_green();
        style.visuals.widgets.hovered.bg_fill = cream();
        style.visuals.widgets.inactive.bg_fill = surface_subtle();
        style.visuals.widgets.active.bg_stroke = egui::Stroke::new(2.0_f32, deep_green());
        style.visuals.hyperlink_color = deep_green();
        style.spacing.item_spacing = egui::vec2(spacing::SM, spacing::XS);
        style
            .text_styles
            .insert(egui::TextStyle::Body, egui::FontId::proportional(FONT_BODY));
        style.text_styles.insert(
            egui::TextStyle::Button,
            egui::FontId::proportional(FONT_BODY),
        );
        style.text_styles.insert(
            egui::TextStyle::Small,
            egui::FontId::proportional(FONT_SMALL),
        );
    });
}

pub(crate) fn brand_button(label: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(label).color(Color32::WHITE).strong())
        .fill(deep_green())
        .stroke(egui::Stroke::NONE)
}

pub(crate) fn palette(index: usize) -> Color32 {
    [
        bright_green(),
        lime(),
        leaf_teal(),
        soil_brown(),
        deep_green(),
        dark_brown(),
    ][index % 6]
}
