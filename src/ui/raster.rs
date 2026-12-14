//! Программная отрисовка egui: треугольники с текстурой в буфер пикселей.
//!
//! Нужна там, где нет OpenGL 2.0: безопасный режим Windows (видеоадаптер Microsoft Basic Display без
//! драйвера), удалённый рабочий стол без видеокарты, повреждённый драйвер. Этот же код делает снимки
//! страниц для проверки интерфейса без окна.
//!
//! Цвета egui хранятся в гамме sRGB с premultiplied alpha; смешивание идёт так же, как в egui_glow:
//! `результат = источник + фон × (1 − альфа источника)`. Вершины переводятся в фиксированную точку,
//! поэтому соседние треугольники не перекрываются и не оставляют щелей.

use eframe::egui::epaint::textures::{TextureFilter, TexturesDelta};
use eframe::egui::epaint::{ClippedPrimitive, ImageData, ImageDelta, Mesh, Primitive};
use eframe::egui::{Color32, Rect, TextureId};
use std::collections::HashMap;

/// Дробная часть координаты: 1/256 пикселя.
const SUB: i64 = 256;

/// Текстура в памяти: RGBA, premultiplied alpha.
struct Texture {
    width: usize,
    height: usize,
    texels: Vec<[u8; 4]>,
    linear: bool,
}

impl Texture {
    fn texel(&self, x: i64, y: i64) -> [f32; 4] {
        let x = x.clamp(0, self.width as i64 - 1) as usize;
        let y = y.clamp(0, self.height as i64 - 1) as usize;
        let t = self.texels[y * self.width + x];
        [f32::from(t[0]), f32::from(t[1]), f32::from(t[2]), f32::from(t[3])]
    }

    /// Цвет в точке `uv` (0..1). Билинейная фильтрация — в гамме, как у большинства драйверов без sRGB.
    fn sample(&self, u: f32, v: f32) -> [f32; 4] {
        if !self.linear {
            return self.texel((u * self.width as f32).floor() as i64, (v * self.height as f32).floor() as i64);
        }
        let x = u * self.width as f32 - 0.5;
        let y = v * self.height as f32 - 0.5;
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let (x0, y0) = (x0 as i64, y0 as i64);
        let (a, b, c, d) = (self.texel(x0, y0), self.texel(x0 + 1, y0), self.texel(x0, y0 + 1), self.texel(x0 + 1, y0 + 1));
        let mut out = [0.0; 4];
        for i in 0..4 {
            let top = a[i] + (b[i] - a[i]) * fx;
            let bottom = c[i] + (d[i] - c[i]) * fx;
            out[i] = top + (bottom - top) * fy;
        }
        out
    }
}

/// Кадр: пиксели 0x00RRGGBB построчно сверху вниз — формат 32-битного DIB для GDI.
#[derive(Default)]
pub struct Canvas {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
}

impl Canvas {
    pub fn resize(&mut self, width: usize, height: usize) {
        self.width = width;
        self.height = height;
        self.pixels.resize(width * height, 0);
    }

    /// RGB построчно — для сохранения снимка.
    pub fn rgb(&self) -> Vec<u8> {
        self.pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect()
    }
}

fn pack(c: [f32; 3]) -> u32 {
    let ch = |v: f32| v.clamp(0.0, 255.0).round() as u32;
    ch(c[0]) << 16 | ch(c[1]) << 8 | ch(c[2])
}

fn unpack(p: u32) -> [f32; 3] {
    [((p >> 16) & 255) as f32, ((p >> 8) & 255) as f32, (p & 255) as f32]
}

fn rgba(c: Color32) -> [f32; 4] {
    let [r, g, b, a] = c.to_array();
    [f32::from(r), f32::from(g), f32::from(b), f32::from(a)]
}

/// Источник поверх пикселя: premultiplied alpha.
#[inline]
fn blend(dst: &mut u32, src: [f32; 4]) {
    if src[3] >= 254.5 {
        *dst = pack([src[0], src[1], src[2]]);
        return;
    }
    if src[3] <= 0.0 && src[0] <= 0.0 && src[1] <= 0.0 && src[2] <= 0.0 {
        return;
    }
    let k = 1.0 - src[3] / 255.0;
    let d = unpack(*dst);
    *dst = pack([src[0] + d[0] * k, src[1] + d[1] * k, src[2] + d[2] * k]);
}

