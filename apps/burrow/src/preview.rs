//! what a file looks like inside, for the quick look and the side panel
use std::fs;
use std::io::Read;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, OnceLock};

use gpui::RenderImage;
use syntect::easy::HighlightLines;
use syntect::highlighting::{
    Color, ScopeSelectors, StyleModifier, Theme, ThemeItem, ThemeSettings,
};
use syntect::parsing::SyntaxSet;

use crate::model::{Entry, Item, Kind, ext, list, natural};
use crate::thumbs;

pub type Line = (String, Vec<(Range<usize>, u8)>);

#[derive(Clone)]
pub enum Preview {
    Image {
        img: Arc<RenderImage>,
        w: u32,
        h: u32,
    },
    Text {
        lines: Arc<Vec<Line>>,
        cut: bool,
    },
    /// pages come one after another
    Pages {
        count: usize,
    },
    Folder {
        items: Vec<Item>,
        count: usize,
    },
    Inside {
        items: Vec<(String, u64)>,
        count: usize,
    },
    Media {
        video: bool,
        w: u32,
        h: u32,
        secs: f64,
        about: String,
        wave: Option<Arc<RenderImage>>,
    },
    Font {
        img: Arc<RenderImage>,
    },
    Nothing(String),
}

/// what the colours of a text mean; the theme of the moment gives them their looks
pub const CLASSES: [&str; 9] = [
    "",
    "comment, punctuation.definition.comment",
    "string, constant.character",
    "keyword, storage",
    "constant.numeric, constant.language",
    "entity.name.function, support.function, variable.function",
    "entity.name.type, entity.name.class, support.type, support.class, entity.name.namespace",
    "entity.name.tag, entity.other.attribute-name, variable.parameter, support.type.property-name, meta.mapping.key string",
    "markup.heading, entity.name.section, markup.bold",
];

fn syntaxes() -> &'static (SyntaxSet, Theme) {
    static S: OnceLock<(SyntaxSet, Theme)> = OnceLock::new();
    S.get_or_init(|| {
        let c = |i: u8| Color {
            r: i,
            g: 0,
            b: 0,
            a: 255,
        };
        let scopes = CLASSES
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, s)| ThemeItem {
                scope: s.parse::<ScopeSelectors>().unwrap(),
                style: StyleModifier {
                    foreground: Some(c(i as u8)),
                    background: None,
                    font_style: None,
                },
            })
            .collect();
        (
            two_face::syntax::extra_newlines(),
            Theme {
                name: None,
                author: None,
                settings: ThemeSettings {
                    foreground: Some(c(0)),
                    ..Default::default()
                },
                scopes,
            },
        )
    })
}

pub fn paint_text(name: &str, t: &str) -> Vec<Line> {
    let (set, theme) = syntaxes();
    let first = t.lines().next().unwrap_or("");
    let syn = set
        .find_syntax_by_extension(name)
        .or_else(|| set.find_syntax_by_extension(&ext(name)))
        .or_else(|| set.find_syntax_by_first_line(first))
        .unwrap_or_else(|| set.find_syntax_plain_text());
    let mut h = HighlightLines::new(syn, theme);
    let big = t.len() > 400_000;
    t.split_inclusive('\n')
        .map(|l| {
            let clean = l.trim_end_matches(['\n', '\r']);
            let mut runs = vec![];
            if !big
                && l.len() < 2000
                && let Ok(r) = h.highlight_line(l, set)
            {
                let mut at = 0;
                for (s, p) in r {
                    let end = (at + p.len()).min(clean.len());
                    if at < end && s.foreground.r > 0 {
                        runs.push((at..end, s.foreground.r))
                    }
                    at += p.len();
                }
            }
            // tabs as spaces, with the marks moved along
            if clean.contains('\t') {
                let map = |i: usize| i + clean[..i].matches('\t').count() * 3;
                let runs = runs
                    .into_iter()
                    .map(|(r, c)| (map(r.start)..map(r.end), c))
                    .collect();
                (clean.replace('\t', "    "), runs)
            } else {
                (clean.to_string(), runs)
            }
        })
        .collect()
}

