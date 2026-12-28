//! Plugins: small scripts in rhai that add commands, panels and work after saving.
//!
//! A script sees the notes and nothing else: no files, no network, no programs. It does not change
//! anything itself either, it says what it wants (`Act`), and the window does it. It has a second
//! and a half for a call. docs/inkling-plugins.md tells how to write one.
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use coral::store;
use rhai::{AST, Array, Dynamic, Engine, EvalAltResult, FnPtr, ImmutableString, Map, Scope};
use serde::Deserialize;

use crate::links::{self, Index};
use crate::vault::Note;

type Fail = Box<EvalAltResult>;

const TIME: Duration = Duration::from_millis(1500);
/// a script is never this long
const BIG: u64 = 256 << 10;

const OWN: [(&str, &str, &str); 4] = [
    (
        "daily",
        include_str!("../plugins/daily/plugin.json"),
        include_str!("../plugins/daily/main.rhai"),
    ),
    (
        "templates",
        include_str!("../plugins/templates/plugin.json"),
        include_str!("../plugins/templates/main.rhai"),
    ),
    (
        "tasks",
        include_str!("../plugins/tasks/plugin.json"),
        include_str!("../plugins/tasks/main.rhai"),
    ),
    (
        "contents",
        include_str!("../plugins/contents/plugin.json"),
        include_str!("../plugins/contents/main.rhai"),
    ),
];

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct About {
    pub name: String,
    pub about: String,
    pub version: String,
    pub icon: String,
}

/// what a script may look at
pub struct Snap {
    pub dir: PathBuf,
    pub notes: Arc<Vec<Note>>,
    pub index: Arc<Index>,
    /// the open note as it is on the screen
    pub now: Option<(PathBuf, String)>,
    pub picked: String,
}

impl Snap {
    /// a note as scripts call it: its path in the folder without .md
    fn call(&self, p: &Path) -> String {
        let p = p.strip_prefix(&self.dir).unwrap_or(p).to_string_lossy();
        p.strip_suffix(".md").unwrap_or(&p).into()
    }
    fn find(&self, n: &str) -> Option<usize> {
        links::Names::new(&self.dir, &self.notes).find(n, None)
    }
    /// what is on the screen counts, not what was saved
    fn text<'a>(&'a self, n: &'a Note) -> &'a str {
        match &self.now {
            Some((p, t)) if *p == n.path => t,
            _ => &n.text,
        }
    }
}

/// what a script wants
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Say(String, bool),
    /// a new note, never over an old one
    Create(String, String),
    /// a note as a whole, also over an old one
    Write(String, String),
    Append(String, String),
    Open(String, Option<usize>),
    Insert(String),
    /// all of the text of the open note
    Replace(String),
}

#[derive(Clone, Debug)]
pub struct Command {
    pub plugin: String,
    pub id: String,
    pub arg: Dynamic,
    pub title: String,
    pub icon: String,
    pub keys: String,
}

#[derive(Clone, Debug, Default)]
pub struct Panel {
    pub plugin: String,
    pub title: String,
    pub icon: String,
    pub rows: Vec<Row>,
}
#[derive(Clone, Debug, Default)]
pub struct Row {
    pub text: String,
    pub about: String,
    pub depth: usize,
    pub note: Option<String>,
    pub line: Option<usize>,
    /// a command of the plugin instead of a note
    pub run: Option<(String, Dynamic)>,
}

struct Desk {
    snap: Option<Arc<Snap>>,
    acts: Vec<Act>,
    kept: serde_json::Map<String, serde_json::Value>,
    changed: bool,
    end: Instant,
}

pub struct Plugin {
    /// `own:daily` or `user:name`, so that nobody takes the place of ours
    pub id: String,
    pub about: About,
    /// its folder; ours have none
    pub dir: Option<PathBuf>,
    /// where it was taken from
    pub from: Option<String>,
    /// why it can't be used
    pub bad: Option<String>,
    script: Option<Script>,
}

struct Script {
    engine: Engine,
    ast: AST,
    desk: Arc<Mutex<Desk>>,
    /// one call after another
    turn: Mutex<()>,
    file: PathBuf,
}

pub fn home() -> PathBuf {
    store::config_dir("inkling").join("plugins")
}