#[inline]
fn modulate(c: [f32; 4], t: [f32; 4]) -> [f32; 4] {
    [c[0] * t[0] / 255.0, c[1] * t[1] / 255.0, c[2] * t[2] / 255.0, c[3] * t[3] / 255.0]
}

/// Область отсечения в пикселях: [x0, x1) × [y0, y1).
#[derive(Clone, Copy)]
struct Clip {
    x0: i64,
    y0: i64,
    x1: i64,
    y1: i64,
}

fn clip_rect(r: Rect, ppp: f32, w: usize, h: usize) -> Option<Clip> {
    let x0 = (r.min.x * ppp).round().clamp(0.0, w as f32) as i64;
    let y0 = (r.min.y * ppp).round().clamp(0.0, h as f32) as i64;
    let x1 = (r.max.x * ppp).round().clamp(0.0, w as f32) as i64;
    let y1 = (r.max.y * ppp).round().clamp(0.0, h as f32) as i64;
    (x1 > x0 && y1 > y0).then_some(Clip { x0, y0, x1, y1 })
}

struct Job<'a> {
    mesh: &'a Mesh,
    clip: Clip,
    texture: &'a Texture,
}

/// Часть кадра: строки `top..top + rows.len() / width`.
struct Band<'a> {
    rows: &'a mut [u32],
    width: usize,
    top: i64,
    bottom: i64,
}

/// Ребро a→b владеет пикселями на самой линии, если идёт вниз или (горизонтально) влево. Для общего
/// ребра двух треугольников направления противоположны, поэтому пиксель рисуется ровно один раз.
fn owns(ax: i64, ay: i64, bx: i64, by: i64) -> i64 {
    let (dx, dy) = (bx - ax, by - ay);
    i64::from(dy > 0 || dy == 0 && dx < 0)
}

