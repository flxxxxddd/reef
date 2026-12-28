//! what notes say about each other: `[[name]]`, `[text](file.md)` and `#tags`
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};

use percent_encoding::{AsciiSet, CONTROLS, percent_decode_str, utf8_percent_encode};

use crate::vault::Note;

/// what does not stand in an address of markdown as it is
const LOOSE: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'%')
    .add(b'(')
    .add(b')')
    .add(b'<')
    .add(b'>')
    .add(b'#')
    .add(b'?');

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// `[[name]]`
    Wiki,
    /// `[text](address)`
    Plain,
    Tag,
}

/// a piece of a text that leads somewhere
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub kind: Kind,
    /// all of it, with its brackets
    pub span: Range<usize>,
    /// only the name or the address, as it is written
    pub name: Range<usize>,
    /// where to: a name, an address or a tag
    pub to: String,
    /// the heading after `#`
    pub part: String,
}

impl Link {
    /// an address of the web, or of another program
    pub fn outside(&self) -> bool {
        self.kind == Kind::Plain
            && self.to.split_once(':').is_some_and(|(s, _)| {
                s.len() > 1
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b))
            })
    }
    /// a picture, a pdf: anything but a note
    pub fn file(&self) -> bool {
        if self.kind == Kind::Tag || self.outside() {
            return false;
        }
        const KNOWN: [&str; 17] = [
            "png", "jpg", "jpeg", "gif", "webp", "svg", "avif", "bmp", "pdf", "mp3", "ogg", "wav",
            "m4a", "mp4", "webm", "mkv", "canvas",
        ];
        match self.to.rsplit_once('.') {
            Some((_, e)) if e.eq_ignore_ascii_case("md") => false,
            // a name of a note may well have a dot in it, an address may not
            Some((_, e)) => self.kind == Kind::Plain || KNOWN.contains(&e.to_lowercase().as_str()),
            None => self.kind == Kind::Plain,
        }
    }
    pub fn note(&self) -> bool {
        self.kind != Kind::Tag && !self.outside() && !self.file() && !self.to.is_empty()
    }
}

fn tag_letter(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '/')
}

/// the head of a note between two lines of `---`
fn front(t: &str) -> Option<Range<usize>> {
    let r = t.strip_prefix("---\n")?;
    let mut at = 4;
    for l in r.split_inclusive('\n') {
        if l.trim_end() == "---" {
            return Some(4..at);
        }
        at += l.len();
    }
    None
}

fn front_tags(t: &str) -> Vec<String> {
    let Some(r) = front(t) else { return vec![] };
    let (mut v, mut inside) = (vec![], false);
    let clean = |s: &str| {
        s.trim()
            .trim_matches(['"', '\''])
            .trim_start_matches('#')
            .to_string()
    };
    for l in t[r].lines() {
        if let Some(x) = l.strip_prefix("tags:").or_else(|| l.strip_prefix("tag:")) {
            inside = x.trim().is_empty();
            let x = x.trim().trim_start_matches('[').trim_end_matches(']');
            v.extend(x.split(',').map(clean))
        } else if inside && let Some(x) = l.trim_start().strip_prefix("- ") {
            v.push(clean(x))
        } else {
            inside = false
        }
    }
    v.retain(|x| !x.is_empty() && x.chars().all(tag_letter));
    v
}

/// all that leads somewhere, in its order; what stands in code does not count
pub fn links(t: &str) -> Vec<Link> {
    let head = front(t).map_or(0, |r| r.end);
    let (mut v, mut at, mut fence) = (vec![], 0, None::<&str>);
    for l in t.split_inclusive('\n') {
        let s = l.trim_start();
        if let Some(f) = fence {
            if s.starts_with(f) {
                fence = None
            }
        } else if at >= head && (s.starts_with("```") || s.starts_with("~~~")) {
            fence = Some(&s[..3])
        } else {
            line(l, at, at >= head, &mut v)
        }
        at += l.len()
    }
    v
}

