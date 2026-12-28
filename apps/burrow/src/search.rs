//! finding files by name, by what is inside, by kind, size, date and tag
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

use crate::model::{Entry, Item, Kind, ext};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    pub words: Vec<String>,
    pub inside: bool,
    pub hidden: bool,
    pub exts: Vec<String>,
    pub kinds: Vec<String>,
    pub tag: Option<String>,
    pub bigger: Option<u64>,
    pub smaller: Option<u64>,
    /// seconds back from now
    pub newer: Option<i64>,
    pub older: Option<i64>,
}

fn amount(t: &str) -> Option<u64> {
    let t = t.to_lowercase();
    let t = t.trim_end_matches('b');
    let (n, k) = match t.chars().last()? {
        'k' => (&t[..t.len() - 1], 1u64 << 10),
        'm' => (&t[..t.len() - 1], 1 << 20),
        'g' => (&t[..t.len() - 1], 1 << 30),
        _ => (t, 1),
    };
    Some((n.parse::<f64>().ok()? * k as f64) as u64)
}

fn span(t: &str) -> Option<i64> {
    let (n, k) = match t.chars().last()? {
        'h' => (&t[..t.len() - 1], 3600),
        'd' => (&t[..t.len() - 1], 86400),
        'w' => (&t[..t.len() - 1], 604_800),
        'm' => (&t[..t.len() - 1], 2_629_800),
        'y' => (&t[..t.len() - 1], 31_557_600),
        _ => (t, 86400),
    };
    Some(n.parse::<i64>().ok()? * k)
}

impl Query {
    /// words, and `ext:pdf kind:video tag:work size:>10m date:<7d "two words"`
    pub fn parse(text: &str, inside: bool, hidden: bool) -> Query {
        let mut q = Query {
            inside,
            hidden,
            ..Default::default()
        };
        let mut i = text.chars().peekable();
        let mut parts = vec![];
        let (mut w, mut quoted) = (String::new(), false);
        while let Some(c) = i.next() {
            if c == '"' {
                quoted = !quoted
            } else if c.is_whitespace() && !quoted {
                parts.push(std::mem::take(&mut w))
            } else {
                w.push(c)
            }
            if i.peek().is_none() {
                parts.push(std::mem::take(&mut w))
            }
        }
        for p in parts.into_iter().filter(|p| !p.is_empty()) {
            match p.split_once(':') {
                Some(("ext" | "type", v)) if !v.is_empty() => q.exts.extend(
                    v.split(',')
                        .map(|e| e.trim_start_matches('.').to_lowercase()),
                ),
                Some(("kind", v)) if !v.is_empty() => {
                    q.kinds.extend(v.split(',').map(str::to_lowercase))
                }
                Some(("tag", v)) if !v.is_empty() => q.tag = Some(v.to_string()),
                Some(("size", v)) if amount(v.trim_start_matches(['<', '>'])).is_some() => {
                    let n = amount(v.trim_start_matches(['<', '>']));
                    if v.starts_with('<') {
                        q.smaller = n
                    } else {
                        q.bigger = n
                    }
                }
                Some(("date", v)) if span(v.trim_start_matches(['<', '>'])).is_some() => {
                    let n = span(v.trim_start_matches(['<', '>']));
                    if v.starts_with('>') {
                        q.older = n
                    } else {
                        q.newer = n
                    }
                }
                _ => q.words.push(p.to_lowercase()),
            }
        }
        q
    }

    fn name(&self, low: &str) -> bool {
        self.words.iter().all(|w| {
            if w.contains(['*', '?']) {
                glob(w, low)
            } else {
                low.contains(w.as_str())
            }
        })
    }

    fn fits(&self, e: &Entry, now: i64) -> bool {
        (self.exts.is_empty() || !e.dir && self.exts.contains(&ext(&e.name)))
            && (self.kinds.is_empty() || self.kinds.iter().any(|k| of_kind(e.kind, k)))
            && self.tag.as_ref().is_none_or(|t| e.tags.contains(t))
            && self.bigger.is_none_or(|n| !e.dir && e.size >= n)
            && self.smaller.is_none_or(|n| !e.dir && e.size <= n)
            && self.newer.is_none_or(|n| now - e.mtime <= n)
            && self.older.is_none_or(|n| now - e.mtime >= n)
    }
}

fn of_kind(k: Kind, w: &str) -> bool {
    use Kind::*;
    match w.trim_end_matches('s') {
        "folder" | "dir" => k == Folder,
        "image" | "picture" | "photo" => matches!(k, Image | Vector),
        "video" | "movie" => k == Video,
        "audio" | "music" => k == Audio,
        "document" | "doc" => matches!(k, Pdf | Doc | Sheet | Slides | Text),
        "archive" => matches!(k, Archive | Package),
        "code" => matches!(k, Code | Config),
        w => k.label().contains(w),
    }
}