fn draw_triangle(band: &mut Band, job: &Job, ppp: f32, idx: [usize; 3]) {
    let v = &job.mesh.vertices;
    let (Some(a), Some(b), Some(c)) = (v.get(idx[0]), v.get(idx[1]), v.get(idx[2])) else { return };
    let fx = |p: f32| (p * ppp * SUB as f32).round() as i64;
    let mut p = [(fx(a.pos.x), fx(a.pos.y)), (fx(b.pos.x), fx(b.pos.y)), (fx(c.pos.x), fx(c.pos.y))];
    let mut verts = [a, b, c];
    let mut area = (p[1].0 - p[0].0) * (p[2].1 - p[0].1) - (p[1].1 - p[0].1) * (p[2].0 - p[0].0);
    if area == 0 {
        return;
    }
    if area < 0 {
        p.swap(1, 2);
        verts.swap(1, 2);
        area = -area;
    }
    let clip = job.clip;
    let min_x = (p.iter().map(|q| q.0).min().unwrap_or(0) / SUB).max(clip.x0);
    let max_x = ((p.iter().map(|q| q.0).max().unwrap_or(0) + SUB - 1) / SUB).min(clip.x1 - 1);
    let min_y = (p.iter().map(|q| q.1).min().unwrap_or(0) / SUB).max(clip.y0).max(band.top);
    let max_y = ((p.iter().map(|q| q.1).max().unwrap_or(0) + SUB - 1) / SUB).min(clip.y1 - 1).min(band.bottom - 1);
    if min_x > max_x || min_y > max_y {
        return;
    }

    // Функция ребра a→b: E(x, y) = A·x + B·y + C, где A = ay − by, B = bx − ax
    let edge = |i: usize, j: usize| {
        let ((ax, ay), (bx, by)) = (p[i], p[j]);
        (ay - by, bx - ax, (by - ay) * ax - (bx - ax) * ay, owns(ax, ay, bx, by))
    };
    // Вес вершины 0 — ребро 1→2, вершины 1 — ребро 2→0, вершины 2 — ребро 0→1
    let e = [edge(1, 2), edge(2, 0), edge(0, 1)];
    let start_x = min_x * SUB + SUB / 2;
    let start_y = min_y * SUB + SUB / 2;
    let mut row = [0i64; 3];
    for k in 0..3 {
        row[k] = e[k].0 * start_x + e[k].1 * start_y + e[k].2;
    }
    let step_x = [e[0].0 * SUB, e[1].0 * SUB, e[2].0 * SUB];
    let step_y = [e[0].1 * SUB, e[1].1 * SUB, e[2].1 * SUB];
    let bias = [e[0].3, e[1].3, e[2].3];

    let colors = [rgba(verts[0].color), rgba(verts[1].color), rgba(verts[2].color)];
    let flat_color = verts[0].color == verts[1].color && verts[1].color == verts[2].color;
    let flat_uv = verts[0].uv == verts[1].uv && verts[1].uv == verts[2].uv;
    let tex = job.texture;
    let constant = (flat_color && flat_uv).then(|| modulate(colors[0], tex.sample(verts[0].uv.x, verts[0].uv.y)));
    if constant.is_some_and(|c| c[3] <= 0.0 && c[0] <= 0.0 && c[1] <= 0.0 && c[2] <= 0.0) {
        return;
    }
    let flat_texel = flat_uv.then(|| tex.sample(verts[0].uv.x, verts[0].uv.y));
    let inv = 1.0 / area as f32;

    for y in min_y..=max_y {
        let line = &mut band.rows[(y - band.top) as usize * band.width..][..band.width];
        let mut w = row;
        for x in min_x..=max_x {
            if w[0] + bias[0] > 0 && w[1] + bias[1] > 0 && w[2] + bias[2] > 0 {
                let src = match constant {
                    Some(c) => c,
                    None => {
                        let (l0, l1) = (w[0] as f32 * inv, w[1] as f32 * inv);
                        let l2 = 1.0 - l0 - l1;
                        let color = if flat_color {
                            colors[0]
                        } else {
                            let mut c = [0.0; 4];
                            for i in 0..4 {
                                c[i] = colors[0][i] * l0 + colors[1][i] * l1 + colors[2][i] * l2;
                            }
                            c
                        };
                        let texel = match flat_texel {
                            Some(t) => t,
                            None => {
                                let u = verts[0].uv.x * l0 + verts[1].uv.x * l1 + verts[2].uv.x * l2;
                                let v = verts[0].uv.y * l0 + verts[1].uv.y * l1 + verts[2].uv.y * l2;
                                tex.sample(u, v)
                            }
                        };
                        modulate(color, texel)
                    }
                };
                blend(&mut line[x as usize], src);
            }
            for k in 0..3 {
                w[k] += step_x[k];
            }
        }
        for k in 0..3 {
            row[k] += step_y[k];
        }
    }
}

/// Текстуры egui и отрисовка кадра.
#[derive(Default)]
pub struct Renderer {
    textures: HashMap<TextureId, Texture>,
}

impl Renderer {
    /// Новые и изменённые текстуры — до отрисовки кадра.
    pub fn set_textures(&mut self, delta: &TexturesDelta) {
        for (id, deltas) in &delta.set {
            for d in deltas {
                self.set(*id, d);
            }
        }
    }

    /// Освобождённые текстуры — после отрисовки кадра. Изменения считаются применёнными.
    pub fn free_textures(&mut self, mut delta: TexturesDelta) {
        for id in &delta.free {
            self.textures.remove(id);
        }
        delta.clear();
    }

    fn set(&mut self, id: TextureId, d: &ImageDelta) {
        let ImageData::Color(img) = &d.image;
        let [w, h] = img.resolution();
        let texels: Vec<[u8; 4]> = img.pixels().iter().map(|c| c.to_array()).collect();
        let linear = d.options.magnification == TextureFilter::Linear;
        match (d.pos, self.textures.get_mut(&id)) {
            (Some([x0, y0]), Some(t)) => {
                for y in 0..h {
                    for x in 0..w {
                        if x0 + x < t.width && y0 + y < t.height {
                            t.texels[(y0 + y) * t.width + x0 + x] = texels[y * w + x];
                        }
                    }
                }
            }
            _ => {
                self.textures.insert(id, Texture { width: w.max(1), height: h.max(1), texels: if texels.is_empty() { vec![[0; 4]] } else { texels }, linear });
            }
        }
    }

