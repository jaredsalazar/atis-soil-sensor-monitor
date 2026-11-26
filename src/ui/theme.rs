use eframe::egui::{self, Color32, RichText};

pub(crate) fn brand_deep_green() -> Color32 {
    Color32::from_rgb(56, 99, 46)
}

pub(crate) fn brand_button(label: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(label).color(Color32::WHITE).strong())
        .fill(brand_deep_green())
        .stroke(egui::Stroke::NONE)
}
pub(crate) fn palette(index: usize) -> Color32 {
    [
        Color32::from_rgb(91, 160, 74),
        Color32::from_rgb(157, 181, 53),
        Color32::from_rgb(52, 122, 87),
        Color32::from_rgb(139, 94, 52),
        Color32::from_rgb(56, 99, 46),
        Color32::from_rgb(107, 127, 49),
        Color32::from_rgb(73, 139, 103),
        Color32::from_rgb(177, 135, 89),
    ][index % 8]
}