/// ours, and those of the user
pub fn all() -> Vec<Arc<Plugin>> {
    let mut v: Vec<Arc<Plugin>> = OWN
        .iter()
        .map(|(n, about, code)| Arc::new(Plugin::new(format!("own:{n}"), about, code, None)))
        .collect();
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(home())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && !name(p).starts_with('.'))
        .collect();
    dirs.sort();
    for d in dirs {
        let id = format!("user:{}", name(&d));
        v.push(Arc::new(match fetch(&d) {
            Ok((about, code)) => {
                let mut p = Plugin::new(id, &about, &code, Some(d.clone()));
                p.from = std::fs::read_to_string(d.join("source"))
                    .ok()
                    .map(|s| s.trim().into());
                p
            }
            Err(e) => Plugin {
                about: About {
                    name: name(&d),
                    ..Default::default()
                },
                id,
                dir: Some(d),
                from: None,
                bad: Some(e),
                script: None,
            },
        }))
    }
    v
}

fn name(p: &Path) -> String {
    p.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// both files of a plugin
fn fetch(d: &Path) -> Result<(String, String), String> {
    let one = |n: &str| {
        let p = d.join(n);
        let m = std::fs::symlink_metadata(&p).map_err(|_| format!("there is no {n} in it"))?;
        if !m.is_file() || m.len() > BIG {
            return Err(format!("{n} is no small plain file"));
        }
        std::fs::read_to_string(&p).map_err(|e| format!("{n}: {e}"))
    };
    Ok((one("plugin.json")?, one("main.rhai")?))
}

/// Takes a plugin from a folder or from a git address and gives its id. It is not on yet.
pub fn add(from: &str) -> Result<String, String> {
    let given = coral::model::expand(from.trim());
    let (tmp, dir, called);
    if given.is_dir() {
        dir = given.clone();
        called = name(&std::fs::canonicalize(&given).unwrap_or(given));
        tmp = None
    } else {
        let a = crate::sync::address(from)?;
        let t = store::cache_home().join(format!("reef/inkling/plugin-{}", std::process::id()));
        std::fs::remove_dir_all(&t).ok();
        if let Some(p) = t.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?
        }
        let mut c = crate::sync::command(None);
        c.args(["clone", "-q", "--depth", "1", "--no-tags", "--", &a])
            .arg(&t);
        crate::sync::run(c)?;
        called = a
            .trim_end_matches('/')
            .trim_end_matches(".git")
            .rsplit(['/', ':'])
            .next()
            .unwrap_or("plugin")
            .into();
        dir = t.clone();
        tmp = Some(t)
    }
    let r = keep(&dir, &called, from.trim());
    if let Some(t) = tmp {
        std::fs::remove_dir_all(t).ok();
    }
    r
}

fn keep(dir: &Path, called: &str, from: &str) -> Result<String, String> {
    let (about, code) = fetch(dir)?;
    let called = crate::vault::tidy(called.trim_start_matches("inkling-"));
    if called.is_empty() {
        return Err("it has no name".into());
    }
    let p = Plugin::new(String::new(), &about, &code, None);
    if let Some(b) = p.bad {
        return Err(b);
    }
    let to = home().join(&called);
    let put =
        |n: &str, t: &str| crate::vault::write(&to.join(n), t).map_err(|e| format!("{n}: {e}"));
    std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
    put("plugin.json", &about)?;
    put("main.rhai", &code)?;
    put("source", from)?;
    Ok(format!("user:{called}"))
}

fn fail(s: impl Into<String>) -> Fail {
    s.into().into()
}

/// what went wrong, without the tower of names around it
fn plainly(e: EvalAltResult) -> String {
    let at = e.position();
    let e = match e {
        EvalAltResult::ErrorTerminated(..) | EvalAltResult::ErrorTooManyOperations(_) => {
            "it took too long and was stopped".into()
        }
        EvalAltResult::ErrorInFunctionCall(_, _, e, _) => plainly(*e),
        e => e.to_string(),
    };
    match at.line() {
        Some(l) if !e.contains("line") => format!("{e} (line {l})"),
        _ => e,
    }
}

fn map<const N: usize>(v: [(&str, Dynamic); N]) -> Dynamic {
    let m: Map = v.into_iter().map(|(k, x)| (k.into(), x)).collect();
    m.into()
}

