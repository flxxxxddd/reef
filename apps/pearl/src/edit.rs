//! what is done to a picture: a list of steps over the file as it is. Nothing is written until it is saved
use std::fs;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use coral::model::{self, Kind, ext};
use coral::{thumbs, trash};
use gpui::RenderImage;
use image::codecs::{jpeg::JpegEncoder, png::PngEncoder, webp::WebPEncoder};
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, RgbaImage};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Pen,
    Marker,
    Arrow,
    Box,
    Oval,
    Hide,
}

/// in the pixels of the picture
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub tool: Tool,
    pub points: Vec<(f32, f32)>,
    pub color: [u8; 3],
    pub width: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Turn(u8),
    Mirror,
    Crop { x: u32, y: u32, w: u32, h: u32 },
    Draw(Mark),
}

/// ready for the screen
#[derive(Clone)]
pub struct Shot {
    pub img: Arc<RenderImage>,
    pub w: u32,
    pub h: u32,
    pub moves: bool,
}

/// larger ones don't fit into the memory of some cards as one piece
const EDGE: u32 = 8192;

pub fn shot(i: &DynamicImage) -> Shot {
    let (w, h) = (i.width(), i.height());
    let small = (w.max(h) > EDGE).then(|| i.thumbnail(EDGE, EDGE));
    Shot {
        img: Arc::new(thumbs::render(small.unwrap_or_else(|| i.clone()))),
        w,
        h,
        moves: false,
    }
}

pub fn opens(name: &str) -> bool {
    matches!(Kind::of(name, 0), Kind::Image | Kind::Vector)
        && !matches!(ext(name).as_str(), "fig" | "sketch")
}

/// every pixel of it
pub fn read(p: &Path) -> Option<DynamicImage> {
    let kind = Kind::of(&p.to_string_lossy(), 0);
    if kind == Kind::Vector && ext(&p.to_string_lossy()).starts_with("svg") {
        return thumbs::foreign(p, kind, 2048);
    }
    thumbs::decode(p).or_else(|| {
        let mut a = std::ffi::OsString::from(p);
        a.push("[0]");
        image::load_from_memory(&thumbs::output(
            Command::new("magick")
                .arg(a)
                .args(["-auto-orient", "png:-"]),
            30,
        )?)
        .ok()
    })
}

pub fn look(p: &Path) -> Option<Shot> {
    if let Some(i) = thumbs::animated(p) {
        let s = i.size(0);
        return Some(Shot {
            w: s.width.0 as u32,
            h: s.height.0 as u32,
            img: Arc::new(i),
            moves: true,
        });
    }
    read(p).map(|i| shot(&i))
}

pub fn apply(mut i: DynamicImage, steps: &[Step]) -> DynamicImage {
    for s in steps {
        i = match s {
            Step::Turn(n) => match n % 4 {
                1 => i.rotate90(),
                2 => i.rotate180(),
                3 => i.rotate270(),
                _ => i,
            },
            Step::Mirror => i.fliph(),
            Step::Crop { x, y, w, h } => i.crop_imm(*x, *y, *w, *h),
            Step::Draw(m) => {
                let mut b = i.into_rgba8();
                draw(&mut b, m);
                b.into()
            }
        }
    }
    i
}

type Line = ((f32, f32), (f32, f32));

/// what a mark is made of; the window draws the same lines while the hand still moves
pub fn lines(m: &Mark) -> Vec<Line> {
    let (Some(&a), Some(&b)) = (m.points.first(), m.points.last()) else {
        return vec![];
    };
    match m.tool {
        Tool::Pen | Tool::Marker => {
            if m.points.len() < 2 {
                vec![(a, a)]
            } else {
                m.points.windows(2).map(|w| (w[0], w[1])).collect()
            }
        }
        Tool::Arrow => {
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let len = dx.hypot(dy).max(0.01);
            let head = (m.width * 4.5).min(len * 0.6);
            let side = |r: f32| {
                let (s, c) = r.sin_cos();
                let (x, y) = (-dx / len * head, -dy / len * head);
                (b, (b.0 + x * c - y * s, b.1 + x * s + y * c))
            };
            vec![(a, b), side(0.55), side(-0.55)]
        }
        Tool::Box => {
            let (c, d) = ((b.0, a.1), (a.0, b.1));
            vec![(a, c), (c, b), (b, d), (d, a)]
        }
        Tool::Oval => {
            let (cx, cy, rx, ry) = (
                (a.0 + b.0) / 2.,
                (a.1 + b.1) / 2.,
                (b.0 - a.0).abs() / 2.,
                (b.1 - a.1).abs() / 2.,
            );
            let at = |i: usize| {
                let t = i as f32 / 72. * std::f32::consts::TAU;
                (cx + rx * t.cos(), cy + ry * t.sin())
            };
            (0..72).map(|i| (at(i), at(i + 1))).collect()
        }
        Tool::Hide => vec![],
    }
}

