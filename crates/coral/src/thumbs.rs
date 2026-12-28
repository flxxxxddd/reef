//! small pictures of files: made by a few threads, shared with other programs through ~/.cache/thumbnails
use std::collections::HashMap;
use std::fs;
use std::io::{BufWriter, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use gpui::{App, Global, RenderImage};
use image::{AnimationDecoder, DynamicImage, Frame, ImageDecoder, ImageReader};
use md5::{Digest, Md5};

use crate::model::{Entry, Kind, ext, uri};
use crate::store::cache_home;

pub type Key = (PathBuf, i64, bool);

enum Slot {
    Asked,
    None,
    Ready(Arc<RenderImage>, u64),
}

/// lives with the windows; the threads only see the queue
#[derive(Default)]
pub struct Thumbs {
    slots: HashMap<Key, Slot>,
    clock: u64,
}

impl Global for Thumbs {}

const KEEP: usize = 900;

struct Queue {
    list: Mutex<Vec<(Key, Kind)>>,
    wake: Condvar,
}

fn queue() -> &'static Queue {
    static Q: OnceLock<Queue> = OnceLock::new();
    Q.get_or_init(|| Queue {
        list: Mutex::new(vec![]),
        wake: Condvar::new(),
    })
}

/// starts the threads; what they made comes through the channel
pub fn begin() -> async_channel::Receiver<(Key, Option<Arc<RenderImage>>)> {
    let (tx, rx) = async_channel::unbounded();
    let n = std::thread::available_parallelism()
        .map(|n| n.get() / 2)
        .unwrap_or(2)
        .clamp(2, 6);
    for _ in 0..n {
        let tx = tx.clone();
        std::thread::Builder::new()
            .name("thumbs".into())
            .spawn(move || {
                // SAFETY: only the niceness of this thread
                unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 10) };
                loop {
                    let (k, kind) = {
                        let q = queue();
                        let mut l = q.list.lock().unwrap();
                        loop {
                            // the last asked for is what is on the screen now
                            if let Some(x) = l.pop() {
                                break x;
                            }
                            l = q.wake.wait(l).unwrap();
                        }
                    };
                    let img = std::panic::catch_unwind(|| {
                        make(&k.0, k.1, kind, if k.2 { 512 } else { 256 })
                    })
                    .ok()
                    .flatten()
                    .map(|i| Arc::new(render(i)));
                    if tx.send_blocking((k, img)).is_err() {
                        return;
                    }
                }
            })
            .ok();
    }
    rx
}

pub fn render(i: DynamicImage) -> RenderImage {
    let mut d = i.into_rgba8();
    for p in d.as_chunks_mut::<4>().0 {
        p.swap(0, 2)
    }
    RenderImage::new(vec![Frame::new(d)])
}

impl Thumbs {
    pub fn get(e: &Entry, big: bool, cx: &mut App) -> Option<Arc<RenderImage>> {
        if e.dir || e.broken || !e.kind.thumb() || e.size == 0 {
            return None;
        }
        let key = (e.path.clone(), e.mtime, big);
        let t = cx.default_global::<Thumbs>();
        t.clock += 1;
        let now = t.clock;
        match t.slots.get_mut(&key) {
            Some(Slot::Ready(i, at)) => {
                *at = now;
                Some(i.clone())
            }
            Some(_) => None,
            None => {
                t.slots.insert(key.clone(), Slot::Asked);
                let q = queue();
                let mut l = q.list.lock().unwrap();
                l.push((key, e.kind));
                // what scrolled away long ago is asked for again when it comes back
                if l.len() > 400 {
                    let old: Vec<_> = l.drain(..100).collect();
                    for (k, _) in old {
                        t.slots.remove(&k);
                    }
                }
                q.wake.notify_one();
                // the other size is better than nothing
                let other = (e.path.clone(), e.mtime, !big);
                match t.slots.get(&other) {
                    Some(Slot::Ready(i, _)) => Some(i.clone()),
                    _ => None,
                }
            }
        }
    }