fn line(l: &str, at: usize, tags: bool, v: &mut Vec<Link>) {
    let mut i = 0;
    let mut last = None::<char>;
    while i < l.len() {
        let r = &l[i..];
        let c = r.chars().next().unwrap_or(' ');
        let mut skip = c.len_utf8();
        if c == '`' {
            // as many signs close it as have opened it
            let n = r.bytes().take_while(|b| *b == b'`').count();
            skip = r[n..].find(&r[..n]).map_or(n, |z| z + n * 2)
        } else if r.starts_with("[[") {
            if let Some(z) = r.find("]]")
                && !r[2..z].contains('[')
            {
                let inner = &r[2..z];
                let whole = inner.split('|').next().unwrap_or_default();
                // a table needs its bar with a slash before it
                let whole = whole.strip_suffix('\\').unwrap_or(whole);
                let (name, part) = whole.split_once('#').unwrap_or((whole, ""));
                let a = at + i + 2;
                v.push(Link {
                    kind: Kind::Wiki,
                    span: at + i..at + i + z + 2,
                    name: a..a + name.len(),
                    to: name.trim().into(),
                    part: part.trim().into(),
                });
                skip = z + 2
            }
        } else if c == '['
            && let Some(m) = r.find("](")
            && !r[1..m].contains('[')
            && let Some(z) = r[m..].find(')')
        {
            let a = m + 2;
            let whole = &r[a..m + z];
            // <a name with spaces.md> and a title after it
            let (a, whole) = match whole.strip_prefix('<').and_then(|x| x.split_once('>')) {
                Some((x, _)) => (a + 1, x),
                None => (a, whole.split(" \"").next().unwrap_or_default()),
            };
            let web = whole.contains("://");
            let (name, part) = match whole.split_once('#') {
                Some(x) if !web => x,
                _ => (whole, ""),
            };
            let plain = |s: &str| percent_decode_str(s).decode_utf8_lossy().into_owned();
            v.push(Link {
                kind: Kind::Plain,
                span: at + i..at + i + m + z + 1,
                name: at + i + a..at + i + a + name.len(),
                to: if web { name.into() } else { plain(name.trim()) },
                part: plain(part),
            });
            skip = m + z + 1
        } else if c == '#' && tags && last.is_none_or(|c| c.is_whitespace() || "([{,;".contains(c))
        {
            let n = r[1..].find(|c| !tag_letter(c)).unwrap_or(r.len() - 1);
            let x = &r[1..1 + n];
            // #12 is a number of something, not a tag
            if x.chars().any(|c| !c.is_ascii_digit()) {
                v.push(Link {
                    kind: Kind::Tag,
                    span: at + i..at + i + 1 + n,
                    name: at + i + 1..at + i + 1 + n,
                    to: x.into(),
                    part: String::new(),
                });
                skip = 1 + n
            }
        } else if matches!(c, 'h' | 'H') && (r.starts_with("https://") || r.starts_with("http://"))
        {
            // the # in an address is no tag
            skip = r.find(char::is_whitespace).unwrap_or(r.len())
        }
        last = l[i..i + skip].chars().next_back();
        i += skip
    }
}

/// what stands under a place of the text
pub fn under(t: &str, i: usize) -> Option<Link> {
    links(t).into_iter().find(|l| l.span.contains(&i))
}

pub fn tags(t: &str) -> Vec<String> {
    let mut v = front_tags(t);
    v.extend(
        links(t)
            .into_iter()
            .filter(|l| l.kind == Kind::Tag)
            .map(|l| l.to),
    );
    let mut seen = std::collections::HashSet::new();
    v.retain(|x| seen.insert(x.to_lowercase()));
    v
}