fn draw(b: &mut RgbaImage, m: &Mark) {
    let (w, h) = (b.width() as f32, b.height() as f32);
    let (Some(&p), Some(&q)) = (m.points.first(), m.points.last()) else {
        return;
    };
    if m.tool == Tool::Hide {
        let (x0, y0) = (
            p.0.min(q.0).clamp(0., w) as u32,
            p.1.min(q.1).clamp(0., h) as u32,
        );
        let (x1, y1) = (
            p.0.max(q.0).clamp(0., w).ceil() as u32,
            p.1.max(q.1).clamp(0., h).ceil() as u32,
        );
        // so coarse that letters can't be guessed from what is left
        let cell = ((x1 - x0).min(y1 - y0) / 3).max(12);
        for cy in (y0..y1).step_by(cell as usize) {
            for cx in (x0..x1).step_by(cell as usize) {
                let (ex, ey) = ((cx + cell).min(x1), (cy + cell).min(y1));
                let mut sum = [0u64; 4];
                for y in cy..ey {
                    for x in cx..ex {
                        for (s, v) in sum.iter_mut().zip(b.get_pixel(x, y).0) {
                            *s += v as u64
                        }
                    }
                }
                let n = ((ex - cx) * (ey - cy)).max(1) as u64;
                let c = image::Rgba(sum.map(|s| (s / n) as u8));
                for y in cy..ey {
                    for x in cx..ex {
                        b.put_pixel(x, y, c)
                    }
                }
            }
        }
        return;
    }
    let l = lines(m);
    let r = m.width / 2.;
    let pad = r + 1.;
    let all = l.iter().flat_map(|(a, b)| [*a, *b]);
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0f32, 0f32);
    for (x, y) in all {
        x0 = x0.min(x - pad);
        y0 = y0.min(y - pad);
        x1 = x1.max(x + pad);
        y1 = y1.max(y + pad)
    }
    let (x0, y0, x1, y1) = (
        x0.clamp(0., w) as usize,
        y0.clamp(0., h) as usize,
        x1.clamp(0., w).ceil() as usize,
        y1.clamp(0., h).ceil() as usize,
    );
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let wide = x1 - x0;
    // where lines cross, the marker stays as pale as everywhere
    let mut mask = vec![0f32; wide * (y1 - y0)];
    for (a, c) in l {
        let (dx, dy) = (c.0 - a.0, c.1 - a.1);
        let len = dx * dx + dy * dy;
        let span = |u: f32, v: f32, lo: usize, hi: usize| {
            (
                (u.min(v) - pad).max(lo as f32) as usize,
                ((u.max(v) + pad).ceil().max(0.) as usize).min(hi),
            )
        };
        let ((fx, tx), (fy, ty)) = (span(a.0, c.0, x0, x1), span(a.1, c.1, y0, y1));
        for y in fy..ty {
            for x in fx..tx {
                let (px, py) = (x as f32 + 0.5 - a.0, y as f32 + 0.5 - a.1);
                let t = if len > 0. {
                    ((px * dx + py * dy) / len).clamp(0., 1.)
                } else {
                    0.
                };
                let k = (r + 0.5 - (px - dx * t).hypot(py - dy * t)).clamp(0., 1.);
                let at = &mut mask[(y - y0) * wide + x - x0];
                *at = at.max(k);
            }
        }
    }
    let loud = if m.tool == Tool::Marker { 0.4 } else { 1. };
    for (i, k) in mask.into_iter().enumerate().filter(|x| x.1 > 0.) {
        let p = b.get_pixel_mut((i % wide + x0) as u32, (i / wide + y0) as u32);
        let (k, under) = (k * loud, p.0[3] as f32 / 255.);
        let a = k + under * (1. - k);
        for c in 0..3 {
            p.0[c] = ((m.color[c] as f32 * k + p.0[c] as f32 * under * (1. - k)) / a).round() as u8
        }
        p.0[3] = (a * 255.).round() as u8;
    }
}

