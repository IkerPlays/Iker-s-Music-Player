//! Carátula, fondo desenfocado y color de acento. El desenfoque se calcula una
//! sola vez aquí: dibujarlo después no cuesta nada a la GPU.

use slint::{Rgba8Pixel, SharedPixelBuffer};

pub type Pixels = SharedPixelBuffer<Rgba8Pixel>;

pub struct Art {
    pub cover: Pixels,
    pub backdrop: Pixels,
    pub accent: (u8, u8, u8),
}

fn buffer(img: &image::RgbaImage) -> Pixels {
    SharedPixelBuffer::clone_from_slice(img.as_raw(), img.width(), img.height())
}

pub fn make(bytes: &[u8]) -> Option<Art> {
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(128 * 1024 * 1024);
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    reader.limits(limits);
    let img = reader.decode().ok()?;
    // Cuadrada y con las esquinas ya redondeadas: el renderizado por software
    // no sabe recortar imágenes.
    let side = img.width().min(img.height()).min(512);
    let mut cover = img.resize_to_fill(side, side, image::imageops::FilterType::Triangle).to_rgba8();
    round(&mut cover, side as f32 * 0.09);
    let mut small = img.thumbnail_exact(48, 48).to_rgba8();
    let accent = accent_of(&small);
    small = image::imageops::blur(&small, 6.0);
    for p in small.pixels_mut() {
        for c in &mut p.0[..3] {
            *c = (*c as u16 * 55 / 100) as u8;
        }
    }
    Some(Art { cover: buffer(&cover), backdrop: buffer(&small), accent })
}

fn round(img: &mut image::RgbaImage, radius: f32) {
    let (w, h) = (img.width() as f32, img.height() as f32);
    for (x, y, p) in img.enumerate_pixels_mut() {
        let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
        let dx = (radius - x).max(x - (w - radius)).max(0.0);
        let dy = (radius - y).max(y - (h - radius)).max(0.0);
        let alpha = (radius + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0);
        p.0[3] = (p.0[3] as f32 * alpha) as u8;
    }
}

/// Media de los píxeles más vivos, aclarada para que se lea sobre fondo oscuro.
fn accent_of(img: &image::RgbaImage) -> (u8, u8, u8) {
    let (mut sum, mut weight) = ([0f32; 3], 0f32);
    for p in img.pixels() {
        let [r, g, b, _] = p.0.map(f32::from);
        let max = r.max(g).max(b);
        let sat = (max - r.min(g).min(b)) / max.max(1.0);
        let w = sat * sat * (max / 255.0) + 0.001;
        for (s, c) in sum.iter_mut().zip([r, g, b]) {
            *s += c * w;
        }
        weight += w;
    }
    let c = sum.map(|s| s / weight);
    let max = c.iter().fold(1.0f32, |a, b| a.max(*b));
    if max - c.iter().fold(255.0f32, |a, b| a.min(*b)) < 18.0 {
        return (124, 108, 255); // Portada en gris: el morado de la app.
    }
    let k = 225.0 / max;
    let [r, g, b] = c.map(|v| (v * k).min(255.0) as u8);
    (r, g, b)
}
