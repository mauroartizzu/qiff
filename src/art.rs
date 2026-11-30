use eframe::egui;

pub const LOGO: usize = 0;
pub const MASCOT: usize = 1;

static ASSETS: [(&str, &[u8]); 2] = [
    ("qiff-mascot", include_bytes!("../assets/qiff-mascot.png")),
    ("qiff-brand-02", include_bytes!("../assets/brand-02.png")),
];

/// Decoded once with the `image` crate and cached in egui memory (no egui image loader is installed).
pub fn texture(ctx: &egui::Context, index: usize) -> egui::TextureHandle {
    let (name, bytes) = ASSETS[index.min(ASSETS.len() - 1)];
    let id = egui::Id::new(name);
    if let Some(texture) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return texture;
    }
    let image = image::load_from_memory(bytes)
        .map(|i| i.into_rgba8())
        .unwrap_or_else(|_| image::RgbaImage::new(1, 1));
    let size = [image.width() as usize, image.height() as usize];
    let texture = ctx.load_texture(
        name,
        egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw()),
        egui::TextureOptions::LINEAR,
    );
    ctx.data_mut(|d| d.insert_temp(id, texture.clone()));
    texture
}

pub fn add(ui: &mut egui::Ui, index: usize, size: egui::Vec2) -> egui::Response {
    let texture = texture(ui.ctx(), index);
    ui.add(egui::Image::new(&texture).fit_to_exact_size(size))
}