    pub fn put(key: Key, img: Option<Arc<RenderImage>>, cx: &mut App) {
        let t = cx.default_global::<Thumbs>();
        let now = t.clock;
        t.slots.insert(
            key,
            match img {
                Some(i) => Slot::Ready(i, now),
                None => Slot::None,
            },
        );
        if t.slots.len() > KEEP + 100 {
            let mut v: Vec<(u64, Key)> = t
                .slots
                .iter()
                .filter_map(|(k, s)| {
                    if let Slot::Ready(_, at) = s {
                        Some((*at, k.clone()))
                    } else {
                        None
                    }
                })
                .collect();
            v.sort_by_key(|x| x.0);
            let gone: Vec<_> = v
                .into_iter()
                .take(200)
                .filter_map(|(_, k)| {
                    if let Some(Slot::Ready(i, _)) = t.slots.remove(&k) {
                        Some(i)
                    } else {
                        None
                    }
                })
                .collect();
            for i in gone {
                cx.drop_image(i, None)
            }
        }
    }

    pub fn clear(cx: &mut App) {
        let t = std::mem::take(cx.default_global::<Thumbs>());
        for s in t.slots.into_values() {
            if let Slot::Ready(i, _) = s {
                cx.drop_image(i, None)
            }
        }
    }
}

pub fn cached(p: &Path, size: u32) -> PathBuf {
    let h: String = Md5::digest(uri(p).as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    cache_home()
        .join("thumbnails")
        .join(if size > 256 { "x-large" } else { "large" })
        .join(format!("{h}.png"))
}

/// the time of the file that the picture was made from, written inside it
fn stamp(png: &Path) -> Option<i64> {
    let mut f = std::io::BufReader::new(fs::File::open(png).ok()?);
    let mut head = [0u8; 8];
    f.read_exact(&mut head).ok()?;
    loop {
        let mut h = [0u8; 8];
        f.read_exact(&mut h).ok()?;
        let n = u32::from_be_bytes(h[..4].try_into().unwrap()) as usize;
        if &h[4..] == b"IDAT" || n > 1 << 20 {
            return None;
        }
        let mut d = vec![0u8; n + 4];
        f.read_exact(&mut d).ok()?;
        if &h[4..] == b"tEXt"
            && let Some(v) = d[..n].strip_prefix(b"Thumb::MTime\0")
        {
            return std::str::from_utf8(v).ok()?.split('.').next()?.parse().ok();
        }
    }
}

fn keep(to: &Path, src: &Path, mtime: i64, i: &DynamicImage) -> Option<()> {
    fs::create_dir_all(to.parent()?).ok()?;
    let tmp = to.with_extension(format!(
        "{}-{:?}.tmp",
        std::process::id(),
        std::thread::current().id()
    ));
    {
        let rgba = i.to_rgba8();
        let mut e = png::Encoder::new(
            BufWriter::new(fs::File::create(&tmp).ok()?),
            rgba.width(),
            rgba.height(),
        );
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.set_compression(png::Compression::Fast);
        e.add_text_chunk("Thumb::URI".into(), uri(src)).ok()?;
        e.add_text_chunk("Thumb::MTime".into(), mtime.to_string())
            .ok()?;
        e.add_text_chunk("Software".into(), "reef".into()).ok()?;
        let mut w = e.write_header().ok()?;
        w.write_image_data(&rgba).ok()?;
    }
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600)).ok();
    fs::rename(&tmp, to).ok()
}

/// the output of a helper, which gets no more than some seconds
pub fn output(c: &mut Command, secs: u64) -> Option<Vec<u8>> {
    let mut p = c
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut o = p.stdout.take()?;
    let r = std::thread::spawn(move || {
        let mut v = vec![];
        o.read_to_end(&mut v).ok();
        v
    });
    let t = Instant::now();
    loop {
        match p.try_wait() {
            Ok(Some(s)) => {
                let v = r.join().ok()?;
                return (s.success() && !v.is_empty()).then_some(v);
            }
            Ok(None) if t.elapsed() < Duration::from_secs(secs) => {
                std::thread::sleep(Duration::from_millis(5))
            }
            _ => {
                p.kill().ok();
                p.wait().ok();
                return None;
            }
        }
    }
}