impl Plugin {
    fn new(id: String, about: &str, code: &str, dir: Option<PathBuf>) -> Plugin {
        let (about, mut bad) = match serde_json::from_str::<About>(about) {
            Ok(a) if !a.name.trim().is_empty() => (a, None),
            Ok(a) => (a, Some("plugin.json gives no name".into())),
            Err(e) => (About::default(), Some(format!("plugin.json: {e}"))),
        };
        let desk = Arc::new(Mutex::new(Desk {
            snap: None,
            acts: vec![],
            kept: Default::default(),
            changed: false,
            end: Instant::now(),
        }));
        let engine = engine(&desk);
        let script = match engine.compile(code) {
            Ok(ast) => Some(Script {
                file: store::state_dir("inkling")
                    .join("plugins")
                    .join(format!("{}.json", id.replace(':', "-"))),
                turn: Mutex::new(()),
                engine,
                ast,
                desk,
            }),
            Err(e) => {
                bad = bad.or(Some(format!("main.rhai: {e}")));
                None
            }
        };
        Plugin {
            id,
            about,
            dir,
            from: None,
            bad,
            script,
        }
    }

    /// has it a function of this name
    pub fn has(&self, f: &str, args: usize) -> bool {
        self.script.as_ref().is_some_and(|s| {
            s.ast
                .iter_functions()
                .any(|x| x.name == f && x.params.len() == args)
        })
    }

    /// Calls a function of the script; slow, never on the thread of the window
    fn call(
        &self,
        snap: &Arc<Snap>,
        f: &str,
        args: Vec<Dynamic>,
    ) -> Result<(Dynamic, Vec<Act>), String> {
        if !self.has(f, args.len()) {
            return Ok((Dynamic::UNIT, vec![]));
        }
        let Some(s) = &self.script else {
            return Ok((Dynamic::UNIT, vec![]));
        };
        let _one = s.turn.lock().unwrap_or_else(|e| e.into_inner());
        {
            let mut d = s.desk.lock().unwrap_or_else(|e| e.into_inner());
            *d = Desk {
                snap: Some(snap.clone()),
                acts: vec![],
                kept: store::read(&s.file),
                changed: false,
                end: Instant::now() + TIME,
            }
        }
        // a script that calls itself without an end needs room until it is stopped
        let r = std::thread::scope(|t| {
            std::thread::Builder::new()
                .stack_size(32 << 20)
                .spawn_scoped(t, || {
                    s.engine
                        .call_fn::<Dynamic>(&mut Scope::new(), &s.ast, f, args)
                })
                .map_err(|e| e.to_string())
                .map(|h| {
                    h.join()
                        .unwrap_or_else(|_| Err(fail("it broke down")))
                        .map_err(|e| plainly(*e))
                })
        });
        let mut d = s.desk.lock().unwrap_or_else(|e| e.into_inner());
        d.snap = None;
        let acts = std::mem::take(&mut d.acts);
        let r = r.and_then(|r| r)?;
        if d.changed {
            store::write(&s.file, &d.kept)
        }
        Ok((r, acts))
    }

    pub fn commands(&self, snap: &Arc<Snap>) -> Result<Vec<Command>, String> {
        let (r, _) = self.call(snap, "commands", vec![])?;
        Ok(maps(r)
            .take(200)
            .filter_map(|m| {
                Some(Command {
                    plugin: self.id.clone(),
                    id: word(&m, "id")?,
                    arg: m.get("arg").cloned().unwrap_or(Dynamic::UNIT),
                    title: word(&m, "title")?,
                    icon: word(&m, "icon").unwrap_or_else(|| self.about.icon.clone()),
                    keys: word(&m, "keys").unwrap_or_default().to_lowercase(),
                })
            })
            .collect())
    }
    pub fn run(&self, snap: &Arc<Snap>, id: &str, arg: Dynamic) -> Result<Vec<Act>, String> {
        let n = if self.has("run", 2) {
            vec![id.to_string().into(), arg]
        } else {
            vec![id.to_string().into()]
        };
        Ok(self.call(snap, "run", n)?.1)
    }
    pub fn saved(&self, snap: &Arc<Snap>, p: &Path) -> Result<Vec<Act>, String> {
        Ok(self.call(snap, "on_save", vec![snap.call(p).into()])?.1)
    }
    pub fn panels(&self, snap: &Arc<Snap>) -> Result<Vec<Panel>, String> {
        let (r, _) = self.call(snap, "panel", vec![])?;
        Ok(maps(r)
            .take(8)
            .map(|m| Panel {
                plugin: self.id.clone(),
                title: word(&m, "title").unwrap_or_else(|| self.about.name.clone()),
                icon: word(&m, "icon").unwrap_or_else(|| self.about.icon.clone()),
                rows: maps(m.get("rows").cloned().unwrap_or_default())
                    .take(200)
                    .map(|r| Row {
                        text: word(&r, "text").unwrap_or_default(),
                        about: word(&r, "about").unwrap_or_default(),
                        depth: number(&r, "depth").unwrap_or(0).min(6),
                        note: word(&r, "note"),
                        line: number(&r, "line"),
                        run: word(&r, "run")
                            .map(|x| (x, r.get("arg").cloned().unwrap_or(Dynamic::UNIT))),
                    })
                    .collect(),
            })
            .collect())
    }
}