/// a frame pulled by one of its sides (-1, 0, 1 for each direction), kept inside of the picture; `ratio` is wide / high
pub fn pull(
    r: [f32; 4],
    gx: i8,
    gy: i8,
    d: (f32, f32),
    ratio: Option<f32>,
    w: f32,
    h: f32,
) -> [f32; 4] {
    const LEAST: f32 = 8.;
    let [x, y, rw, rh] = r;
    if gx == 0 && gy == 0 {
        return [
            (x + d.0).clamp(0., (w - rw).max(0.)),
            (y + d.1).clamp(0., (h - rh).max(0.)),
            rw,
            rh,
        ];
    }
    let (mut l, mut t, mut e, mut b) = (x, y, x + rw, y + rh);
    if gx < 0 {
        l = (l + d.0).clamp(0., (e - LEAST).max(0.))
    } else if gx > 0 {
        e = (e + d.0).clamp((l + LEAST).min(w), w)
    }
    if gy < 0 {
        t = (t + d.1).clamp(0., (b - LEAST).max(0.))
    } else if gy > 0 {
        b = (b + d.1).clamp((t + LEAST).min(h), h)
    }
    if let Some(k) = ratio {
        let (cx, cy) = ((l + e) / 2., (t + b) / 2.);
        // the room to the walls from the side that stays
        let most_w = match gx {
            0 => 2. * cx.min(w - cx),
            g if g < 0 => e,
            _ => w - l,
        };
        let most_h = match gy {
            0 => 2. * cy.min(h - cy),
            g if g < 0 => b,
            _ => h - t,
        };
        let nw = if gx == 0 { (b - t) * k } else { e - l }
            .min(most_w)
            .min(most_h * k);
        let nh = nw / k;
        match gx {
            0 => {
                l = cx - nw / 2.;
                e = cx + nw / 2.
            }
            g if g < 0 => l = e - nw,
            _ => e = l + nw,
        }
        match gy {
            0 => {
                t = cy - nh / 2.;
                b = cy + nh / 2.
            }
            g if g < 0 => t = b - nh,
            _ => b = t + nh,
        }
    }
    [l, t, e - l, b - t]
}

/// the largest frame of a shape
pub fn whole(ratio: Option<f32>, w: f32, h: f32) -> [f32; 4] {
    let Some(k) = ratio else {
        return [0., 0., w, h];
    };
    let nw = w.min(h * k);
    [(w - nw) / 2., (h - nw / k) / 2., nw, nw / k]
}

// ─── writing ───

pub fn writes(name: &str) -> bool {
    matches!(
        ext(name).as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "tif" | "tiff" | "qoi"
    )
}

/// the camera, the day, the colours: they stay with the picture. It is upright already, so the note about turning goes
fn notes(p: &Path) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
    let Some(mut d) = ImageReader::open(p)
        .ok()
        .and_then(|r| r.with_guessed_format().ok())
        .and_then(|r| r.into_decoder().ok())
    else {
        return (None, None);
    };
    let mut exif = d.exif_metadata().ok().flatten();
    if let Some(e) = &mut exif {
        let _ = Orientation::remove_from_exif_chunk(e);
    }
    (exif, d.icc_profile().ok().flatten())
}

fn encode(
    i: &DynamicImage,
    name: &str,
    from: &Path,
    to: &mut BufWriter<fs::File>,
) -> Result<(), String> {
    let (exif, icc) = notes(from);
    fn put(
        mut e: impl ImageEncoder,
        i: &DynamicImage,
        exif: Option<Vec<u8>>,
        icc: Option<Vec<u8>>,
    ) -> Result<(), String> {
        if let Some(x) = exif {
            e.set_exif_metadata(x).ok();
        }
        if let Some(x) = icc {
            e.set_icc_profile(x).ok();
        }
        i.write_with_encoder(e).map_err(|e| e.to_string())
    }
    match ext(name).as_str() {
        "jpg" | "jpeg" => put(
            JpegEncoder::new_with_quality(to, 94),
            &DynamicImage::from(flat(i)),
            exif,
            icc,
        ),
        "png" => put(PngEncoder::new(to), i, exif, icc),
        "webp" => put(
            WebPEncoder::new_lossless(to),
            &DynamicImage::from(i.to_rgba8()),
            exif,
            icc,
        ),
        x => {
            let f =
                ImageFormat::from_extension(x).ok_or("this kind of picture can't be written")?;
            // these want to jump around in the file
            let mut b = std::io::Cursor::new(vec![]);
            i.write_to(&mut b, f)
                .or_else(|_| {
                    b.get_mut().clear();
                    b.set_position(0);
                    DynamicImage::from(i.to_rgba8()).write_to(&mut b, f)
                })
                .map_err(|e| e.to_string())?;
            to.write_all(b.get_ref()).map_err(|e| e.to_string())
        }
    }
}