    /// Кадр целиком: заливка фона и все сетки по порядку. Полосы строк рисуются параллельно.
    pub fn paint(&self, canvas: &mut Canvas, background: Color32, primitives: &[ClippedPrimitive], ppp: f32) {
        let (w, h) = (canvas.width, canvas.height);
        if w == 0 || h == 0 {
            return;
        }
        let [r, g, b, _] = background.to_array();
        canvas.pixels.fill(pack([f32::from(r), f32::from(g), f32::from(b)]));
        let jobs: Vec<Job> = primitives
            .iter()
            .filter_map(|p| {
                let Primitive::Mesh(mesh) = &p.primitive else { return None };
                let texture = self.textures.get(&mesh.texture_id)?;
                Some(Job { mesh, clip: clip_rect(p.clip_rect, ppp, w, h)?, texture })
            })
            .collect();
        let threads = std::thread::available_parallelism().map_or(1, usize::from).clamp(1, 8);
        let band_rows = h.div_ceil(threads).max(32);
        let draw = |rows: &mut [u32], top: usize| {
            let mut band = Band { width: w, top: top as i64, bottom: (top + rows.len() / w) as i64, rows };
            for job in &jobs {
                for t in job.mesh.indices.as_chunks::<3>().0 {
                    draw_triangle(&mut band, job, ppp, [t[0] as usize, t[1] as usize, t[2] as usize]);
                }
            }
        };
        if band_rows >= h {
            draw(&mut canvas.pixels, 0);
            return;
        }
        std::thread::scope(|scope| {
            for (i, rows) in canvas.pixels.chunks_mut(band_rows * w).enumerate() {
                let draw = &draw;
                scope.spawn(move || draw(rows, i * band_rows));
            }
        });
    }
}

/// Кадры без окна: снимки страниц для проверки интерфейса (examples/screenshots.rs).
#[derive(Default)]
pub struct Headless {
    pub ctx: eframe::egui::Context,
    renderer: Renderer,
    pub canvas: Canvas,
    frame: u64,
}

impl Headless {
    /// Один кадр размером `size` пикселей при масштабе `ppp`. Время идёт по 50 мс на кадр.
    pub fn frame(&mut self, size: [usize; 2], ppp: f32, run: impl FnMut(&mut eframe::egui::Ui)) {
        use eframe::egui::{RawInput, ViewportId, pos2, vec2};
        self.frame += 1;
        let mut raw = RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(size[0] as f32 / ppp, size[1] as f32 / ppp))), time: Some(self.frame as f64 * 0.05), predicted_dt: 0.05, focused: true, ..Default::default() };
        raw.viewports.entry(ViewportId::ROOT).or_default().native_pixels_per_point = Some(ppp);
        let out = self.ctx.run_ui(raw, run);
        self.renderer.set_textures(&out.textures_delta);
        let primitives = self.ctx.tessellate(out.shapes, out.pixels_per_point);
        self.canvas.resize(size[0], size[1]);
        self.renderer.paint(&mut self.canvas, super::theme::BG, &primitives, out.pixels_per_point);
        self.renderer.free_textures(out.textures_delta);
    }

    pub fn png(&self) -> Vec<u8> {
        png(self.canvas.width, self.canvas.height, &self.canvas.rgb())
    }
}