/// a picture by our own decoder, turned the way the camera was held
pub fn decode(p: &Path) -> Option<DynamicImage> {
    let mut r = ImageReader::open(p).ok()?.with_guessed_format().ok()?;
    let mut l = image::Limits::default();
    l.max_alloc = Some(1 << 30);
    r.limits(l);
    let mut d = r.into_decoder().ok()?;
    let o = d.orientation().ok();
    let mut i = DynamicImage::from_decoder(d).ok()?;
    if let Some(o) = o {
        i.apply_orientation(o)
    }
    Some(i)
}

/// a picture that moves
pub fn animated(p: &Path) -> Option<RenderImage> {
    let f = std::io::BufReader::new(fs::File::open(p).ok()?);
    let frames: Vec<Frame> = match ext(&p.to_string_lossy()).as_str() {
        "gif" => image::codecs::gif::GifDecoder::new(f)
            .ok()?
            .into_frames()
            .take(400)
            .filter_map(Result::ok)
            .collect(),
        "webp" => {
            let d = image::codecs::webp::WebPDecoder::new(f).ok()?;
            if !d.has_animation() {
                return None;
            }
            d.into_frames().take(400).filter_map(Result::ok).collect()
        }
        _ => return None,
    };
    if frames.len() < 2 || frames.iter().map(|f| f.buffer().len()).sum::<usize>() > 600 << 20 {
        return None;
    }
    Some(RenderImage::new(
        frames
            .into_iter()
            .map(|mut f| {
                for p in f.buffer_mut().as_chunks_mut::<4>().0 {
                    p.swap(0, 2)
                }
                f
            })
            .collect::<Vec<_>>(),
    ))
}

/// by the tools of the system, for what we can't read
pub fn foreign(p: &Path, kind: Kind, size: u32) -> Option<DynamicImage> {
    let s = size.to_string();
    let bytes = match kind {
        Kind::Vector
            if p.extension().is_some_and(|e| {
                e.eq_ignore_ascii_case("svg") || e.eq_ignore_ascii_case("svgz")
            }) =>
        {
            output(
                Command::new("rsvg-convert")
                    .args(["-a", "-w", &s, "-h", &s, "--"])
                    .arg(p),
                10,
            )
        }
        Kind::Video => output(
            Command::new("ffmpegthumbnailer")
                .args(["-s", &s, "-q", "8", "-c", "png", "-o", "-", "-i"])
                .arg(p),
            15,
        ),
        Kind::Audio => output(
            Command::new("ffmpeg")
                .args(["-v", "error", "-i"])
                .arg(p)
                .args([
                    "-an",
                    "-frames:v",
                    "1",
                    "-vf",
                    &format!("scale={s}:{s}:force_original_aspect_ratio=decrease"),
                    "-f",
                    "image2pipe",
                    "-c:v",
                    "png",
                    "-",
                ]),
            10,
        ),
        Kind::Pdf if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) => output(
            Command::new("pdftoppm")
                .args(["-png", "-singlefile", "-scale-to", &s])
                .arg(p),
            15,
        ),
        Kind::Pdf => None,
        Kind::Font => output(
            Command::new("magick")
                .args(["-background", "none", "-fill", "#8b93a7", "-font"])
                .arg(p)
                .args(["-pointsize", "110", "label:Aa", "png:-"]),
            10,
        ),
        _ => {
            let mut a = std::ffi::OsString::from(p);
            a.push("[0]");
            output(
                Command::new("magick").arg(a).args([
                    "-auto-orient",
                    "-thumbnail",
                    &format!("{s}x{s}"),
                    "png:-",
                ]),
                20,
            )
        }
    }?;
    image::load_from_memory(&bytes).ok()
}

fn make(p: &Path, mtime: i64, kind: Kind, size: u32) -> Option<DynamicImage> {
    let c = cached(p, size);
    if stamp(&c) == Some(mtime)
        && let Some(i) = decode(&c)
    {
        return Some(i);
    }
    let m = fs::metadata(p).ok()?;
    // a small picture is quicker to read than to keep
    let own = kind == Kind::Image;
    let i = own
        .then(|| decode(p))
        .flatten()
        .or_else(|| foreign(p, kind, size))?;
    let i = if i.width().max(i.height()) > size {
        i.thumbnail(size, size)
    } else {
        i
    };
    if (!own || m.len() > 60_000) && !p.starts_with(cache_home()) {
        keep(&c, p, mtime, &i);
    }
    Some(i)
}
