use eframe::egui::{self, Color32, FontFamily, FontId, Stroke, TextStyle};

pub fn color(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}
macro_rules! theme_color {
    ($name:ident, $dark:expr, $light:expr) => {
        pub static $name: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new($dark);
        paste::paste! {
            pub fn [<$name:lower>]() -> Color32 { color($name.load(std::sync::atomic::Ordering::Relaxed)) }
            pub fn [<set_ $name:lower>](light: bool) { $name.store(if light { $light } else { $dark }, std::sync::atomic::Ordering::Relaxed); }
        }
    };
}
theme_color!(BG, 0x11151f, 0xf6f3f7);
theme_color!(RAIL, 0x0c1019, 0xece6f0);
theme_color!(SURFACE, 0x1a202d, 0xfffdff);
theme_color!(RAISED, 0x283044, 0xeee8f2);
theme_color!(TEXT, 0xf2eff5, 0x292435);
theme_color!(MUTED, 0xa29caf, 0x6c6276);
theme_color!(FAINT, 0x686477, 0x938699);
theme_color!(BORDER, 0x363d51, 0xdad1df);
pub const ACCENT: Color32 = Color32::from_rgb(148, 142, 255);
pub const TEAL: Color32 = Color32::from_rgb(98, 216, 190);
pub const AMBER: Color32 = Color32::from_rgb(246, 192, 121);
pub const BRAND_WASH: Color32 = Color32::from_rgb(45, 39, 68);
pub const INSERT_BG: Color32 = Color32::from_rgb(26, 48, 43);
pub const INSERT_FG: Color32 = Color32::from_rgb(139, 224, 192);
pub const DELETE_BG: Color32 = Color32::from_rgb(56, 35, 45);
pub const DELETE_FG: Color32 = Color32::from_rgb(241, 155, 170);
pub const CHANGE_BG: Color32 = Color32::from_rgb(51, 46, 38);
pub const CHANGE_FG: Color32 = Color32::from_rgb(239, 193, 126);

static LIGHT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Accent colors used as text: darkened on the light palette so they stay readable.
pub fn ink(c: Color32) -> Color32 {
    if LIGHT.load(std::sync::atomic::Ordering::Relaxed) {
        c.lerp_to_gamma(Color32::BLACK, 0.45)
    } else {
        c
    }
}

pub fn configure(ctx: &egui::Context, light: bool) {
    configure_full(ctx, light, false, crate::prefs::DEFAULT_FONT);
}

/// Resolves the user's theme choice (System follows the OS, falling back to dark) and applies it.
pub fn apply(ctx: &egui::Context, prefs: &crate::prefs::Prefs) {
    use crate::prefs::Theme;
    let system_light = ctx.system_theme() == Some(egui::Theme::Light);
    let (light, contrast) = match prefs.theme {
        Theme::System => (system_light, false),
        Theme::Light => (true, false),
        Theme::Dark => (false, false),
        Theme::HighContrastDark => (false, true),
        Theme::HighContrastLight => (true, true),
    };
    configure_full(ctx, light, contrast, prefs.font_size);
    if (ctx.zoom_factor() - prefs.ui_scale).abs() > f32::EPSILON {
        ctx.set_zoom_factor(prefs.ui_scale);
    }
}

pub fn configure_full(ctx: &egui::Context, light: bool, contrast: bool, font_size: f32) {
    LIGHT.store(light, std::sync::atomic::Ordering::Relaxed);
    set_bg(light);
    set_rail(light);
    set_surface(light);
    set_raised(light);
    set_text(light);
    set_muted(light);
    set_faint(light);
    set_border(light);
    if contrast {
        // Pure black or white with strong edges: at least 7:1 for text.
        let (bg, rail_c, surface_c, raised_c, text_c, muted_c, faint_c, border_c) = if light {
            (
                0xffffff, 0xf0f0f0, 0xffffff, 0xe4e4e4, 0x000000, 0x1a1a1a, 0x333333, 0x000000,
            )
        } else {
            (
                0x000000, 0x000000, 0x0a0a0a, 0x1e1e1e, 0xffffff, 0xe6e6e6, 0xcccccc, 0xffffff,
            )
        };
        use std::sync::atomic::Ordering::Relaxed;
        BG.store(bg, Relaxed);
        RAIL.store(rail_c, Relaxed);
        SURFACE.store(surface_c, Relaxed);
        RAISED.store(raised_c, Relaxed);
        TEXT.store(text_c, Relaxed);
        MUTED.store(muted_c, Relaxed);
        FAINT.store(faint_c, Relaxed);
        BORDER.store(border_c, Relaxed);
    }
    let mut style = (*ctx.style()).clone();
    ctx.options_mut(|options| {
        options.warn_on_id_clash = false;
    });
    style.visuals = if light {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };
    style.visuals.window_fill = bg();
    style.visuals.panel_fill = bg();
    style.visuals.faint_bg_color = surface();
    style.visuals.extreme_bg_color = bg();
    style.visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, text());
    style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, border());
    style.visuals.widgets.inactive.bg_fill = raised();
    style.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, text());
    style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, border());
    style.visuals.widgets.hovered.bg_fill = if light {
        color(0xe6def0)
    } else {
        color(0x38334f)
    };
    style.visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, text());
    style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    style.visuals.widgets.active.bg_fill = ACCENT;
    style.visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, text());
    style.visuals.selection.bg_fill = ACCENT.gamma_multiply(0.28);
    style.visuals.selection.stroke = Stroke::new(1.0_f32, text());
    style.visuals.window_stroke = Stroke::new(1.0_f32, border());
    style.visuals.window_corner_radius = egui::CornerRadius::same(14);
    style.visuals.menu_corner_radius = egui::CornerRadius::same(10);
    // Small radius for checkboxes / text fields (7 made checkboxes look like radio buttons); buttons set RADIUS.
    for widget in [
        &mut style.visuals.widgets.noninteractive,
        &mut style.visuals.widgets.inactive,
        &mut style.visuals.widgets.hovered,
        &mut style.visuals.widgets.active,
        &mut style.visuals.widgets.open,
    ] {
        widget.corner_radius = egui::CornerRadius::same(4);
    }
    style.visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    style.text_styles = [
        (TextStyle::Body, FontId::new(13.0, FontFamily::Proportional)),
        (
            TextStyle::Button,
            FontId::new(12.0, FontFamily::Proportional),
        ),
        (
            TextStyle::Heading,
            FontId::new(15.0, FontFamily::Proportional),
        ), // dialog titles
        (
            TextStyle::Monospace,
            FontId::new(font_size, FontFamily::Monospace),
        ),
        (
            TextStyle::Small,
            FontId::new(10.5, FontFamily::Proportional),
        ),
    ]
    .into();
    style.spacing.item_spacing = egui::Vec2::new(9.0, 8.0);
    style.spacing.button_padding = egui::Vec2::new(13.0, 8.0);
    ctx.set_style(style);
}