fn text(p: &Path, name: &str) -> Option<Preview> {
    const MAX: usize = 2 << 20;
    let mut b = vec![];
    fs::File::open(p)
        .ok()?
        .take(MAX as u64 + 1)
        .read_to_end(&mut b)
        .ok()?;
    let cut = b.len() > MAX;
    b.truncate(MAX);
    if memchr::memchr(0, &b[..b.len().min(8000)]).is_some() {
        return None;
    }
    let t = match std::str::from_utf8(&b) {
        Ok(t) => t.to_string(),
        Err(e) if e.valid_up_to() + 4 > b.len() => {
            String::from_utf8_lossy(&b[..e.valid_up_to()]).into_owned()
        }
        Err(_) => old_cyrillic(&b),
    };
    let t = if ext(name) == "json" && t.len() < 300_000 && t.lines().count() < 3 {
        serde_json::from_str::<serde_json::Value>(&t)
            .ok()
            .and_then(|v| serde_json::to_string_pretty(&v).ok())
            .unwrap_or(t)
    } else {
        t
    };
    Some(Preview::Text {
        lines: Arc::new(paint_text(name, &t)),
        cut,
    })
}

/// texts of old windows
fn old_cyrillic(b: &[u8]) -> String {
    b.iter()
        .map(|&c| match c {
            0..=127 => c as char,
            192..=255 => char::from_u32(0x410 + c as u32 - 192).unwrap(),
            168 => 'Ё',
            184 => 'ё',
            150 | 151 => '–',
            171 => '«',
            187 => '»',
            185 => '№',
            160 => ' ',
            _ => '�',
        })
        .collect()
}

pub fn probe(p: &Path) -> Option<serde_json::Value> {
    let v = thumbs::output(
        Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-of",
                "json",
                "-show_format",
                "-show_streams",
            ])
            .arg(p),
        8,
    )?;
    serde_json::from_slice(&v).ok()
}

