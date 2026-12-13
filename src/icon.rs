//! Значок программы. Рисуется кодом: и для окна, и для файла exe (build.rs подключает этот же файл).

/// Расстояние от точки до отрезка.
fn segment(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    ((p.0 - a.0 - t * dx).powi(2) + (p.1 - a.1 - t * dy).powi(2)).sqrt()
}

/// Внутри скруглённого квадрата во весь значок.
fn in_square(x: f32, y: f32) -> bool {
    let (r, m) = (0.22, 0.04);
    let cx = x.clamp(m + r, 1.0 - m - r);
    let cy = y.clamp(m + r, 1.0 - m - r);
    (x - cx).powi(2) + (y - cy).powi(2) <= r * r && (m..=1.0 - m).contains(&x) && (m..=1.0 - m).contains(&y)
}

/// Буква «K» из трёх штрихов.
fn in_letter(x: f32, y: f32) -> bool {
    const W: f32 = 0.055;
    let p = (x, y);
    segment(p, (0.34, 0.25), (0.34, 0.75)) < W
        || segment(p, (0.37, 0.53), (0.68, 0.25)) < W
        || segment(p, (0.46, 0.45), (0.70, 0.75)) < W
}

/// Пиксели RGBA сверху вниз, сглаживание 4×4.
pub fn rgba(size: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    let n = size as f32;
    for py in 0..size {
        for px in 0..size {
            let (mut bg, mut fg) = (0.0f32, 0.0f32);
            for sy in 0..4 {
                for sx in 0..4 {
                    let x = (px as f32 + (sx as f32 + 0.5) / 4.0) / n;
                    let y = (py as f32 + (sy as f32 + 0.5) / 4.0) / n;
                    if in_square(x, y) {
                        bg += 1.0 / 16.0;
                        if in_letter(x, y) {
                            fg += 1.0 / 16.0;
                        }
                    }
                }
            }
            let t = py as f32 / n;
            // Градиент акцентного цвета сверху вниз
            let base = [255.0 - 20.0 * t, 150.0 - 55.0 * t, 70.0 - 35.0 * t];
            let mix = if bg > 0.0 { fg / bg } else { 0.0 };
            let c: Vec<u8> = base.iter().map(|b| (b + (255.0 - b) * mix).round() as u8).collect();
            out.extend([c[0], c[1], c[2], (bg * 255.0).round() as u8]);
        }
    }
    out
}