/// the headings with their depth and line; not those in code
pub fn headings(t: &str) -> Vec<(usize, String, usize)> {
    let (mut v, mut fence) = (vec![], None::<&str>);
    for (i, l) in t.lines().enumerate() {
        let s = l.trim_start();
        if let Some(f) = fence {
            if s.starts_with(f) {
                fence = None
            }
            continue;
        }
        if s.starts_with("```") || s.starts_with("~~~") {
            fence = Some(&s[..3]);
            continue;
        }
        let n = l.bytes().take_while(|b| *b == b'#').count();
        if (1..=6).contains(&n) && l[n..].starts_with(' ') && !l[n..].trim().is_empty() {
            v.push((n, l[n..].trim().trim_end_matches(" #").to_string(), i))
        }
    }
    v
}

/// finds a note by what a link calls it
pub struct Names {
    dir: PathBuf,
    /// every way to call it, from its bare name up to its whole path
    by: HashMap<String, Vec<usize>>,
    paths: Vec<PathBuf>,
}

fn bare(p: &Path, dir: &Path) -> String {
    let p = p.strip_prefix(dir).unwrap_or(p).with_extension("");
    p.to_string_lossy().to_lowercase()
}

impl Names {
    pub fn new(dir: &Path, notes: &[Note]) -> Names {
        let mut by: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, n) in notes.iter().enumerate() {
            // with_extension would cut "v1.2" of "v1.2.md" only once: that is right
            let whole = bare(&n.path, dir);
            let mut rest = whole.as_str();
            loop {
                by.entry(rest.into()).or_default().push(i);
                match rest.split_once('/') {
                    Some((_, r)) => rest = r,
                    None => break,
                }
            }
        }
        Names {
            dir: dir.into(),
            by,
            paths: notes.iter().map(|n| n.path.clone()).collect(),
        }
    }

    /// `from` is the note with the link: the nearest one of the same name wins
    pub fn find(&self, to: &str, from: Option<&Path>) -> Option<usize> {
        let to = to.trim();
        let to = match to.rsplit_once('.') {
            Some((a, e)) if e.eq_ignore_ascii_case("md") => a,
            _ => to,
        };
        let here = from.and_then(Path::parent);
        // ../other/note, as markdown means it
        if (to.starts_with("./") || to.starts_with("../"))
            && let Some(h) = here
        {
            let mut p = h.to_path_buf();
            for x in to.split('/') {
                match x {
                    "." | "" => {}
                    ".." => {
                        p.pop();
                    }
                    x => p.push(x),
                }
            }
            let whole = p.strip_prefix(&self.dir).ok()?.to_string_lossy();
            return self.exact(&whole.to_lowercase());
        }
        let to = to.trim_start_matches('/').to_lowercase();
        if to.is_empty() {
            return None;
        }
        let v = self.by.get(&to)?;
        v.iter().copied().min_by_key(|i| {
            let p = &self.paths[*i];
            (p.parent() != here, p.components().count(), p.clone())
        })
    }
    fn exact(&self, whole: &str) -> Option<usize> {
        let v = self.by.get(whole)?;
        v.iter()
            .copied()
            .find(|i| bare(&self.paths[*i], &self.dir) == whole)
    }
    /// the shortest name that means this note and no other
    pub fn call(&self, i: usize) -> String {
        let p = &self.paths[i];
        let whole = p
            .strip_prefix(&self.dir)
            .unwrap_or(p)
            .with_extension("")
            .to_string_lossy()
            .into_owned();
        let last = whole.rsplit('/').next().unwrap_or(&whole).to_string();
        let one = |s: &str| self.by.get(&s.to_lowercase()).is_none_or(|v| v.len() < 2);
        if one(&last) { last } else { whole }
    }
}

/// a line of another note that leads here
#[derive(Clone, Debug, PartialEq)]
pub struct Back {
    pub from: usize,
    pub line: usize,
    pub text: String,
}

/// all notes and what is between them
#[derive(Default)]
pub struct Index {
    /// by the place of a note in the list it was made from
    pub paths: Vec<PathBuf>,
    pub names: Vec<String>,
    pub out: Vec<Vec<Out>>,
    pub back: Vec<Vec<Back>>,
    pub tags: Vec<Vec<String>>,
    /// how many notes carry a tag
    pub all_tags: BTreeMap<String, usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    To(usize),
    /// nobody has written it yet
    Missing(String),
}