pub fn clock(s: f64) -> String {
    let s = s.max(0.) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

pub fn build(e: &Entry, edge: u32, wave: &str) -> Preview {
    let p = &e.path;
    if e.dir {
        let mut v = list(p).unwrap_or_default();
        v.retain(|i| !i.hidden);
        v.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| natural(&a.name, &b.name)));
        let count = v.len();
        v.truncate(60);
        return Preview::Folder { items: v, count };
    }
    if e.broken {
        return Preview::Nothing("the link leads nowhere".into());
    }
    if e.size == 0 && !p.starts_with("/proc") {
        return Preview::Nothing("empty".into());
    }
    let shrink = |i: image::DynamicImage| {
        if i.width().max(i.height()) > edge {
            i.resize(edge, edge, image::imageops::FilterType::Triangle)
        } else {
            i
        }
    };
    match e.kind {
        Kind::Image | Kind::Vector => {
            if let Some(i) = thumbs::animated(p) {
                let s = i.size(0);
                return Preview::Image {
                    w: s.width.0 as u32,
                    h: s.height.0 as u32,
                    img: Arc::new(i),
                };
            }
            let size = image::image_dimensions(p).ok();
            if let Some(i) = (e.kind == Kind::Image)
                .then(|| thumbs::decode(p))
                .flatten()
                .or_else(|| thumbs::foreign(p, e.kind, edge))
            {
                let (w, h) = if e.kind == Kind::Image && size.is_some() {
                    (i.width(), i.height())
                } else {
                    size.unwrap_or((i.width(), i.height()))
                };
                return Preview::Image {
                    img: Arc::new(thumbs::render(shrink(i))),
                    w,
                    h,
                };
            }
        }
        Kind::Pdf if ext(&e.name) == "pdf" => {
            let n = thumbs::output(Command::new("pdfinfo").arg(p), 8).and_then(|t| {
                String::from_utf8_lossy(&t)
                    .lines()
                    .find_map(|l| l.strip_prefix("Pages:").and_then(|n| n.trim().parse().ok()))
            });
            if let Some(count) = n {
                return Preview::Pages { count };
            }
        }
        Kind::Video | Kind::Audio => {
            if let Some(v) = probe(p) {
                let s = |t: &str| {
                    v["streams"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .find(|s| {
                            s["codec_type"] == t
                                && s["disposition"]["attached_pic"].as_i64() != Some(1)
                        })
                        .cloned()
                };
                let secs = v["format"]["duration"]
                    .as_str()
                    .and_then(|d| d.parse().ok())
                    .unwrap_or(0.);
                let (vs, au) = (s("video"), s("audio"));
                let tag = |k: &str| {
                    ["format"].iter().find_map(|f| {
                        v[*f]["tags"]
                            .as_object()?
                            .iter()
                            .find(|(n, _)| n.eq_ignore_ascii_case(k))
                            .and_then(|(_, v)| v.as_str().map(str::to_string))
                    })
                };
                let mut about = vec![];
                if let (Some(a), Some(t)) = (tag("artist"), tag("title")) {
                    about.push(format!("{a} – {t}"))
                }
                if let Some(t) = tag("album") {
                    about.push(t)
                }
                let (mut w, mut h) = (0, 0);
                if let Some(x) = &vs {
                    (w, h) = (
                        x["width"].as_u64().unwrap_or(0) as u32,
                        x["height"].as_u64().unwrap_or(0) as u32,
                    );
                    let turned = x["side_data_list"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|d| d["rotation"].as_i64().is_some_and(|r| r.abs() % 180 == 90));
                    if turned {
                        std::mem::swap(&mut w, &mut h)
                    }
                    about.push(format!("{w} × {h}"));
                    about.push(x["codec_name"].as_str().unwrap_or("").to_string());
                } else if let Some(a) = &au {
                    about.push(a["codec_name"].as_str().unwrap_or("").to_string());
                    if let Some(r) = v["format"]["bit_rate"]
                        .as_str()
                        .and_then(|r| r.parse::<u64>().ok())
                    {
                        about.push(format!("{} kbit/s", r / 1000))
                    }
                }
                let video = vs.is_some() && w > 0;
                let wave = if video || au.is_none() {
                    None
                } else {
                    thumbs::output(Command::new("ffmpeg").args(["-v", "error", "-i"]).arg(p).args(["-filter_complex", &format!("[0:a:0]aformat=channel_layouts=mono,showwavespic=s=900x150:colors={wave}:scale=sqrt"), "-frames:v", "1", "-f", "image2pipe", "-c:v", "png", "-"]), 20)
                        .and_then(|b| image::load_from_memory(&b).ok()).map(|i| Arc::new(thumbs::render(i)))
                };
                if video || au.is_some() {
                    return Preview::Media {
                        video,
                        w,
                        h,
                        secs,
                        about: about
                            .into_iter()
                            .filter(|a| !a.is_empty())
                            .collect::<Vec<_>>()
                            .join("  ·  "),
                        wave,
                    };
                }
            }
        }
        Kind::Font => {
            let sample = "Aa Bb Cc Дд Ёё Жж\n0123456789 &@#!?\nThe quick brown fox jumps over the lazy dog\nСъешь ещё этих мягких французских булок";
            if let Some(i) = thumbs::output(
                Command::new("magick")
                    .args(["-background", "none", "-fill", wave, "-font"])
                    .arg(p)
                    .args([
                        "-pointsize",
                        "44",
                        "-interline-spacing",
                        "18",
                        &format!("label:{sample}"),
                        "png:-",
                    ]),
                10,
            )
            .and_then(|b| image::load_from_memory(&b).ok())
            {
                return Preview::Font {
                    img: Arc::new(thumbs::render(i)),
                };
            }
        }
        _ => {}
    }
    if crate::archive::opens(p)
        && let Ok(m) = crate::archive::members(p, None)
    {
        let count = m.iter().filter(|m| !m.dir).count();
        return Preview::Inside {
            items: m
                .into_iter()
                .filter(|m| !m.dir)
                .take(400)
                .map(|m| (m.path, m.size))
                .collect(),
            count,
        };
    }
    if let Some(t) = text(p, &e.name) {
        return t;
    }
    Preview::Nothing(e.kind.label().into())
}