/// the maps of a list, or of the one map that was given instead of a list
fn maps(d: Dynamic) -> impl Iterator<Item = Map> {
    let v: Array = if d.is_map() {
        vec![d]
    } else {
        d.try_cast::<Array>().unwrap_or_default()
    };
    v.into_iter().filter_map(|x| x.try_cast::<Map>())
}
fn word(m: &Map, k: &str) -> Option<String> {
    let d = m.get(k)?;
    (!d.is_unit())
        .then(|| d.to_string())
        .map(|s| s.replace('\n', " ").chars().take(300).collect())
        .filter(|s: &String| !s.is_empty())
}
fn number(m: &Map, k: &str) -> Option<usize> {
    usize::try_from(m.get(k)?.as_int().ok()?).ok()
}

/// the language with all that a script may do
fn engine(desk: &Arc<Mutex<Desk>>) -> Engine {
    let mut e = Engine::new();
    e.set_max_operations(20_000_000)
        .set_max_call_levels(48)
        .set_max_expr_depths(64, 64)
        .set_max_string_size(4 << 20)
        .set_max_array_size(100_000)
        .set_max_map_size(20_000)
        .set_max_functions(300)
        .set_max_variables(400)
        .disable_symbol("eval");
    e.on_print(|s| eprintln!("plugin: {s}"));
    e.on_debug(|s, _, _| eprintln!("plugin: {s}"));
    let d = desk.clone();
    e.on_progress(move |n| {
        // the clock is asked now and then
        (n % 256 == 0 && d.lock().is_ok_and(|d| Instant::now() > d.end)).then_some(Dynamic::UNIT)
    });

    // what it may read
    macro_rules! look {
        ($name:literal, |$s:ident $(, $a:ident : $t:ty)*| -> $r:ty $body:block) => {{
            let d = desk.clone();
            e.register_fn($name, move |$($a: $t),*| -> Result<$r, Fail> {
                let snap = {
                    let d = d.lock().map_err(|_| fail("it broke down"))?;
                    if Instant::now() > d.end {
                        return Err(EvalAltResult::ErrorTerminated(
                            Dynamic::UNIT,
                            rhai::Position::NONE,
                        )
                        .into());
                    }
                    d.snap.clone().ok_or_else(|| fail("there are no notes now"))?
                };
                let $s: &Snap = &snap;
                $body
            });
        }};
    }
    /// `k` is its place in the index, which may be older than the list
    fn entry(s: &Snap, i: usize, k: Option<usize>) -> Dynamic {
        let n = &s.notes[i];
        let at =
            n.at.duration_since(std::time::SystemTime::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs() as i64);
        let tags: Array = k
            .and_then(|k| s.index.tags.get(k))
            .into_iter()
            .flatten()
            .map(|t| t.clone().into())
            .collect();
        map([
            ("name", n.name.clone().into()),
            ("path", s.call(&n.path).into()),
            ("changed", at.into()),
            ("tags", tags.into()),
        ])
    }
    look!("notes", |s| -> Array {
        let by = s.index.places();
        Ok((0..s.notes.len())
            .map(|i| entry(s, i, by.get(s.notes[i].path.as_path()).copied()))
            .collect())
    });
    look!("note", |s| -> Dynamic {
        let Some((p, t)) = &s.now else {
            return Ok(Dynamic::UNIT);
        };
        let Some(i) = s.notes.iter().position(|n| n.path == *p) else {
            return Ok(Dynamic::UNIT);
        };
        let mut m = entry(s, i, s.index.of(p)).cast::<Map>();
        m.insert("text".into(), t.clone().into());
        Ok(m.into())
    });
    look!("selection", |s| -> String { Ok(s.picked.clone()) });
    look!("exists", |s, n: ImmutableString| -> bool {
        Ok(s.find(&n).is_some())
    });
    look!("text", |s, n: ImmutableString| -> String {
        let i = s
            .find(&n)
            .ok_or_else(|| fail(format!("there is no note {n}")))?;
        Ok(s.text(&s.notes[i]).into())
    });
    look!("search", |s, q: ImmutableString| -> Array {
        let (q, by) = (q.to_lowercase(), s.index.places());
        Ok((0..s.notes.len())
            .filter(|i| s.text(&s.notes[*i]).to_lowercase().contains(&q))
            .take(500)
            .map(|i| entry(s, i, by.get(s.notes[i].path.as_path()).copied()))
            .collect())
    });
    look!("links", |s, n: ImmutableString| -> Array {
        let Some(k) = s.find(&n).and_then(|i| s.index.of(&s.notes[i].path)) else {
            return Ok(vec![]);
        };
        Ok(s.index.out[k]
            .iter()
            .map(|o| match o {
                links::Out::To(i) => s.call(&s.index.paths[*i]).into(),
                links::Out::Missing(n) => n.clone().into(),
            })
            .collect())
    });
    look!("backlinks", |s, n: ImmutableString| -> Array {
        let Some(k) = s.find(&n).and_then(|i| s.index.of(&s.notes[i].path)) else {
            return Ok(vec![]);
        };
        Ok(s.index.back[k]
            .iter()
            .map(|b| {
                map([
                    ("path", s.call(&s.index.paths[b.from]).into()),
                    ("line", (b.line as i64).into()),
                    ("text", b.text.clone().into()),
                ])
            })
            .collect())
    });
    look!("tasks", |s| -> Array {
        let mut v = vec![];
        for n in s.notes.iter() {
            for (i, l) in s.text(n).lines().enumerate() {
                let r = l.trim_start();
                let Some(r) = r.strip_prefix("- [").or_else(|| r.strip_prefix("* [")) else {
                    continue;
                };
                let done = match r.get(..2) {
                    Some(" ]") => false,
                    Some("x]" | "X]") => true,
                    _ => continue,
                };
                v.push(map([
                    ("text", r[2..].trim().to_string().into()),
                    ("done", done.into()),
                    ("note", n.name.clone().into()),
                    ("path", s.call(&n.path).into()),
                    ("line", (i as i64).into()),
                ]));
                if v.len() == 5000 {
                    return Ok(v);
                }
            }
        }
        Ok(v)
    });
    e.register_fn("headings", |t: ImmutableString| -> Array {
        links::headings(&t)
            .into_iter()
            .map(|(d, t, l)| {
                map([
                    ("depth", (d as i64).into()),
                    ("text", t.into()),
                    ("line", (l as i64).into()),
                ])
            })
            .collect()
    });
    fn date(f: &str, days: i64) -> Result<String, Fail> {
        let days = days.clamp(-100_000, 100_000);
        let t = jiff::ZonedDateTime::now()
            .checked_add(jiff::Span::new().days(days))
            .map_err(|e| fail(e.to_string()))?;
        jiff::fmt::strtime::format(f, &t).map_err(|e| fail(e.to_string()))
    }
    e.register_fn("date", |f: ImmutableString| date(&f, 0));
    e.register_fn("date", |f: ImmutableString, days: i64| date(&f, days));

    // what it may want
    macro_rules! want {
        ($name:literal, |$($a:ident : $t:ty),*| $act:expr) => {{
            let d = desk.clone();
            e.register_fn($name, move |$($a: $t),*| -> Result<(), Fail> {
                let mut d = d.lock().map_err(|_| fail("it broke down"))?;
                if d.acts.len() >= 100 {
                    return Err(fail("it wants too much at once"));
                }
                d.acts.push($act);
                Ok(())
            });
        }};
    }
    type S = ImmutableString;
    want!("say", |t: S| Act::Say(t.into(), false));
    want!("warn", |t: S| Act::Say(t.into(), true));
    want!("create", |n: S, t: S| Act::Create(n.into(), t.into()));
    want!("write", |n: S, t: S| Act::Write(n.into(), t.into()));
    want!("append", |n: S, t: S| Act::Append(n.into(), t.into()));
    want!("open", |n: S| Act::Open(n.into(), None));
    want!("open", |n: S, l: i64| Act::Open(
        n.into(),
        usize::try_from(l).ok()
    ));
    want!("insert", |t: S| Act::Insert(t.into()));
    want!("replace_all", |t: S| Act::Replace(t.into()));

    // what it keeps for the next time
    let d = desk.clone();
    e.register_fn("recall", move |k: S| -> Result<Dynamic, Fail> {
        let d = d.lock().map_err(|_| fail("it broke down"))?;
        match d.kept.get(k.as_str()) {
            Some(v) => rhai::serde::to_dynamic(v),
            None => Ok(Dynamic::UNIT),
        }
    });
    let d = desk.clone();
    e.register_fn("remember", move |k: S, v: Dynamic| -> Result<(), Fail> {
        if v.is::<FnPtr>() {
            return Err(fail("a function can't be remembered"));
        }
        let v: serde_json::Value = rhai::serde::from_dynamic(&v)?;
        let mut d = d.lock().map_err(|_| fail("it broke down"))?;
        if d.kept.len() >= 1000 || v.to_string().len() > 64 << 10 {
            return Err(fail("that is too much to remember"));
        }
        d.kept.insert(k.into(), v);
        d.changed = true;
        Ok(())
    });
    e
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    use std::time::SystemTime;

    fn snap(v: &[(&str, &str)], now: Option<usize>) -> Arc<Snap> {
        let dir = PathBuf::from("/v");
        let notes: Vec<Note> = v
            .iter()
            .map(|(p, t)| {
                let path = dir.join(format!("{p}.md"));
                Note {
                    name: path.file_stem().unwrap().to_string_lossy().into(),
                    path,
                    at: SystemTime::UNIX_EPOCH,
                    text: t.to_string(),
                }
            })
            .collect();
        Arc::new(Snap {
            index: Arc::new(Index::new(&dir, &notes)),
            now: now.map(|i| (notes[i].path.clone(), notes[i].text.clone())),
            notes: Arc::new(notes),
            dir,
            picked: "picked".into(),
        })
    }
    fn plugin(code: &str) -> Plugin {
        coral::testing::tree("plugins");
        let p = Plugin::new(
            format!("user:t{}", code.len()),
            r#"{"name":"t"}"#,
            code,
            None,
        );
        assert_eq!(p.bad, None);
        p
    }
    fn own(n: &str) -> Arc<Plugin> {
        coral::testing::tree("plugins");
        let p = all()
            .into_iter()
            .find(|p| p.id == format!("own:{n}"))
            .unwrap();
        assert_eq!(p.bad, None);
        p
    }

    #[test]
    fn ours_work() {
        let s = snap(
            &[
                ("a", "# A\n- [ ] milk\n## B\n- [x] done [[c/b]]"),
                ("c/b", "- [ ] tea"),
                ("Templates/Letter", "Dear {{title}}, {{date}}"),
            ],
            Some(0),
        );
        let d = own("daily");
        let c = d.commands(&s).unwrap();
        assert_eq!((c.len(), c[0].keys.as_str()), (3, "ctrl-d"));
        let r = d.run(&s, &c[0].id, c[0].arg.clone()).unwrap();
        let day = jiff::ZonedDateTime::now()
            .strftime("Daily/%Y-%m-%d")
            .to_string();
        assert!(matches!(&r[0], Act::Create(n, t) if *n == day && t.starts_with("# ")));
        assert_eq!(r[1], Act::Open(day, None));

        let t = own("tasks");
        let p = t.panels(&s).unwrap();
        assert_eq!(p[0].rows.len(), 2);
        assert_eq!(
            (p[0].rows[0].text.as_str(), p[0].rows[0].line),
            ("milk", Some(1))
        );
        let r = t.run(&s, "gather", Dynamic::UNIT).unwrap();
        assert_eq!(
            r[0],
            Act::Write(
                "To do".into(),
                "# To do\n\n## [[a]]\n\n- milk\n\n## [[c/b]]\n\n- tea\n".into()
            )
        );

        let t = own("templates");
        let c = t.commands(&s).unwrap();
        assert_eq!(c[0].title, "New note from Letter");
        let r = t.run(&s, "new", c[0].arg.clone()).unwrap();
        assert!(
            matches!(&r[0], Act::Create(n, t) if n.starts_with("Letter 2") && t.starts_with("Dear Letter 2"))
        );
        let r = t.run(&s, "insert", c[0].arg.clone()).unwrap();
        assert!(matches!(&r[0], Act::Insert(t) if t.starts_with("Dear a, 2")));

        let t = own("contents");
        assert_eq!(t.panels(&s).unwrap()[0].rows[1].depth, 1);
        let r = t.run(&s, "insert", Dynamic::UNIT).unwrap();
        assert_eq!(r, [Act::Insert("- [[#A]]\n  - [[#B]]\n".into())]);
    }

    #[test]
    fn a_script_sees_the_notes() {
        let s = snap(&[("a", "to [[b]] #x"), ("d/b", "")], Some(0));
        let p = plugin(
            r#"
            fn run(id) {
                let n = 1;
                let was = recall("n");
                if was != () { n = was + 1; }
                remember("n", n);
                say(`${id} ${n} ${selection()} ${note().tags[0]} ${links("a")[0]} ${backlinks("b")[0].text}`);
                say(`${search("TO [[")[0].name} ${exists("nope")} ${notes().len()}`);
            }
            fn on_save(n) { append(n, "!"); }
        "#,
        );
        for i in 1..3 {
            let r = p.run(&s, "go", Dynamic::UNIT).unwrap();
            assert_eq!(
                r[0],
                Act::Say(format!("go {i} picked x d/b to [[b]] #x"), false)
            );
            assert_eq!(r[1], Act::Say("a false 2".into(), false));
        }
        assert_eq!(
            p.saved(&s, Path::new("/v/d/b.md")).unwrap(),
            [Act::Append("d/b".into(), "!".into())]
        );
        assert!(p.commands(&s).unwrap().is_empty() && p.panels(&s).unwrap().is_empty());
    }

    #[test]
    fn a_script_stays_in_its_box() {
        let s = snap(&[("a", "")], None);
        let t = Instant::now();
        for (code, say) in [
            ("fn run(id) { loop {} }", "too long"),
            ("fn run(id) { run(id) }", ""),
            ("fn run(id) { let s = \"xxxxxxxx\"; loop { s += s; } }", ""),
            ("fn run(id) { let a = []; loop { a.push(1); } }", ""),
            ("fn run(id) { loop { say(\"x\"); } }", "too much"),
            ("fn run(id) { text(\"no\") }", "no note no"),
            ("fn run(id) { date(\"%Q%\") }", ""),
            ("fn run(id) { nothing() }", "nothing"),
        ] {
            let e = plugin(code).run(&s, "x", Dynamic::UNIT).unwrap_err();
            assert!(e.contains(say), "{code}: {e}")
        }
        assert!(t.elapsed() < Duration::from_secs(12));
        // there is no way to files, other scripts or programs in the language
        for code in ["import \"x\" as x;", "eval(\"1\")", "fn a( {"] {
            let p = Plugin::new("user:x".into(), r#"{"name":"t"}"#, code, None);
            let worked = p.bad.is_none();
            assert!(!worked, "{code}")
        }
    }

    #[test]
    fn a_plugin_is_taken_in() {
        let d = coral::testing::tree("plugin-add").join("inkling-hello");
        std::fs::create_dir_all(&d).unwrap();
        let from = d.to_string_lossy().into_owned();
        assert!(add(&from).unwrap_err().contains("plugin.json"));
        std::fs::write(d.join("plugin.json"), r#"{"name":"Hello"}"#).unwrap();
        std::os::unix::fs::symlink("/etc/passwd", d.join("main.rhai")).unwrap();
        assert!(add(&from).is_err());
        std::fs::remove_file(d.join("main.rhai")).unwrap();
        std::fs::write(d.join("main.rhai"), "fn run(id) { say(id) }").unwrap();
        assert_eq!(add(&from).unwrap(), "user:hello");
        // the same by git
        for a in [
            vec!["init", "-q"],
            vec!["add", "."],
            vec![
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-q",
                "-m",
                "x",
            ],
        ] {
            let mut c = crate::sync::command(Some(&d));
            c.args(a);
            crate::sync::run(c).unwrap();
        }
        assert_eq!(add(&format!("file://{from}")).unwrap(), "user:hello");
        let p = all().into_iter().find(|p| p.id == "user:hello").unwrap();
        assert_eq!((p.about.name.as_str(), p.bad.clone()), ("Hello", None));
        assert!(p.from.as_ref().unwrap().starts_with("file://"));
    }
}