impl Index {
    pub fn new(dir: &Path, notes: &[Note]) -> Index {
        let find = Names::new(dir, notes);
        let mut x = Index {
            paths: notes.iter().map(|n| n.path.clone()).collect(),
            names: notes.iter().map(|n| n.name.clone()).collect(),
            back: vec![vec![]; notes.len()],
            ..Default::default()
        };
        for (i, n) in notes.iter().enumerate() {
            let mut out: Vec<Out> = vec![];
            let (mut line, mut at) = (0, 0);
            for l in links(&n.text).iter().filter(|l| l.note()) {
                line += n.text[at..l.span.start].matches('\n').count();
                at = l.span.start;
                let to = match find.find(&l.to, Some(&n.path)) {
                    Some(k) => {
                        if k != i {
                            let v = &mut x.back[k];
                            if v.last().is_none_or(|b| (b.from, b.line) != (i, line)) {
                                let a = n.text[..at].rfind('\n').map_or(0, |a| a + 1);
                                let z = n.text[at..].find('\n').map_or(n.text.len(), |z| at + z);
                                v.push(Back {
                                    from: i,
                                    line,
                                    text: n.text[a..z].trim().chars().take(200).collect(),
                                })
                            }
                        }
                        Out::To(k)
                    }
                    None => Out::Missing(l.to.trim_end_matches(".md").into()),
                };
                let same = |o: &Out| match (o, &to) {
                    (Out::Missing(a), Out::Missing(b)) => a.to_lowercase() == b.to_lowercase(),
                    (a, b) => a == b,
                };
                if to != Out::To(i) && !out.iter().any(same) {
                    out.push(to)
                }
            }
            x.out.push(out);
            let t = tags(&n.text);
            for t in &t {
                *x.all_tags.entry(t.to_lowercase()).or_default() += 1
            }
            x.tags.push(t)
        }
        x
    }
    pub fn of(&self, p: &Path) -> Option<usize> {
        self.paths.iter().position(|x| x == p)
    }
    pub fn places(&self) -> HashMap<&Path, usize> {
        self.paths
            .iter()
            .enumerate()
            .map(|(i, p)| (p.as_path(), i))
            .collect()
    }
}