/// jpeg knows nothing of glass: white is under it
fn flat(i: &DynamicImage) -> image::RgbImage {
    if !i.color().has_alpha() {
        return i.to_rgb8();
    }
    let b = i.to_rgba8();
    image::RgbImage::from_fn(b.width(), b.height(), |x, y| {
        let [r, g, b, a] = b.get_pixel(x, y).0;
        let k = |c: u8| ((c as u32 * a as u32 + 255 * (255 - a as u32)) / 255) as u8;
        image::Rgb([k(r), k(g), k(b)])
    })
}

/// writes beside the file and puts it there whole. `over`: into the place of the old one, which goes to the trash
pub fn save(i: &DynamicImage, from: &Path, over: bool) -> Result<PathBuf, String> {
    let from = &fs::canonicalize(from).map_err(|e| e.to_string())?;
    let name = from
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let good = writes(&name);
    let to = if good {
        from.clone()
    } else {
        from.with_extension("png")
    };
    let tmp = from.with_file_name(format!(".{name}.{}.new", std::process::id()));
    let done = (|| {
        let mut f = BufWriter::new(fs::File::create(&tmp).map_err(|e| e.to_string())?);
        encode(i, &to.to_string_lossy(), from, &mut f)?;
        f.into_inner()
            .map_err(|e| e.to_string())?
            .sync_all()
            .map_err(|e| e.to_string())?;
        if let Ok(m) = fs::metadata(from) {
            fs::set_permissions(&tmp, m.permissions()).ok();
        }
        if let Some(e) = model::Entry::read(from)
            && !e.tags.is_empty()
        {
            model::write_tags(&tmp, &e.tags).ok();
        }
        if over && good {
            let old = trash::trash(from)
                .map_err(|e| format!("the old one can't be kept in the trash: {e}"))?;
            if let Err(e) = trash::rename_new(&tmp, &to) {
                trash::put_back(&old, from).ok();
                return Err(e.to_string());
            }
            return Ok(to.clone());
        }
        let to = trash::free(&to);
        trash::rename_new(&tmp, &to).map_err(|e| e.to_string())?;
        Ok(to)
    })();
    if done.is_err() {
        fs::remove_file(&tmp).ok();
    }
    done
}

// ─── another format ───

/// the name of it, whether its quality can be chosen
pub const KINDS: [(&str, bool); 9] = [
    ("jpg", true),
    ("png", false),
    ("webp", true),
    ("avif", true),
    ("jxl", true),
    ("gif", false),
    ("tiff", false),
    ("ico", false),
    ("pdf", true),
];

#[derive(Clone, Copy, Debug)]
pub struct Out {
    pub kind: usize,
    pub quality: u8,
    pub scale: u32,
}