fn glob(p: &str, t: &str) -> bool {
    let (p, t): (Vec<char>, Vec<char>) = (p.chars().collect(), t.chars().collect());
    let (mut i, mut j, mut star, mut mark) = (0, 0, usize::MAX, 0);
    while j < t.len() {
        if i < p.len() && (p[i] == '?' || p[i] == t[j]) && p[i] != '*' {
            i += 1;
            j += 1
        } else if i < p.len() && p[i] == '*' {
            star = i;
            mark = j;
            i += 1
        } else if star != usize::MAX {
            i = star + 1;
            mark += 1;
            j = mark
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == '*')
}

/// the first line of a text that has all the words together, else none
fn inside(p: &Path, words: &[String]) -> Option<String> {
    let m = std::fs::metadata(p).ok()?;
    if m.len() == 0 || m.len() > 64 << 20 {
        return None;
    }
    let b = std::fs::read(p).ok()?;
    if memchr::memchr(0, &b[..b.len().min(8000)]).is_some() {
        return None;
    }
    let t = String::from_utf8_lossy(&b);
    let mut left: Vec<&String> = words.iter().collect();
    let mut first = None;
    for (n, l) in t.lines().enumerate() {
        let low = l.to_lowercase();
        let before = left.len();
        left.retain(|w| !low.contains(w.as_str()));
        if left.len() < before && first.is_none() {
            first = Some(format!(
                "{}: {}",
                n + 1,
                l.trim().chars().take(160).collect::<String>()
            ))
        }
        if left.is_empty() {
            return first;
        }
    }
    None
}

const LIMIT: usize = 5000;

/// results come in handfuls; the channel closes when all is seen
pub fn run(root: PathBuf, q: Query, stop: Arc<AtomicBool>) -> async_channel::Receiver<Vec<Item>> {
    let (tx, rx) = async_channel::unbounded();
    std::thread::spawn(move || {
        let now = jiff::Timestamp::now().as_second();
        let count = Arc::new(AtomicUsize::new(0));
        let look = !q.words.is_empty() && q.inside;
        let mut w = ignore::WalkBuilder::new(&root);
        // inside of texts nobody wants the build folders; by name everything counts
        w.hidden(!q.hidden)
            .git_ignore(look)
            .git_global(false)
            .git_exclude(look)
            .ignore(look)
            .parents(look)
            .require_git(true)
            .same_file_system(false)
            .follow_links(false)
            .threads(6);
        w.filter_entry(|e| !matches!(e.path().to_str(), Some("/proc" | "/sys" | "/dev" | "/run")));
        w.build_parallel().run(|| {
            let (tx, q, stop, count, root) = (
                tx.clone(),
                q.clone(),
                stop.clone(),
                count.clone(),
                root.clone(),
            );
            let mut bag = Bag {
                v: vec![],
                tx,
                at: std::time::Instant::now(),
            };
            Box::new(move |r| {
                if stop.load(Relaxed) || count.load(Relaxed) >= LIMIT {
                    return ignore::WalkState::Quit;
                }
                let Ok(d) = r else {
                    return ignore::WalkState::Continue;
                };
                if d.depth() == 0 {
                    return ignore::WalkState::Continue;
                }
                let p = d.path();
                let low = d.file_name().to_string_lossy().to_lowercase();
                let named = q.name(&low);
                if !named && !look {
                    return ignore::WalkState::Continue;
                }
                let Some(mut e) = Entry::read(p) else {
                    return ignore::WalkState::Continue;
                };
                if !q.fits(&e, now) {
                    return ignore::WalkState::Continue;
                }
                let mut line = None;
                if look && !named {
                    if e.dir {
                        return ignore::WalkState::Continue;
                    }
                    line = inside(p, &q.words);
                    if line.is_none() {
                        return ignore::WalkState::Continue;
                    }
                }
                let place = p
                    .parent()
                    .and_then(|d| d.strip_prefix(&root).ok())
                    .map(|d| d.display().to_string())
                    .unwrap_or_default();
                e.note = Some(match (line, place.is_empty()) {
                    (Some(l), true) => l,
                    (Some(l), _) => format!("{place}  ·  {l}"),
                    (_, true) => "here".into(),
                    _ => place,
                });
                count.fetch_add(1, Relaxed);
                bag.v.push(Arc::new(e));
                if bag.v.len() >= 64 || bag.at.elapsed().as_millis() > 60 {
                    bag.send()
                }
                ignore::WalkState::Continue
            })
        });
    });
    rx
}

struct Bag {
    v: Vec<Item>,
    tx: async_channel::Sender<Vec<Item>>,
    at: std::time::Instant,
}
impl Bag {
    fn send(&mut self) {
        if !self.v.is_empty() {
            self.tx.send_blocking(std::mem::take(&mut self.v)).ok();
        }
        self.at = std::time::Instant::now()
    }
}
impl Drop for Bag {
    fn drop(&mut self) {
        self.send()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn find(d: &Path, t: &str, i: bool) -> Vec<String> {
        let rx = run(d.into(), Query::parse(t, i, false), Default::default());
        let mut v = vec![];
        while let Ok(x) = rx.recv_blocking() {
            v.extend(x.iter().map(|e| e.name.clone()))
        }
        v.sort();
        v
    }
    #[test]
    fn finds() {
        let d = coral::testing::tree("search");
        std::fs::create_dir_all(d.join("sub/.git")).unwrap();
        for (n, t) in [
            ("Отчёт 2026.pdf", "x"),
            ("sub/note.md", "first\nслово Привет мир\n"),
            ("sub/pic.PNG", "1"),
            ("sub/.git/note.md", "привет"),
            ("big.bin", &"0".repeat(5000)),
        ] {
            std::fs::write(d.join(n), t).unwrap()
        }
        assert_eq!(find(&d, "отчёт", false), ["Отчёт 2026.pdf"]);
        assert_eq!(find(&d, "привет", true), ["note.md"]);
        assert_eq!(find(&d, "привет", false), Vec::<String>::new());
        assert_eq!(find(&d, "*.md", false), ["note.md"]);
        assert_eq!(find(&d, "kind:image", false), ["pic.PNG"]);
        assert_eq!(find(&d, "size:>4k", false), ["big.bin"]);
        assert_eq!(
            find(&d, "ext:pdf,png date:<1d", false),
            ["pic.PNG", "Отчёт 2026.pdf"]
        );
        assert_eq!(
            Query::parse("\"two words\" x", false, false).words,
            ["two words", "x"]
        );
        std::fs::remove_dir_all(&d).unwrap();
    }
}