/// The text of a note after another one, `old`, is called `new`; nothing when it has no link to it.
/// `whole` is its new path in the folder, for when the bare name would mean another note
pub fn renamed(
    t: &str,
    me: &Path,
    find: &Names,
    old: usize,
    new: &str,
    whole: Option<&str>,
) -> Option<String> {
    let mut s = t.to_string();
    let v: Vec<Link> = links(t)
        .into_iter()
        .filter(|l| l.note() && find.find(&l.to, Some(me)) == Some(old))
        .collect();
    for l in v.iter().rev() {
        let was = &t[l.name.clone()];
        let last = was.rfind('/').map_or(0, |i| i + 1);
        let md = was.to_lowercase().ends_with(".md");
        let mut name = if l.kind == Kind::Plain && !t[..l.name.start].ends_with('<') {
            utf8_percent_encode(new, LOOSE).to_string()
        } else {
            whole.filter(|_| last == 0).unwrap_or(new).to_string()
        };
        if md {
            name.push_str(".md")
        }
        s.replace_range(l.name.start + last..l.name.end, &name)
    }
    (!v.is_empty()).then_some(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    use std::time::SystemTime;

    fn note(p: &str, t: &str) -> Note {
        let path = PathBuf::from("/v").join(p);
        Note {
            name: path.file_stem().unwrap().to_string_lossy().into(),
            path,
            at: SystemTime::UNIX_EPOCH,
            text: t.into(),
        }
    }
    fn to(t: &str) -> Vec<String> {
        links(t).into_iter().map(|l| l.to).collect()
    }

    #[test]
    fn links_are_seen() {
        assert_eq!(
            to("[[Кит]] and [[a/b#Part|words]], [x](some%20note.md) #tag/two"),
            ["Кит", "a/b", "some note.md", "tag/two"]
        );
        assert_eq!(links("[[a#Part one|w]]")[0].part, "Part one");
        assert_eq!(links("| [[a\\|w]] |")[0].to, "a");
        for quiet in [
            "`[[a]]` ``x ` [[b]]``",
            "```\n[[a]] #b\n```",
            "# Head",
            "a#b #12 https://x.y/#part",
            "[[a",
            "[[",
            "[a](b",
            "#",
        ] {
            assert_eq!(to(quiet), Vec::<String>::new(), "{quiet}")
        }
        let l = links("[a](https://x.y/z#p) ![[look.png]] [f](a.pdf) [[v1.2]]");
        assert!(l[0].outside() && !l[0].note() && l[0].to.ends_with("#p"));
        assert!(l[1].file() && l[2].file() && l[3].note());
        assert_eq!(under("ab [[c]] d", 4).unwrap().to, "c");
        assert_eq!(under("ab [[c]] d", 9), None);
    }

    #[test]
    fn tags_and_headings() {
        let t =
            "---\ntitle: x\ntags: [one, \"two\"]\n---\n#One текст #три\n## Head ##\n```\n# no\n```";
        assert_eq!(tags(t), ["one", "two", "три"]);
        assert_eq!(tags("---\ntags:\n  - a\n  - b\nx: 1\n---\n"), ["a", "b"]);
        assert_eq!(
            headings("# A\ntext\n```\n# no\n```\n## B"),
            [(1, "A".into(), 0), (2, "B".into(), 5)]
        );
    }

    #[test]
    fn notes_find_each_other() {
        let v = [
            note("a.md", "[[B]] and [[b]], [[c/d]] [[nowhere]] [[a]]"),
            note("b.md", "x\n\n- to [[A]] twice [[a]]\n[up](c/b.md)"),
            note("c/b.md", "[[d]] [r](../a.md)"),
            note("c/d.md", "[[b]]"),
        ];
        let x = Index::new(Path::new("/v"), &v);
        assert_eq!(
            x.out[0],
            [Out::To(1), Out::To(3), Out::Missing("nowhere".into())]
        );
        // the one beside it is nearer
        assert_eq!(x.out[3], [Out::To(2)]);
        assert_eq!(x.out[2], [Out::To(3), Out::To(0)]);
        assert_eq!(
            x.back[0],
            [
                Back {
                    from: 1,
                    line: 2,
                    text: "- to [[A]] twice [[a]]".into()
                },
                Back {
                    from: 2,
                    line: 0,
                    text: "[[d]] [r](../a.md)".into()
                }
            ]
        );
        let f = Names::new(Path::new("/v"), &v);
        assert_eq!((f.call(0), f.call(2)), ("a".into(), "c/b".into()));
    }

    #[test]
    fn a_new_name_goes_into_the_links() {
        let v = [
            note("old one.md", ""),
            note("x.md", ""),
            note("c/old one.md", ""),
        ];
        let f = Names::new(Path::new("/v"), &v);
        let t =
            "[[Old one]], [[old one#p|w]], [t](old%20one.md#p) `[[old one]]` [[x]] [[c/old one]]";
        assert_eq!(
            renamed(t, &v[1].path, &f, 0, "new (1)", None).unwrap(),
            "[[new (1)]], [[new (1)#p|w]], [t](new%20%281%29.md#p) `[[old one]]` [[x]] [[c/old one]]"
        );
        assert_eq!(renamed("[[x]]", &v[0].path, &f, 0, "n", None), None);
        assert_eq!(
            renamed(
                "[[c/old one]] [[old one]]",
                &v[1].path,
                &f,
                0,
                "x",
                Some("d/x")
            )
            .unwrap(),
            "[[c/old one]] [[d/x]]"
        );
    }
}