pub fn page(p: &Path, n: usize, width: u32) -> Option<Arc<RenderImage>> {
    let n = n.to_string();
    let b = thumbs::output(
        Command::new("pdftoppm")
            .args([
                "-png",
                "-f",
                &n,
                "-l",
                &n,
                "-singlefile",
                "-scale-to-x",
                &width.to_string(),
                "-scale-to-y",
                "-1",
            ])
            .arg(p),
        20,
    )?;
    Some(Arc::new(thumbs::render(image::load_from_memory(&b).ok()?)))
}

/// plays a film or a song right in the window: ffmpeg keeps the picture and the sound together
pub struct Player {
    child: Child,
    pub frames: async_channel::Receiver<Vec<u8>>,
    pub paused: bool,
    pub from: f64,
    pub shown: u64,
}

pub const FPS: f64 = 30.;

impl Player {
    pub fn start(p: &Path, from: f64, size: Option<(u32, u32)>, sound: bool) -> Option<Player> {
        let mut c = Command::new("ffmpeg");
        c.args([
            "-v",
            "error",
            "-nostdin",
            "-re",
            "-ss",
            &format!("{from:.2}"),
            "-i",
        ])
        .arg(p);
        let (w, h) = size.unwrap_or((2, 2));
        if size.is_some() {
            c.args([
                "-map",
                "0:v:0",
                "-vf",
                &format!("scale={w}:{h},fps={FPS}"),
                "-pix_fmt",
                "bgra",
                "-f",
                "rawvideo",
                "pipe:1",
            ]);
        }
        // a clock of its own for sound alone, in the same pipe
        else {
            c.args([
                "-f",
                "lavfi",
                "-i",
                &format!("color=s=2x2:r={FPS}"),
                "-map",
                "1:v",
                "-pix_fmt",
                "bgra",
                "-shortest",
                "-f",
                "rawvideo",
                "pipe:1",
            ]);
        }
        if sound {
            c.args(["-map", "0:a:0?", "-f", "pulse", "-name", "files", "preview"]);
        }
        let mut child = c
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut o = child.stdout.take()?;
        let (tx, rx) = async_channel::bounded(2);
        std::thread::spawn(move || {
            loop {
                let mut b = vec![0u8; (w * h * 4) as usize];
                if o.read_exact(&mut b).is_err() || tx.send_blocking(b).is_err() {
                    break;
                }
            }
        });
        Some(Player {
            child,
            frames: rx,
            paused: false,
            from,
            shown: 0,
        })
    }
    pub fn at(&self) -> f64 {
        self.from + self.shown as f64 / FPS
    }
    pub fn pause(&mut self, on: bool) {
        self.paused = on;
        // SAFETY: a signal to our own child, not waited for yet
        unsafe {
            libc::kill(
                self.child.id() as i32,
                if on { libc::SIGSTOP } else { libc::SIGCONT },
            )
        };
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

pub fn sum(p: PathBuf, tool: &str) -> Option<String> {
    let o = Command::new(tool).arg("--").arg(p).output().ok()?;
    String::from_utf8_lossy(&o.stdout)
        .split(' ')
        .next()
        .map(|s| s.trim_start_matches('\\').to_string())
        .filter(|s| !s.is_empty())
}