/// writes a new file into `dir`, the old one is not touched
pub fn export(
    p: &Path,
    base: Option<DynamicImage>,
    steps: &[Step],
    o: Out,
    dir: &Path,
) -> Result<PathBuf, String> {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let (kind, lossy) = KINDS[o.kind % KINDS.len()];
    let id = format!(
        "{}-{}",
        std::process::id(),
        N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let (mid, tmp) = (
        std::env::temp_dir().join(format!("photos-{id}.png")),
        dir.join(format!(".photos-{id}.{kind}")),
    );
    let done = (|| {
        let moves =
            steps.is_empty() && matches!(kind, "gif" | "webp") && thumbs::animated(p).is_some();
        let mut c = Command::new("magick");
        if moves {
            c.arg(p).arg("-coalesce");
        } else {
            let i = apply(
                base.or_else(|| read(p))
                    .ok_or("this picture can't be read")?,
                steps,
            );
            let mut f = BufWriter::new(fs::File::create(&mid).map_err(|e| e.to_string())?);
            encode(&i, "x.png", p, &mut f)?;
            f.flush().map_err(|e| e.to_string())?;
            c.arg(&mid);
        }
        if o.scale < 100 {
            c.args(["-resize", &format!("{}%", o.scale.max(1))]);
        }
        // an icon can't be larger
        if kind == "ico" {
            c.args(["-resize", "256x256>"]);
        }
        if matches!(kind, "jpg" | "pdf") {
            c.args(["-background", "white", "-alpha", "remove", "-alpha", "off"]);
        }
        if lossy {
            c.args(["-quality", &o.quality.to_string()]);
        }
        let mut to = std::ffi::OsString::from(format!("{kind}:"));
        to.push(&tmp);
        let r = c.arg(to).output().map_err(|e| format!("magick: {e}"))?;
        if !r.status.success() || !tmp.exists() {
            return Err(String::from_utf8_lossy(&r.stderr)
                .lines()
                .next()
                .unwrap_or("it did not work")
                .to_string());
        }
        let name = p
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let to = trash::free(&dir.join(format!("{}.{kind}", model::split_name(&name).0)));
        trash::rename_new(&tmp, &to).map_err(|e| e.to_string())?;
        Ok(to)
    })();
    fs::remove_file(&mid).ok();
    if done.is_err() {
        fs::remove_file(&tmp).ok();
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    use image::Rgba;

    fn flag() -> DynamicImage {
        RgbaImage::from_fn(40, 20, |x, _| {
            if x < 20 {
                Rgba([255, 0, 0, 255])
            } else {
                Rgba([0, 0, 255, 255])
            }
        })
        .into()
    }

    #[test]
    fn steps() {
        let i = apply(flag(), &[Step::Turn(1)]);
        assert_eq!((i.width(), i.height()), (20, 40));
        assert_eq!(i.to_rgba8().get_pixel(5, 2).0, [255, 0, 0, 255]);
        assert_eq!(
            apply(flag(), &[Step::Mirror]).to_rgba8().get_pixel(2, 2).0,
            [0, 0, 255, 255]
        );
        let i = apply(
            flag(),
            &[Step::Crop {
                x: 25,
                y: 5,
                w: 10,
                h: 8,
            }],
        );
        assert_eq!(
            (i.width(), i.height(), i.to_rgba8().get_pixel(0, 0).0),
            (10, 8, [0, 0, 255, 255])
        );
        assert_eq!(
            apply(flag(), &[Step::Turn(1), Step::Turn(3)]).to_rgba8(),
            flag().to_rgba8()
        );
    }

    #[test]
    fn marks() {
        let m = |tool, points: &[(f32, f32)]| {
            Step::Draw(Mark {
                tool,
                points: points.to_vec(),
                color: [0, 255, 0],
                width: 4.,
            })
        };
        let i = apply(flag(), &[m(Tool::Pen, &[(2., 10.), (18., 10.)])]).to_rgba8();
        assert_eq!(
            (i.get_pixel(10, 10).0, i.get_pixel(10, 3).0),
            ([0, 255, 0, 255], [255, 0, 0, 255])
        );
        let i = apply(
            flag(),
            &[m(Tool::Marker, &[(2., 10.), (18., 10.), (2., 10.)])],
        )
        .to_rgba8();
        assert_eq!(i.get_pixel(10, 10).0, [153, 102, 0, 255]);
        let i = apply(flag(), &[m(Tool::Hide, &[(4., 0.), (28., 20.)])]).to_rgba8();
        let p = i.get_pixel(20, 5).0;
        assert!(p[0] > 60 && p[2] > 60, "{p:?}");
        // out of the picture, and nothing at all
        for t in [
            Tool::Pen,
            Tool::Marker,
            Tool::Arrow,
            Tool::Box,
            Tool::Oval,
            Tool::Hide,
        ] {
            for v in [
                vec![],
                vec![(5., 5.)],
                vec![(-90., -50.), (400., 300.)],
                vec![(100., 100.), (120., 130.)],
            ] {
                apply(flag(), &[m(t, &v)]);
            }
        }
    }

    #[test]
    fn frames() {
        let r = [10., 10., 40., 20.];
        assert_eq!(
            pull(r, 0, 0, (-50., 500.), None, 100., 60.),
            [0., 40., 40., 20.]
        );
        assert_eq!(
            pull(r, 1, 1, (900., 900.), None, 100., 60.),
            [10., 10., 90., 50.]
        );
        assert_eq!(
            pull(r, -1, 0, (900., 0.), None, 100., 60.),
            [42., 10., 8., 20.]
        );
        for (gx, gy) in [(1, 1), (-1, -1), (1, -1), (0, 1), (-1, 0)] {
            for d in [(30., 5.), (-300., 300.), (300., -300.)] {
                let [x, y, w, h] = pull(whole(Some(1.), 100., 60.), gx, gy, d, Some(1.), 100., 60.);
                assert!(
                    (w - h).abs() < 0.01
                        && x >= -0.01
                        && y >= -0.01
                        && x + w <= 100.01
                        && y + h <= 60.01,
                    "{gx} {gy} {d:?}: {x} {y} {w} {h}"
                );
            }
        }
        assert_eq!(whole(Some(2.), 100., 60.), [0., 5., 100., 50.]);
    }

    #[test]
    fn exported() {
        let d = coral::testing::tree("exported");
        let p = d.join("a.png");
        flag().save(&p).unwrap();
        for (k, (n, _)) in KINDS.iter().enumerate() {
            let to = export(
                &p,
                None,
                &[Step::Turn(1)],
                Out {
                    kind: k,
                    quality: 80,
                    scale: 50,
                },
                &d,
            )
            .unwrap_or_else(|e| panic!("{n}: {e}"));
            assert!(
                fs::metadata(&to).unwrap().len() > 20 && to.extension().unwrap() == *n,
                "{n}"
            );
            if matches!(*n, "jpg" | "png" | "webp" | "gif" | "tiff") {
                assert_eq!(image::image_dimensions(&to).unwrap(), (10, 20), "{n}")
            }
        }
        assert!(d.join("a (2).png").exists() && image::image_dimensions(&p).unwrap() == (40, 20));
        assert!(
            !fs::read_dir(&d)
                .unwrap()
                .flatten()
                .any(|e| e.file_name().to_string_lossy().starts_with('.'))
        );
        fs::remove_dir_all(d).ok();
    }

    #[test]
    fn saved() {
        let d = coral::testing::tree("saved");
        let p = d.join("a.png");
        flag().save(&p).unwrap();
        model::write_tags(&p, &["love".into()]).ok();
        let tags = model::Entry::read(&p).unwrap().tags;
        let new = apply(flag(), &[Step::Turn(1)]);
        assert_eq!(save(&new, &p, true).unwrap(), fs::canonicalize(&p).unwrap());
        assert_eq!(image::image_dimensions(&p).unwrap(), (20, 40));
        assert_eq!(model::Entry::read(&p).unwrap().tags, tags);
        // the old one waits in the trash
        let old = trash::trashed()
            .into_iter()
            .find(|t| t.1.ends_with("a.png") && t.1.starts_with(fs::canonicalize(&d).unwrap()))
            .unwrap();
        assert_eq!(image::image_dimensions(&old.0).unwrap(), (40, 20));
        assert!(save(&new, &p, false).unwrap().ends_with("a (2).png"));
        fs::copy(&p, d.join("b.gif")).unwrap();
        assert!(
            save(&new, &d.join("b.gif"), true)
                .unwrap()
                .ends_with("b.png")
        );
        // the camera is remembered, the turn is not
        let mut j = JpegEncoder::new(fs::File::create(d.join("c.jpg")).unwrap());
        let tiff = [
            b"II*\0\x08\0\0\0\x02\0".as_slice(),
            &[0x10, 1, 2, 0, 4, 0, 0, 0, b'c', b'a', b'm', 0],
            &[0x12, 1, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0],
            &[0, 0, 0, 0],
        ]
        .concat();
        j.set_exif_metadata(tiff).unwrap();
        DynamicImage::from(flag().to_rgb8())
            .write_with_encoder(j)
            .unwrap();
        let i = read(&d.join("c.jpg")).unwrap();
        assert_eq!((i.width(), i.height()), (20, 40));
        save(&i, &d.join("c.jpg"), true).unwrap();
        let i = read(&d.join("c.jpg")).unwrap();
        assert_eq!((i.width(), i.height()), (20, 40));
        let e = notes(&d.join("c.jpg")).0.unwrap();
        assert!(e.windows(3).any(|w| w == b"cam"));
        assert!(
            !fs::read_dir(&d)
                .unwrap()
                .flatten()
                .any(|e| e.file_name().to_string_lossy().ends_with(".new"))
        );
        fs::remove_dir_all(d).ok();
    }
}