/// One colour per pane, taken from the mascot's four crest feathers (assets/brand-02.png), left to right.
/// The artwork blue (0x3d5afe) is lifted a little so pane names stay readable on the dark theme.
pub const FEATHERS: [Color32; 4] = [
    Color32::from_rgb(0x5b, 0x74, 0xff), // blue
    Color32::from_rgb(0x12, 0xb4, 0x8b), // green
    Color32::from_rgb(0xff, 0x6b, 0x35), // orange
    Color32::from_rgb(0xff, 0xc4, 0x3d), // yellow
];
/// Easter egg: rotations of 0x00d1ff spell "d1ff". Typing "qiff" in Find toggles it.
const D1FF: [Color32; 4] = [
    Color32::from_rgb(0x00, 0xd1, 0xff),
    Color32::from_rgb(0xd1, 0xff, 0x00),
    Color32::from_rgb(0x1f, 0xf0, 0x0d),
    Color32::from_rgb(0xff, 0x00, 0xd1),
];
static D1FF_MODE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Flip the easter-egg palette; returns whether it is now on.
pub fn toggle_d1ff() -> bool {
    !D1FF_MODE.fetch_xor(true, std::sync::atomic::Ordering::Relaxed)
}
pub fn pane_color(index: usize) -> Color32 {
    if D1FF_MODE.load(std::sync::atomic::Ordering::Relaxed) {
        D1FF[index.min(3)]
    } else {
        FEATHERS[index.min(3)]
    }
}
pub fn pane_letter(index: usize) -> char {
    (b'A' + index.min(3) as u8) as char
}

/// Every button shares one shape: bordered, RADIUS corners, BUTTON_H tall.
pub const RADIUS: f32 = 6.0;
pub const BUTTON_H: f32 = 28.0;

pub fn button(label: impl Into<egui::WidgetText>) -> egui::Button<'static> {
    egui::Button::new(label)
        .fill(raised())
        .stroke(Stroke::new(1.0_f32, border()))
        .corner_radius(RADIUS)
        .min_size(egui::Vec2::new(0.0, BUTTON_H))
}
pub fn primary(label: impl Into<egui::WidgetText>) -> egui::Button<'static> {
    egui::Button::new(label.into().color(color(0x1b1630)))
        .fill(ACCENT)
        .stroke(Stroke::new(
            1.0_f32,
            ACCENT.lerp_to_gamma(Color32::BLACK, 0.15),
        ))
        .corner_radius(RADIUS)
        .min_size(egui::Vec2::new(0.0, BUTTON_H))
}
pub fn icon(label: impl Into<egui::WidgetText>) -> egui::Button<'static> {
    button(label).min_size(egui::Vec2::new(30.0, BUTTON_H))
}
/// On/off option drawn as a bordered chip, so toolbars hold one kind of control.
pub fn toggle(ui: &mut egui::Ui, on: &mut bool, label: &str) -> egui::Response {
    let text = egui::RichText::new(label).color(if *on { text() } else { muted() });
    let button = egui::Button::new(text)
        .fill(if *on {
            ACCENT.gamma_multiply(0.22)
        } else {
            Color32::TRANSPARENT
        })
        .stroke(Stroke::new(1.0_f32, if *on { ACCENT } else { border() }))
        .corner_radius(RADIUS)
        .min_size(egui::Vec2::new(0.0, BUTTON_H));
    let mut response = ui.add(button);
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response
}
/// Compact spacing for buttons inside 30 px pane headers.
pub fn compact(ui: &mut egui::Ui) {
    ui.spacing_mut().button_padding = egui::Vec2::new(8.0, 2.0);
    ui.style_mut().text_styles.insert(
        TextStyle::Button,
        FontId::new(11.0, FontFamily::Proportional),
    );
}
pub fn pill(ui: &mut egui::Ui, label: &str, tint: Color32) {
    egui::Frame::new()
        .fill(tint.gamma_multiply(0.15))
        .corner_radius(9.0)
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(label).size(10.0).color(ink(tint)));
        });
}

#[cfg(test)]
mod tests {
    #[test]
    fn d1ff_palette_toggles() {
        let feather = super::pane_color(0);
        assert!(super::toggle_d1ff());
        assert_eq!(super::pane_color(0), super::D1FF[0]);
        assert!(!super::toggle_d1ff());
        assert_eq!(super::pane_color(0), feather);
    }
}