/// PNG без сжатия: для снимков страниц хватает, зависимостей не нужно.
fn png(width: usize, height: usize, rgb: &[u8]) -> Vec<u8> {
    fn crc(data: &[u8]) -> u32 {
        let mut c = 0xFFFF_FFFFu32;
        for b in data {
            c ^= u32::from(*b);
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend(data);
        out.extend(&body);
        out.extend(crc(&body).to_be_bytes());
    }
    let mut raw = Vec::with_capacity((width * 3 + 1) * height);
    for row in rgb.chunks(width * 3) {
        raw.push(0);
        raw.extend(row);
    }
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (i, b) in blocks.iter().enumerate() {
        z.push(u8::from(i + 1 == blocks.len()));
        z.extend((b.len() as u16).to_le_bytes());
        z.extend((!(b.len() as u16)).to_le_bytes());
        z.extend(*b);
    }
    let (mut s1, mut s2) = (1u32, 0u32);
    for b in &raw {
        s1 = (s1 + u32::from(*b)) % 65_521;
        s2 = (s2 + s1) % 65_521;
    }
    z.extend((s2 << 16 | s1).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = vec![];
    ihdr.extend((width as u32).to_be_bytes());
    ihdr.extend((height as u32).to_be_bytes());
    ihdr.extend([8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::epaint::textures::TextureOptions;
    use eframe::egui::epaint::{ColorImage, ImageDelta, Vertex};
    use eframe::egui::{pos2, Pos2};
    use std::sync::Arc;

    fn white(r: &mut Renderer) {
        let img = ColorImage::new([1, 1], vec![Color32::WHITE]);
        let mut delta = TexturesDelta::default();
        delta.push(TextureId::Managed(0), ImageDelta::full(ImageData::Color(Arc::new(img)), TextureOptions::LINEAR));
        r.set_textures(&delta);
        r.free_textures(delta);
    }

    fn quad(rect: Rect, color: Color32) -> ClippedPrimitive {
        let mut mesh = Mesh::default();
        let v = |p: Pos2| Vertex { pos: p, uv: pos2(0.0, 0.0), color };
        mesh.vertices = vec![v(rect.left_top()), v(rect.right_top()), v(rect.right_bottom()), v(rect.left_bottom())];
        mesh.indices = vec![0, 1, 2, 0, 2, 3];
        ClippedPrimitive { clip_rect: Rect::EVERYTHING, primitive: Primitive::Mesh(mesh) }
    }

    #[test]
    fn opaque_and_translucent_quads_cover_exact_pixels_once() {
        let mut r = Renderer::default();
        white(&mut r);
        let mut c = Canvas::default();
        c.resize(8, 8);
        let half = Color32::from_rgba_premultiplied(100, 0, 0, 128);
        r.paint(&mut c, Color32::BLACK, &[quad(Rect::from_min_max(pos2(2.0, 2.0), pos2(6.0, 6.0)), half)], 1.0);
        // Общая диагональ двух треугольников не закрашена дважды
        let inside: Vec<u32> = (2..6).flat_map(|y| (2..6).map(move |x| (x, y))).map(|(x, y)| c.pixels[y * 8 + x]).collect();
        assert!(inside.iter().all(|p| *p == 100 << 16), "{inside:x?}");
        assert_eq!(c.pixels[8 + 1], 0);
        assert_eq!(c.pixels[6 * 8 + 6], 0);
        r.paint(&mut c, Color32::from_rgb(10, 20, 30), &[quad(Rect::from_min_max(pos2(0.0, 0.0), pos2(8.0, 8.0)), Color32::WHITE)], 1.0);
        assert!(c.pixels.iter().all(|p| *p == 0xFF_FFFF));
    }

    #[test]
    fn clip_rect_and_scale_are_respected() {
        let mut r = Renderer::default();
        white(&mut r);
        let mut c = Canvas::default();
        c.resize(64, 64);
        let mut q = quad(Rect::from_min_max(pos2(0.0, 0.0), pos2(32.0, 32.0)), Color32::WHITE);
        q.clip_rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(10.0, 32.0));
        r.paint(&mut c, Color32::BLACK, &[q], 2.0);
        assert_eq!(c.pixels[5 * 64 + 19], 0xFF_FFFF);
        assert_eq!(c.pixels[5 * 64 + 20], 0, "отсечение 10 точек × 2");
        assert_eq!(c.pixels[63 * 64 + 5], 0xFF_FFFF, "масштаб 2: 32 точки — 64 пикселя");
    }

    #[test]
    fn png_has_valid_structure() {
        let data = png(2, 1, &[255, 0, 0, 0, 255, 0]);
        assert!(data.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(data.ends_with(&[0xAE, 0x42, 0x60, 0x82]), "CRC блока IEND");
    }
}
