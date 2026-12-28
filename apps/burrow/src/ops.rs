//! work on files: a queue with progress, pause, questions and undo
use std::collections::HashSet;
use std::ffi::CString;
use std::fs;
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::model::{home, plural, split_name, weigh};
pub use coral::trash::{
    data_home, free, home_trash, info_of, rename_new, trash, trash_dirs, trashed,
};

#[derive(Clone, Debug)]
pub enum Task {
    Copy {
        src: Vec<PathBuf>,
        to: PathBuf,
    },
    Move {
        src: Vec<PathBuf>,
        to: PathBuf,
    },
    Link {
        src: Vec<PathBuf>,
        to: PathBuf,
    },
    Trash {
        src: Vec<PathBuf>,
    },
    Delete {
        src: Vec<PathBuf>,
    },
    /// (file in the trash, where it was)
    Restore {
        items: Vec<(PathBuf, PathBuf)>,
    },
    EmptyTrash,
    Rename {
        pairs: Vec<(PathBuf, PathBuf)>,
    },
    Folder {
        path: PathBuf,
    },
    File {
        path: PathBuf,
        from: Option<PathBuf>,
    },
    Extract {
        src: Vec<PathBuf>,
        to: PathBuf,
        password: Option<String>,
    },
    /// some members of an archive
    Pull {
        archive: PathBuf,
        members: Vec<String>,
        strip: String,
        to: PathBuf,
        password: Option<String>,
    },
    Compress {
        src: Vec<PathBuf>,
        out: PathBuf,
        password: Option<String>,
    },
    Mode {
        items: Vec<(PathBuf, u32)>,
    },
}

#[derive(Clone, Debug)]
pub enum Step {
    /// it is at `now`, it was at `was`
    Moved {
        now: PathBuf,
        was: PathBuf,
    },
    Made(PathBuf),
    Trashed {
        file: PathBuf,
        was: PathBuf,
    },
    Mode(PathBuf, u32),
}

#[derive(Clone)]
pub struct Past {
    pub title: String,
    pub steps: Vec<Step>,
    pub task: Option<Task>,
}

#[derive(Clone, Debug)]
pub struct Conflict {
    pub from: PathBuf,
    pub to: PathBuf,
    pub dirs: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Answer {
    Replace,
    Skip,
    Both,
    Merge,
    Newer,
    Stop,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Waiting,
    Running,
    Done,
    Failed,
    Stopped,
}

pub struct Job {
    pub id: u64,
    pub title: String,
    pub icon: &'static str,
    pub task: Task,
    pub total: AtomicU64,
    pub done: AtomicU64,
    pub files: AtomicU64,
    pub files_done: AtomicU64,
    /// the total is not known, only that something is going on
    pub counting: AtomicBool,
    pub current: Mutex<String>,
    pub paused: AtomicBool,
    pub cancel: AtomicBool,
    pub state: Mutex<State>,
    pub ask: Mutex<Option<Conflict>>,
    answer: Mutex<Option<(Answer, bool)>>,
    wake: Condvar,
    /// answers meant for all: for files, for folders
    all: Mutex<(Option<Answer>, Option<Answer>)>,
    pub errors: Mutex<Vec<String>>,
    pub steps: Mutex<Vec<Step>>,
    pub started: Instant,
    pub needs_password: AtomicBool,
    undoing: bool,
    pub quiet: bool,
    /// the last measure of the speed: when, bytes, bytes a second
    pub pace: Mutex<(Instant, u64, f64)>,
}

#[derive(Clone)]
pub enum Event {
    Started,
    Changed,
    Finished(Arc<Job>),
}

struct Stop;
type Go<T = ()> = Result<T, Stop>;

pub struct Engine {
    pub jobs: Mutex<Vec<Arc<Job>>>,
    pub undo: Mutex<Vec<Past>>,
    pub redo: Mutex<Vec<Past>>,
    next: AtomicU64,
    busy: (Mutex<HashSet<u64>>, Condvar),
    listeners: Mutex<Vec<async_channel::Sender<Event>>>,
}

pub fn engine() -> &'static Engine {
    static E: OnceLock<Engine> = OnceLock::new();
    E.get_or_init(|| Engine {
        jobs: Default::default(),
        undo: Default::default(),
        redo: Default::default(),
        next: AtomicU64::new(1),
        busy: Default::default(),
        listeners: Default::default(),
    })
}

fn names(src: &[PathBuf]) -> String {
    match src {
        [one] => one
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        _ => plural(src.len(), "item"),
    }
}

fn place(p: &Path) -> String {
    if p == home() {
        "home".into()
    } else {
        p.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "/".into())
    }
}

impl Task {
    pub fn title(&self) -> (String, &'static str) {
        match self {
            Task::Copy { src, to } => (format!("copy {} to {}", names(src), place(to)), "copy"),
            Task::Move { src, to } => (
                format!("move {} to {}", names(src), place(to)),
                "arrows-move",
            ),
            Task::Link { src, .. } => (format!("link {}", names(src)), "link"),
            Task::Trash { src } => (format!("trash {}", names(src)), "trash"),
            Task::Delete { src } => (format!("delete {}", names(src)), "trash-x"),
            Task::Restore { items } => (
                format!(
                    "restore {}",
                    names(&items.iter().map(|i| i.1.clone()).collect::<Vec<_>>())
                ),
                "arrow-back-up",
            ),
            Task::EmptyTrash => ("empty the trash".into(), "trash-x"),
            Task::Rename { pairs } => (
                if let [(a, b)] = &pairs[..] {
                    format!("rename {} to {}", place(a), place(b))
                } else {
                    format!("rename {}", plural(pairs.len(), "item"))
                },
                "pencil",
            ),
            Task::Folder { path } => (format!("new folder {}", place(path)), "folder-plus"),
            Task::File { path, .. } => (format!("new file {}", place(path)), "file-plus"),
            Task::Extract { src, .. } => (format!("extract {}", names(src)), "file-zip"),
            Task::Pull {
                archive, members, ..
            } => (
                format!(
                    "extract {} from {}",
                    plural(members.len(), "item"),
                    place(archive)
                ),
                "file-zip",
            ),
            Task::Compress { out, .. } => (format!("make {}", place(out)), "file-zip"),
            Task::Mode { items } => (
                format!(
                    "permissions of {}",
                    names(&items.iter().map(|i| i.0.clone()).collect::<Vec<_>>())
                ),
                "lock",
            ),
        }
    }

    /// the disk that does the writing: two heavy jobs on one disk wait for each other
    fn disk(&self) -> u64 {
        let p = match self {
            Task::Copy { to, .. } | Task::Extract { to, .. } | Task::Pull { to, .. } => to.clone(),
            Task::Move { src, to } => {
                let d = dev(to);
                if src.iter().all(|s| dev(s) == d) {
                    return 0;
                }
                to.clone()
            }
            Task::Compress { out, .. } => out.parent().map(Path::to_path_buf).unwrap_or_default(),
            _ => return 0,
        };
        dev(&p)
    }
}

fn dev(p: &Path) -> u64 {
    fs::symlink_metadata(p).map(|m| m.dev()).unwrap_or(0)
}

impl Engine {
    pub fn listen(&self) -> async_channel::Receiver<Event> {
        let (tx, rx) = async_channel::unbounded();
        self.listeners.lock().unwrap().push(tx);
        rx
    }

    fn tell(&self, e: Event) {
        self.listeners
            .lock()
            .unwrap()
            .retain(|l| l.try_send(e.clone()).is_ok());
    }

    pub fn run(&'static self, task: Task) -> Arc<Job> {
        self.redo.lock().unwrap().clear();
        self.start(task, None)
    }

    fn start(&'static self, task: Task, undo: Option<(String, Vec<Step>)>) -> Arc<Job> {
        let (title, icon) = match &undo {
            Some((t, _)) => (format!("undo: {t}"), "arrow-back-up"),
            None => task.title(),
        };
        let now = Instant::now();
        let job = Arc::new(Job {
            id: self.next.fetch_add(1, Relaxed),
            title,
            icon,
            total: 0.into(),
            done: 0.into(),
            files: 0.into(),
            files_done: 0.into(),
            counting: true.into(),
            current: Default::default(),
            paused: false.into(),
            cancel: false.into(),
            state: Mutex::new(State::Waiting),
            ask: Default::default(),
            answer: Default::default(),
            wake: Condvar::new(),
            all: Default::default(),
            errors: Default::default(),
            steps: Default::default(),
            started: now,
            needs_password: false.into(),
            undoing: undo.is_some(),
            quiet: matches!(
                task,
                Task::Folder { .. }
                    | Task::File { .. }
                    | Task::Rename { .. }
                    | Task::Mode { .. }
                    | Task::Link { .. }
            ),
            pace: Mutex::new((now, 0, 0.)),
            task,
        });
        self.jobs.lock().unwrap().push(job.clone());
        self.tell(Event::Started);
        let j = job.clone();
        std::thread::Builder::new()
            .name("files-job".into())
            .spawn(move || self.work(j, undo))
            .ok();
        job
    }

    fn work(&'static self, job: Arc<Job>, undo: Option<(String, Vec<Step>)>) {
        let disk = if undo.is_some() { 0 } else { job.task.disk() };
        if disk != 0 {
            let mut b = self.busy.0.lock().unwrap();
            while b.contains(&disk) && !job.cancel.load(Relaxed) {
                b = self
                    .busy
                    .1
                    .wait_timeout(b, Duration::from_millis(200))
                    .unwrap()
                    .0;
            }
            b.insert(disk);
        }
        *job.state.lock().unwrap() = State::Running;
        self.tell(Event::Changed);
        let r = match undo.clone() {
            Some((_, steps)) => job.undo(steps),
            None => job.go(),
        };
        if disk != 0 {
            self.busy.0.lock().unwrap().remove(&disk);
            self.busy.1.notify_all();
        }
        let steps = std::mem::take(&mut *job.steps.lock().unwrap());
        let failed = !job.errors.lock().unwrap().is_empty();
        *job.state.lock().unwrap() = if r.is_err() {
            State::Stopped
        } else if failed {
            State::Failed
        } else {
            State::Done
        };
        if !steps.is_empty() && !job.undoing {
            let mut u = self.undo.lock().unwrap();
            u.push(Past {
                title: job.title.clone(),
                steps,
                task: Some(job.task.clone()),
            });
            if u.len() > 100 {
                u.remove(0);
            }
        }
        self.jobs.lock().unwrap().retain(|j| j.id != job.id);
        self.tell(Event::Finished(job));
    }

    pub fn undo(&'static self) -> Option<String> {
        let p = self.undo.lock().unwrap().pop()?;
        let title = p.title.clone();
        self.redo.lock().unwrap().push(p.clone());
        self.start(
            p.task.unwrap_or(Task::EmptyTrash),
            Some((title.clone(), p.steps)),
        );
        Some(title)
    }

    pub fn redo(&'static self) -> Option<String> {
        let p = self.redo.lock().unwrap().pop()?;
        let t = p.task?;
        self.start(t, None);
        Some(p.title)
    }
}

impl Job {
    pub fn state(&self) -> State {
        *self.state.lock().unwrap()
    }

    pub fn part(&self) -> Option<f32> {
        let t = self.total.load(Relaxed);
        if self.counting.load(Relaxed) || t == 0 {
            None
        } else {
            Some((self.done.load(Relaxed) as f32 / t as f32).min(1.))
        }
    }

    /// bytes a second, smoothed
    pub fn speed(&self) -> f64 {
        let mut p = self.pace.lock().unwrap();
        let d = self.done.load(Relaxed);
        let t = p.0.elapsed().as_secs_f64();
        if t > 0.4 {
            let now = d.saturating_sub(p.1) as f64 / t;
            let v = if p.2 == 0. {
                now
            } else {
                p.2 * 0.7 + now * 0.3
            };
            *p = (Instant::now(), d, v);
        }
        p.2
    }

    pub fn reply(&self, a: Answer, all: bool) {
        *self.ask.lock().unwrap() = None;
        *self.answer.lock().unwrap() = Some((a, all));
        self.wake.notify_all();
    }

    pub fn stop(&self) {
        self.cancel.store(true, Relaxed);
        self.paused.store(false, Relaxed);
        self.reply(Answer::Stop, false);
    }

    fn err(&self, p: &Path, e: impl std::fmt::Display) {
        let mut v = self.errors.lock().unwrap();
        if v.len() < 200 {
            v.push(format!(
                "{}: {}",
                p.file_name().unwrap_or(p.as_os_str()).to_string_lossy(),
                short(&e.to_string())
            ))
        }
    }

    fn step(&self, s: Step) {
        self.steps.lock().unwrap().push(s)
    }

    fn check(&self) -> Go {
        while self.paused.load(Relaxed) && !self.cancel.load(Relaxed) {
            std::thread::sleep(Duration::from_millis(50))
        }
        if self.cancel.load(Relaxed) {
            Err(Stop)
        } else {
            Ok(())
        }
    }

    fn now(&self, p: &Path) {
        *self.current.lock().unwrap() = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
    }

    fn question(&self, from: &Path, to: &Path, dirs: bool) -> Go<Answer> {
        {
            let a = self.all.lock().unwrap();
            if let Some(a) = if dirs { a.1 } else { a.0 } {
                return Ok(a);
            }
        }
        *self.answer.lock().unwrap() = None;
        *self.ask.lock().unwrap() = Some(Conflict {
            from: from.into(),
            to: to.into(),
            dirs,
        });
        engine().tell(Event::Changed);
        let mut a = self.answer.lock().unwrap();
        while a.is_none() {
            a = self.wake.wait(a).unwrap()
        }
        let (x, every) = a.take().unwrap();
        if x == Answer::Stop {
            self.cancel.store(true, Relaxed);
            return Err(Stop);
        }
        if every {
            let mut k = self.all.lock().unwrap();
            if dirs {
                k.1 = Some(x)
            }
            // "merge" says nothing about files, the rest holds for both
            if !dirs {
                k.0 = Some(x)
            }
        }
        Ok(x)
    }

    fn count(&self, src: &[PathBuf]) -> Go {
        for s in src {
            let (b0, f0) = (self.total.load(Relaxed), self.files.load(Relaxed));
            let (b, f, d) = weigh(s, &self.cancel, &mut |b, f, d| {
                self.total.store(b0 + b, Relaxed);
                self.files.store(f0 + f + d, Relaxed);
            });
            // an empty file is work too
            self.total.store(b0 + b + f + d, Relaxed);
            self.files.store(f0 + f + d, Relaxed);
        }
        self.counting.store(false, Relaxed);
        self.check()
    }

    fn plain(&self, n: usize) {
        self.total.store(n as u64, Relaxed);
        self.files.store(n as u64, Relaxed);
        self.counting.store(false, Relaxed);
    }

    fn tick(&self) {
        self.files_done.fetch_add(1, Relaxed);
        self.done.fetch_add(1, Relaxed);
    }

    fn go(&self) -> Go {
        match &self.task {
            Task::Copy { src, to } => {
                self.count(src)?;
                for s in src {
                    self.put(s, &to.join(s.file_name().unwrap_or_default()), false)?
                }
                self.flush(to);
            }
            Task::Move { src, to } => {
                let d = dev(to);
                if src.iter().all(|s| dev(s) == d) {
                    self.plain(src.len())
                } else {
                    self.count(src)?
                }
                for s in src {
                    self.put(s, &to.join(s.file_name().unwrap_or_default()), true)?
                }
                if src.iter().any(|s| dev(s) != d) {
                    self.flush(to)
                }
            }
            Task::Link { src, to } => {
                self.plain(src.len());
                for s in src {
                    self.check()?;
                    let d = free(&to.join(s.file_name().unwrap_or_default()));
                    match std::os::unix::fs::symlink(s, &d) {
                        Ok(()) => self.step(Step::Made(d)),
                        Err(e) => self.err(s, e),
                    }
                    self.tick();
                }
            }
            Task::Trash { src } => {
                self.plain(src.len());
                for s in src {
                    self.check()?;
                    self.now(s);
                    match trash(s) {
                        Ok(f) => self.step(Step::Trashed {
                            file: f,
                            was: s.clone(),
                        }),
                        Err(e) => self.err(s, e),
                    }
                    self.tick();
                }
            }
            Task::Delete { src } => {
                self.count(src)?;
                for s in src {
                    self.delete(s)?;
                    if let Some(i) = info_of(s) {
                        fs::remove_file(i).ok();
                    }
                }
            }
            Task::Restore { items } => {
                self.plain(items.len());
                for (f, was) in items {
                    self.restore(f, was)?
                }
            }
            Task::EmptyTrash => {
                let all: Vec<PathBuf> = trash_dirs()
                    .iter()
                    .filter_map(|d| fs::read_dir(d.join("files")).ok())
                    .flat_map(|r| r.flatten().map(|e| e.path()))
                    .collect();
                self.count(&all)?;
                for p in &all {
                    self.delete(p)?;
                    if let Some(i) = info_of(p) {
                        fs::remove_file(i).ok();
                    }
                }
                // notes without a file
                for d in trash_dirs() {
                    for e in fs::read_dir(d.join("info")).into_iter().flatten().flatten() {
                        let n = e.file_name().to_string_lossy().into_owned();
                        let Some(b) = n.strip_suffix(".trashinfo") else {
                            continue;
                        };
                        if fs::symlink_metadata(d.join("files").join(b)).is_err() {
                            fs::remove_file(e.path()).ok();
                        }
                    }
                }
            }
            Task::Rename { pairs } => self.rename(pairs)?,
            Task::Folder { path } => {
                self.plain(1);
                match fs::create_dir(path) {
                    Ok(()) => self.step(Step::Made(path.clone())),
                    Err(e) => self.err(path, e),
                }
            }
            Task::File { path, from } => {
                self.plain(1);
                let r = match from {
                    Some(t) if fs::symlink_metadata(path).is_err() => fs::copy(t, path).map(|_| ()),
                    _ => fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(path)
                        .map(|_| ()),
                };
                match r {
                    Ok(()) => self.step(Step::Made(path.clone())),
                    Err(e) => self.err(path, e),
                }
            }
            Task::Mode { items } => {
                self.plain(items.len());
                for (p, m) in items {
                    self.check()?;
                    let old = fs::symlink_metadata(p).map(|m| m.mode() & 0o7777);
                    match (old, fs::set_permissions(p, fs::Permissions::from_mode(*m))) {
                        (Ok(o), Ok(())) => self.step(Step::Mode(p.clone(), o)),
                        (_, Err(e)) | (Err(e), _) => self.err(p, e),
                    }
                    self.tick();
                }
            }
            Task::Extract { src, to, password } => {
                self.plain(1000 * src.len());
                for (i, a) in src.iter().enumerate() {
                    self.now(a);
                    self.done.store(1000 * i as u64, Relaxed);
                    self.extract(a, None, "", to, password.as_deref(), i as u64)?;
                }
            }
            Task::Pull {
                archive,
                members,
                strip,
                to,
                password,
            } => {
                self.plain(1000);
                self.now(archive);
                self.extract(archive, Some(members), strip, to, password.as_deref(), 0)?;
            }
            Task::Compress { src, out, password } => {
                self.compress(src, out, password.as_deref())?
            }
        }
        Ok(())
    }

    fn rename(&self, pairs: &[(PathBuf, PathBuf)]) -> Go {
        self.plain(pairs.len());
        let from: HashSet<&PathBuf> = pairs.iter().map(|p| &p.0).collect();
        // names that go round in a circle take a second step
        let mut late = vec![];
        for (a, b) in pairs {
            self.check()?;
            if a == b {
                self.tick();
                continue;
            }
            let clash = from.contains(b) && fs::symlink_metadata(b).is_ok();
            let to = if clash {
                free(&a.with_file_name(format!(".rename-{}-{}", std::process::id(), late.len())))
            } else {
                b.clone()
            };
            match rename_new(a, &to) {
                Ok(()) if clash => late.push((to, a.clone(), b.clone())),
                Ok(()) => {
                    self.step(Step::Moved {
                        now: to,
                        was: a.clone(),
                    });
                    self.tick()
                }
                // the same name with other letters on a disk that does not tell them apart
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && same(a, &to) => {
                    match fs::rename(a, &to) {
                        Ok(()) => {
                            self.step(Step::Moved {
                                now: to,
                                was: a.clone(),
                            });
                            self.tick()
                        }
                        Err(e) => self.err(a, e),
                    }
                }
                Err(e) => self.err(
                    a,
                    if e.kind() == io::ErrorKind::AlreadyExists {
                        "this name is taken".to_string()
                    } else {
                        e.to_string()
                    },
                ),
            }
        }
        for (tmp, was, to) in late {
            match rename_new(&tmp, &to) {
                Ok(()) => self.step(Step::Moved { now: to, was }),
                Err(e) => {
                    self.err(&was, e);
                    fs::rename(&tmp, &was).ok();
                }
            }
            self.tick();
        }
        Ok(())
    }

    fn undo(&self, steps: Vec<Step>) -> Go {
        if matches!(self.task, Task::Rename { .. }) {
            let back: Vec<_> = steps
                .into_iter()
                .rev()
                .filter_map(|s| {
                    if let Step::Moved { now, was } = s {
                        Some((now, was))
                    } else {
                        None
                    }
                })
                .collect();
            return self.rename(&back);
        }
        self.plain(steps.len());
        // made things can be large, still they only go to the trash
        for s in steps.into_iter().rev() {
            self.check()?;
            match s {
                Step::Moved { now, was } => {
                    if let Some(p) = was.parent() {
                        fs::create_dir_all(p).ok();
                    }
                    self.put(&now, &was, true)?;
                }
                Step::Made(p) => {
                    if let Err(e) = trash(&p) {
                        self.err(&p, e)
                    }
                    self.tick()
                }
                Step::Trashed { file, was } => self.restore(&file, &was)?,
                Step::Mode(p, m) => {
                    if let Err(e) = fs::set_permissions(&p, fs::Permissions::from_mode(m)) {
                        self.err(&p, e)
                    }
                    self.tick()
                }
            }
        }
        Ok(())
    }

    fn restore(&self, f: &Path, was: &Path) -> Go {
        self.now(was);
        if let Some(p) = was.parent() {
            fs::create_dir_all(p).ok();
        }
        let info = info_of(f);
        self.put(f, was, true)?;
        if fs::symlink_metadata(f).is_err()
            && let Some(i) = info
        {
            fs::remove_file(i).ok();
        }
        Ok(())
    }

    /// one item to its new place, with everything in it
    fn put(&self, src: &Path, dst: &Path, mv: bool) -> Go {
        self.check()?;
        self.now(src);
        let m = match fs::symlink_metadata(src) {
            Ok(m) => m,
            Err(e) => {
                self.err(src, e);
                self.tick();
                return Ok(());
            }
        };
        if m.is_dir() && dst.starts_with(src) && dst != src {
            self.err(src, "a folder can't go into itself");
            return Ok(());
        }
        let mut dst = dst.to_path_buf();
        if let Ok(d) = fs::symlink_metadata(&dst) {
            if (d.dev(), d.ino()) == (m.dev(), m.ino()) {
                if mv {
                    self.tick();
                    return Ok(());
                }
                dst = free(&dst);
            } else {
                let dirs = m.is_dir() && d.is_dir();
                let mut a = self.question(src, &dst, dirs)?;
                if a == Answer::Newer {
                    a = if m.mtime() > d.mtime() {
                        Answer::Replace
                    } else {
                        Answer::Skip
                    }
                }
                match a {
                    Answer::Skip | Answer::Stop | Answer::Newer => {
                        self.skip(src, &m);
                        return Ok(());
                    }
                    Answer::Both => dst = free(&dst),
                    Answer::Merge if dirs => {
                        let kids: Vec<PathBuf> = fs::read_dir(src)
                            .map(|r| r.flatten().map(|e| e.path()).collect())
                            .unwrap_or_default();
                        for k in kids {
                            self.put(&k, &dst.join(k.file_name().unwrap()), mv)?
                        }
                        if mv {
                            fs::remove_dir(src).ok();
                        }
                        self.tick();
                        return Ok(());
                    }
                    Answer::Replace | Answer::Merge => match trash(&dst) {
                        Ok(f) => self.step(Step::Trashed {
                            file: f,
                            was: dst.clone(),
                        }),
                        Err(e) => {
                            self.err(&dst, e);
                            return Ok(());
                        }
                    },
                }
            }
        }
        if mv {
            match rename_new(src, &dst) {
                Ok(()) => {
                    self.step(Step::Moved {
                        now: dst,
                        was: src.into(),
                    });
                    self.skip_whole(src, &m);
                    return Ok(());
                }
                Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {}
                Err(e) => {
                    self.err(src, e);
                    self.tick();
                    return Ok(());
                }
            }
        }
        let bad = self.errors.lock().unwrap().len();
        let r = self.copy(src, &dst, &m);
        let whole = r.is_ok() && self.errors.lock().unwrap().len() == bad;
        if r.is_err() {
            // half a copy is worse than none
            wipe(&dst);
            return r;
        }
        if fs::symlink_metadata(&dst).is_ok() {
            if mv && whole {
                if let Err(e) = remove_all(src) {
                    self.err(src, e)
                }
                self.step(Step::Moved {
                    now: dst,
                    was: src.into(),
                });
            } else {
                self.step(Step::Made(dst));
            }
        }
        Ok(())
    }

    fn skip(&self, src: &Path, m: &fs::Metadata) {
        self.skip_whole(src, m)
    }

    fn skip_whole(&self, src: &Path, m: &fs::Metadata) {
        if self.total.load(Relaxed) <= self.files.load(Relaxed) {
            self.tick();
            return;
        }
        let (b, f, d) = if m.is_dir() {
            weigh(src, &self.cancel, &mut |_, _, _| {})
        } else {
            (m.len(), 1, 0)
        };
        self.done.fetch_add(b + f + d, Relaxed);
        self.files_done.fetch_add(f + d, Relaxed);
    }

    fn copy(&self, src: &Path, dst: &Path, m: &fs::Metadata) -> Go {
        self.check()?;
        let t = m.file_type();
        if t.is_dir() {
            if let Err(e) = fs::DirBuilder::new().mode(0o700).create(dst) {
                self.err(src, e);
                return Ok(());
            }
            match fs::read_dir(src) {
                Ok(r) => {
                    for e in r.flatten() {
                        let p = e.path();
                        match fs::symlink_metadata(&p) {
                            Ok(m) => self.copy(&p, &dst.join(e.file_name()), &m)?,
                            Err(e) => self.err(&p, e),
                        }
                    }
                }
                Err(e) => self.err(src, e),
            }
            self.dress(src, dst, m);
            self.tick();
        } else if t.is_symlink() {
            let r = fs::read_link(src).and_then(|l| std::os::unix::fs::symlink(l, dst));
            if let Err(e) = r {
                self.err(src, e)
            }
            self.tick();
        } else if t.is_file() {
            self.now(src);
            let part = part_name(dst);
            match self.stream(src, &part, m) {
                Ok(true) => {
                    self.dress(src, &part, m);
                    if let Err(e) = rename_new(&part, dst) {
                        fs::remove_file(&part).ok();
                        self.err(src, e)
                    }
                }
                Ok(false) => {
                    fs::remove_file(&part).ok();
                    return Err(Stop);
                }
                Err(e) => {
                    fs::remove_file(&part).ok();
                    self.err(src, e)
                }
            }
            self.tick();
        } else {
            let r = CString::new(dst.as_os_str().as_bytes())
                .map_err(io::Error::from)
                .and_then(|c| {
                    // SAFETY: a valid C string
                    if unsafe { libc::mknod(c.as_ptr(), m.mode(), m.rdev()) } == 0 {
                        Ok(())
                    } else {
                        Err(io::Error::last_os_error())
                    }
                });
            if let Err(e) = r {
                self.err(src, e)
            }
            self.tick();
        }
        Ok(())
    }

    /// false: stopped on the way
    fn stream(&self, src: &Path, dst: &Path, m: &fs::Metadata) -> io::Result<bool> {
        let mut a = fs::File::open(src)?;
        let mut b = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(dst)?;
        const FICLONE: libc::c_ulong = 0x4004_9409;
        // SAFETY: both descriptors are open
        if m.len() > 0 && unsafe { libc::ioctl(b.as_raw_fd(), FICLONE as _, a.as_raw_fd()) } == 0 {
            self.done.fetch_add(m.len(), Relaxed);
            return Ok(true);
        }
        let mut kernel = m.len() > 0;
        let mut buf = vec![];
        loop {
            if self.check().is_err() {
                return Ok(false);
            }
            if kernel {
                // SAFETY: both descriptors are open, offsets are those of the files
                let n = unsafe {
                    libc::copy_file_range(
                        a.as_raw_fd(),
                        std::ptr::null_mut(),
                        b.as_raw_fd(),
                        std::ptr::null_mut(),
                        8 << 20,
                        0,
                    )
                };
                if n > 0 {
                    self.done.fetch_add(n as u64, Relaxed);
                    continue;
                }
                if n == 0 {
                    return Ok(true);
                }
                let e = io::Error::last_os_error();
                match e.raw_os_error() {
                    Some(
                        libc::EXDEV
                        | libc::EINVAL
                        | libc::ENOSYS
                        | libc::EOPNOTSUPP
                        | libc::EBADF
                        | libc::EPERM,
                    ) => {
                        kernel = false;
                        continue;
                    }
                    Some(libc::EINTR) => continue,
                    _ => return Err(e),
                }
            }
            if buf.is_empty() {
                buf = vec![0u8; 1 << 20]
            }
            let n = a.read(&mut buf)?;
            if n == 0 {
                return Ok(true);
            }
            b.write_all(&buf[..n])?;
            self.done.fetch_add(n as u64, Relaxed);
        }
    }

    /// permissions, tags and times as they were
    fn dress(&self, src: &Path, dst: &Path, m: &fs::Metadata) {
        for n in xattr::list(src).into_iter().flatten() {
            if n.as_bytes().starts_with(b"user.")
                && let Ok(Some(v)) = xattr::get(src, &n)
            {
                xattr::set(dst, &n, &v).ok();
            }
        }
        fs::set_permissions(dst, fs::Permissions::from_mode(m.mode() & 0o7777)).ok();
        let t = fs::FileTimes::new().set_modified(
            m.modified()
                .unwrap_or_else(|_| std::time::SystemTime::now()),
        );
        if let Ok(f) = fs::File::open(dst) {
            f.set_times(t).ok();
        }
    }

    /// a stick that is pulled out after "done" must hold everything
    fn flush(&self, to: &Path) {
        let Ok(m) = fs::symlink_metadata(to) else {
            return;
        };
        if !removable(m.dev()) {
            return;
        }
        *self.current.lock().unwrap() = "writing the rest to the disk".into();
        self.counting.store(true, Relaxed);
        if let Ok(f) = fs::File::open(to) {
            // SAFETY: the descriptor is open
            unsafe { libc::syncfs(f.as_raw_fd()) };
        }
    }

    fn delete(&self, p: &Path) -> Go {
        self.check()?;
        let Ok(m) = fs::symlink_metadata(p) else {
            return Ok(());
        };
        if m.is_dir() {
            self.now(p);
            let list = fs::read_dir(p).or_else(|e| {
                if e.kind() == io::ErrorKind::PermissionDenied {
                    fs::set_permissions(p, fs::Permissions::from_mode(0o700)).ok();
                    fs::read_dir(p)
                } else {
                    Err(e)
                }
            });
            match list {
                Ok(r) => {
                    for e in r.flatten().collect::<Vec<_>>() {
                        self.delete(&e.path())?
                    }
                }
                Err(e) => {
                    self.err(p, e);
                    return Ok(());
                }
            }
            if let Err(e) = fs::remove_dir(p) {
                self.err(p, e)
            }
        } else {
            let r = fs::remove_file(p).or_else(|e| {
                if e.kind() == io::ErrorKind::PermissionDenied
                    && let Some(d) = p.parent()
                {
                    fs::set_permissions(d, fs::Permissions::from_mode(0o700))?;
                    fs::remove_file(p)
                } else {
                    Err(e)
                }
            });
            if let Err(e) = r {
                self.err(p, e)
            }
            self.done.fetch_add(m.len(), Relaxed);
        }
        self.tick();
        Ok(())
    }

    fn extract(
        &self,
        a: &Path,
        members: Option<&[String]>,
        strip: &str,
        to: &Path,
        pw: Option<&str>,
        nth: u64,
    ) -> Go {
        let tmp = to.join(format!(".extract-{}-{}", std::process::id(), self.id));
        if let Err(e) = fs::create_dir_all(&tmp) {
            self.err(a, e);
            return Ok(());
        }
        let base = 1000 * nth;
        let r = if tarred(a) {
            self.untar(a, members, &tmp, base)
        } else {
            self.seven_x(a, members, &tmp, pw, base)
        };
        let good = matches!(r, Ok(true));
        if good {
            let root = if strip.is_empty() {
                tmp.clone()
            } else {
                tmp.join(strip)
            };
            let kids: Vec<PathBuf> = fs::read_dir(&root)
                .map(|r| r.flatten().map(|e| e.path()).collect())
                .unwrap_or_default();
            // one thing inside comes out as it is, several get a folder of their own
            let single = kids.len() == 1 || members.is_some();
            let out = if single {
                to.to_path_buf()
            } else {
                let name = a
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                free(&to.join(split_name(&name).0))
            };
            if !single && let Err(e) = rename_new(&root, &out) {
                self.err(a, e)
            }
            if single {
                for k in kids {
                    let d = free(&out.join(k.file_name().unwrap()));
                    match rename_new(&k, &d) {
                        Ok(()) => self.step(Step::Made(d)),
                        Err(e) => self.err(&k, e),
                    }
                }
            } else {
                fs::set_permissions(&out, fs::Permissions::from_mode(0o755)).ok();
                self.step(Step::Made(out));
            }
        }
        wipe(&tmp);
        r.map(|_| ())
    }

    fn untar(&self, a: &Path, members: Option<&[String]>, to: &Path, base: u64) -> Go<bool> {
        let len = fs::metadata(a).map(|m| m.len()).unwrap_or(1).max(1);
        let mut f = match fs::File::open(a) {
            Ok(f) => f,
            Err(e) => {
                self.err(a, e);
                return Ok(false);
            }
        };
        let mut c = Command::new("bsdtar");
        c.arg("-xf").arg("-").arg("-C").arg(to);
        if let Some(m) = members {
            c.arg("--").args(m.iter().map(|m| escape(m)));
        }
        let mut p = match c
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
        {
            Ok(p) => p,
            Err(e) => {
                self.err(a, e);
                return Ok(false);
            }
        };
        let mut to = p.stdin.take().unwrap();
        let mut e = p.stderr.take().unwrap();
        let words = std::thread::spawn(move || {
            let mut s = String::new();
            e.read_to_string(&mut s).ok();
            s
        });
        let (mut buf, mut n) = (vec![0u8; 1 << 18], 0u64);
        loop {
            if self.check().is_err() {
                p.kill().ok();
                p.wait().ok();
                return Err(Stop);
            }
            let k = f.read(&mut buf).unwrap_or(0);
            // it may have all it wants before the end
            if k == 0 || to.write_all(&buf[..k]).is_err() {
                break;
            }
            n += k as u64;
            self.done.store(base + n * 1000 / len, Relaxed);
        }
        drop(to);
        let ok = p.wait().is_ok_and(|s| s.success());
        if !ok {
            self.err(
                a,
                last_line(&words.join().unwrap_or_default(), "the archive is damaged"),
            )
        }
        Ok(ok)
    }

    fn seven_x(
        &self,
        a: &Path,
        members: Option<&[String]>,
        to: &Path,
        pw: Option<&str>,
        base: u64,
    ) -> Go<bool> {
        let mut c = Command::new("7z");
        c.args(["x", "-y", "-bsp1", "-bso0", "-spd"])
            .arg(format!("-o{}", to.display()))
            .arg("--")
            .arg(a);
        if let Some(m) = members {
            c.args(m);
        }
        let (ok, text) = self.seven(c, pw, base)?;
        if !ok {
            let low = text.to_lowercase();
            if low.contains("password") || low.contains("encrypted") {
                self.needs_password.store(true, Relaxed);
                self.err(
                    a,
                    if pw.is_some() {
                        "the password does not fit"
                    } else {
                        "it needs a password"
                    },
                );
            } else {
                self.err(a, last_line(&text, "the archive is damaged"))
            }
        }
        Ok(ok)
    }

    /// 7z with its percents; the password goes through stdin, never through the arguments
    fn seven(&self, mut c: Command, pw: Option<&str>, base: u64) -> Go<(bool, String)> {
        use std::os::unix::process::CommandExt;
        // without a terminal of ours it asks on stdin
        // SAFETY: only setsid runs between fork and exec
        unsafe {
            c.pre_exec(|| {
                libc::setsid();
                Ok(())
            })
        };
        let mut p = match c
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
        {
            Ok(p) => p,
            Err(e) => return Ok((false, format!("7z: {e}"))),
        };
        if let Some(mut i) = p.stdin.take() {
            let w = pw.unwrap_or("");
            write!(i, "{w}\n{w}\n").ok();
        }
        let (mut o, mut e) = (p.stdout.take().unwrap(), p.stderr.take().unwrap());
        let words = std::thread::spawn(move || {
            let mut s = vec![];
            e.read_to_end(&mut s).ok();
            String::from_utf8_lossy(&s).into_owned()
        });
        let pid = p.id() as i32;
        let part = Arc::new(AtomicU64::new(0));
        let reader = {
            let part = part.clone();
            std::thread::spawn(move || {
                let (mut buf, mut all) = ([0u8; 4096], String::new());
                while let Ok(n) = o.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    let t = String::from_utf8_lossy(&buf[..n]);
                    if let Some(i) = t.rfind('%') {
                        let d: String = t[..i]
                            .chars()
                            .rev()
                            .take_while(|c| c.is_ascii_digit())
                            .collect();
                        if let Ok(v) = d.chars().rev().collect::<String>().parse::<u64>() {
                            part.store(v, Relaxed)
                        }
                    }
                    if all.len() < 20000 {
                        all.push_str(&t)
                    }
                }
                all
            })
        };
        let mut held = false;
        let ok = loop {
            if self.cancel.load(Relaxed) {
                // SAFETY: a signal to our own child, which has not been waited for yet
                unsafe {
                    libc::kill(pid, libc::SIGCONT);
                    libc::kill(pid, libc::SIGKILL)
                };
                p.wait().ok();
                return Err(Stop);
            }
            let hold = self.paused.load(Relaxed);
            if hold != held {
                // SAFETY: as above
                unsafe { libc::kill(pid, if hold { libc::SIGSTOP } else { libc::SIGCONT }) };
                held = hold;
            }
            self.done.store(base + part.load(Relaxed) * 10, Relaxed);
            match p.try_wait() {
                Ok(Some(s)) => break s.success(),
                Ok(None) => std::thread::sleep(Duration::from_millis(40)),
                Err(_) => break false,
            }
        };
        let text = format!(
            "{}\n{}",
            reader.join().unwrap_or_default(),
            words.join().unwrap_or_default()
        );
        Ok((ok, text))
    }

    fn compress(&self, src: &[PathBuf], out: &Path, pw: Option<&str>) -> Go {
        let dir = src[0].parent().unwrap_or(Path::new("/"));
        let list: Vec<PathBuf> = src
            .iter()
            .map(|s| Path::new(".").join(s.strip_prefix(dir).unwrap_or(s)))
            .collect();
        let out = free(out);
        let name = out
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
        // the ending has to stay, both programs look at it
        let tmp = out.with_file_name(format!(
            ".making-{}-{}",
            self.id,
            out.file_name().unwrap_or_default().to_string_lossy()
        ));
        if name.ends_with(".zip") && pw.is_some_and(|p| !p.is_ascii()) {
            self.err(
                &out,
                "a zip takes only latin letters in a password, 7z takes any",
            );
            return Ok(());
        }
        let r = if name.contains(".tar") {
            self.count(src)?;
            let packed = if name.ends_with(".gz") {
                "--gzip"
            } else if name.ends_with(".xz") {
                "--xz"
            } else if name.ends_with(".zst") {
                "--zstd"
            } else {
                "--no-xattrs"
            };
            let mut c = Command::new("bsdtar");
            c.current_dir(dir).args(["-c", packed]);
            if packed == "--zstd" {
                c.args(["--options", "zstd:threads=0"]);
            }
            if packed == "--xz" {
                c.args(["--options", "xz:threads=0"]);
            }
            // its own count of what has been read, on a signal, is not steady: the names it prints are
            c.arg("-vf")
                .arg(&tmp)
                .arg("--")
                .args(&list)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::piped());
            match c.spawn() {
                Err(e) => {
                    self.err(&out, e);
                    Ok(false)
                }
                Ok(mut p) => {
                    let e = p.stderr.take().unwrap();
                    let pid = p.id() as i32;
                    let mut last = String::new();
                    let mut held = false;
                    use std::io::BufRead;
                    let (tx, rx) = std::sync::mpsc::channel();
                    std::thread::spawn(move || {
                        for l in io::BufReader::new(e).split(b'\n').map_while(Result::ok) {
                            if tx.send(String::from_utf8_lossy(&l).into_owned()).is_err() {
                                break;
                            }
                        }
                    });
                    loop {
                        if self.cancel.load(Relaxed) {
                            // SAFETY: a signal to our own child
                            unsafe {
                                libc::kill(pid, libc::SIGCONT);
                                libc::kill(pid, libc::SIGKILL)
                            };
                            p.wait().ok();
                            break Err(Stop);
                        }
                        let hold = self.paused.load(Relaxed);
                        if hold != held {
                            // SAFETY: as above
                            unsafe {
                                libc::kill(pid, if hold { libc::SIGSTOP } else { libc::SIGCONT })
                            };
                            held = hold;
                        }
                        match rx.recv_timeout(Duration::from_millis(60)) {
                            Ok(l) => {
                                if let Some(f) = l.strip_prefix("a ") {
                                    let f = dir.join(f.trim_start_matches("./"));
                                    self.now(&f);
                                    let n = fs::symlink_metadata(&f)
                                        .map(|m| if m.is_file() { m.len() } else { 0 })
                                        .unwrap_or(0);
                                    self.done.fetch_add(n + 1, Relaxed);
                                    self.files_done.fetch_add(1, Relaxed);
                                } else if !l.trim().is_empty() {
                                    last = l
                                }
                            }
                            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                            Err(_) => {
                                let ok = p.wait().is_ok_and(|s| s.success());
                                if !ok {
                                    self.err(&out, last_line(&last, "it did not work"))
                                }
                                break Ok(ok);
                            }
                        }
                    }
                }
            }
        } else {
            self.plain(1000);
            let mut c = Command::new("7z");
            c.current_dir(dir)
                .args(["a", "-y", "-bsp1", "-bso0", "-spd"]);
            if name.ends_with(".zip") {
                c.arg("-tzip");
                if pw.is_some() {
                    c.arg("-mem=AES256");
                }
            } else {
                c.arg("-t7z");
                if pw.is_some() {
                    c.arg("-mhe=on");
                }
            }
            if pw.is_some() {
                c.arg("-p");
            }
            c.arg("--").arg(&tmp).args(
                list.iter()
                    .map(|l| l.strip_prefix(".").unwrap_or(l).to_path_buf()),
            );
            self.seven(c, pw, 0).map(|(ok, text)| {
                if !ok {
                    self.err(&out, last_line(&text, "it did not work"))
                }
                ok
            })
        };
        match r {
            Ok(true) => match rename_new(&tmp, &out) {
                Ok(()) => self.step(Step::Made(out)),
                Err(e) => self.err(&out, e),
            },
            Ok(false) => {
                fs::remove_file(&tmp).ok();
            }
            Err(s) => {
                fs::remove_file(&tmp).ok();
                return Err(s);
            }
        }
        Ok(())
    }
}

fn short(e: &str) -> String {
    let e = e.split(" (os error").next().unwrap_or(e).to_string();
    match e.as_str() {
        "Permission denied" => "no permission".into(),
        "File exists" => "this name is taken".into(),
        "No space left on device" => "no space left on the disk".into(),
        "Read-only file system" => "the disk is read only".into(),
        _ => e.to_lowercase(),
    }
}

fn last_line(t: &str, or: &str) -> String {
    t.lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.contains('%'))
        .unwrap_or(or)
        .to_string()
}

fn escape(m: &str) -> String {
    m.chars()
        .flat_map(|c| {
            if "*?[]\\".contains(c) {
                vec!['\\', c]
            } else {
                vec![c]
            }
        })
        .collect()
}

pub fn tarred(a: &Path) -> bool {
    let n = a
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    [
        ".tar", ".tar.gz", ".tgz", ".tar.xz", ".txz", ".tar.zst", ".tzst", ".tar.bz2", ".tbz",
        ".tbz2", ".tar.lz4", ".cpio", ".crate", ".gem",
    ]
    .iter()
    .any(|e| n.ends_with(e))
}

fn part_name(p: &Path) -> PathBuf {
    let n = p.file_name().unwrap_or_default().to_string_lossy();
    let cut: String = n.chars().take(60).collect();
    p.with_file_name(format!(".{cut}.{}.part", std::process::id()))
}

fn same(a: &Path, b: &Path) -> bool {
    matches!((fs::symlink_metadata(a), fs::symlink_metadata(b)), (Ok(x), Ok(y)) if x.dev() == y.dev() && x.ino() == y.ino())
}

/// a rename that never writes over something
fn remove_all(p: &Path) -> io::Result<()> {
    if fs::symlink_metadata(p)?.is_dir() {
        fs::remove_dir_all(p)
    } else {
        fs::remove_file(p)
    }
}

/// removes only what we made ourselves a moment ago
fn wipe(p: &Path) {
    remove_all(p).ok();
}

fn removable(dev: u64) -> bool {
    let (ma, mi) = (libc::major(dev), libc::minor(dev));
    let Ok(d) = fs::canonicalize(format!("/sys/dev/block/{ma}:{mi}")) else {
        return false;
    };
    let one = |d: &Path| fs::read_to_string(d.join("removable")).is_ok_and(|t| t.trim() == "1");
    d.to_string_lossy().contains("/usb") || one(&d) || d.parent().is_some_and(one)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// with a trash of its own, never the real one
    fn dir(n: &str) -> PathBuf {
        coral::testing::tree(&format!("jobs-{n}"))
    }
    fn run(t: Task, answer: Option<(Answer, bool)>) -> Arc<Job> {
        let j = engine().run(t);
        wait(&j, answer);
        j
    }
    fn wait(j: &Arc<Job>, answer: Option<(Answer, bool)>) {
        while !matches!(j.state(), State::Done | State::Failed | State::Stopped)
            || engine().jobs.lock().unwrap().iter().any(|k| k.id == j.id)
        {
            if j.ask.lock().unwrap().is_some() {
                let (a, b) = answer.expect("a question nobody expected");
                j.reply(a, b)
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    fn undo() {
        let e = engine();
        e.undo().unwrap();
        loop {
            let j = e.jobs.lock().unwrap().first().cloned();
            let Some(j) = j else { break };
            assert!(j.ask.lock().unwrap().is_none(), "a question on undo");
            std::thread::sleep(Duration::from_millis(2))
        }
    }
    fn w(p: &Path, t: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, t).unwrap()
    }
    fn r(p: &Path) -> String {
        fs::read_to_string(p).unwrap_or_else(|_| "-".into())
    }

    // one after another: the undo list is shared
    #[test]
    fn everything() {
        let d = dir("ops");
        // copy a tree with links, tags, modes
        w(&d.join("a/one.txt"), "one");
        w(&d.join("a/deep/two.txt"), "two");
        std::os::unix::fs::symlink("one.txt", d.join("a/link")).unwrap();
        fs::set_permissions(d.join("a/one.txt"), fs::Permissions::from_mode(0o750)).unwrap();
        crate::model::write_tags(&d.join("a/one.txt"), &["red".into()]).unwrap();
        fs::create_dir(d.join("b")).unwrap();
        let j = run(
            Task::Copy {
                src: vec![d.join("a")],
                to: d.join("b"),
            },
            None,
        );
        assert_eq!(j.state(), State::Done);
        assert_eq!(r(&d.join("b/a/deep/two.txt")), "two");
        assert_eq!(
            fs::read_link(d.join("b/a/link")).unwrap(),
            Path::new("one.txt")
        );
        assert_eq!(
            fs::metadata(d.join("b/a/one.txt")).unwrap().mode() & 0o777,
            0o750
        );
        assert_eq!(
            crate::model::Entry::read(&d.join("b/a/one.txt"))
                .unwrap()
                .tags,
            ["red"]
        );
        assert_eq!(
            fs::metadata(d.join("b/a/one.txt")).unwrap().mtime(),
            fs::metadata(d.join("a/one.txt")).unwrap().mtime()
        );
        undo();
        assert!(!d.join("b/a").exists());
        // the same folder: a second name
        run(
            Task::Copy {
                src: vec![d.join("a/one.txt")],
                to: d.join("a"),
            },
            None,
        );
        assert_eq!(r(&d.join("a/one (2).txt")), "one");
        undo();
        // merge, with a file on both sides
        w(&d.join("b/a/one.txt"), "old");
        w(&d.join("b/a/own.txt"), "own");
        let j = engine().run(Task::Copy {
            src: vec![d.join("a")],
            to: d.join("b"),
        });
        let mut asked = vec![];
        while engine().jobs.lock().unwrap().iter().any(|k| k.id == j.id) {
            let q = j.ask.lock().unwrap().clone();
            if let Some(q) = q {
                asked.push(q.dirs);
                j.reply(
                    if q.dirs {
                        Answer::Merge
                    } else {
                        Answer::Replace
                    },
                    false,
                )
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(asked, [true, false]);
        assert_eq!(
            (
                r(&d.join("b/a/one.txt")),
                r(&d.join("b/a/own.txt")),
                r(&d.join("b/a/deep/two.txt"))
            ),
            ("one".into(), "own".into(), "two".into())
        );
        undo();
        assert_eq!(
            (r(&d.join("b/a/one.txt")), r(&d.join("b/a/own.txt"))),
            ("old".into(), "own".into())
        );
        assert!(!d.join("b/a/deep").exists());
        // skip and keep both
        run(
            Task::Copy {
                src: vec![d.join("a/one.txt")],
                to: d.join("b/a"),
            },
            Some((Answer::Skip, true)),
        );
        assert_eq!(r(&d.join("b/a/one.txt")), "old");
        run(
            Task::Copy {
                src: vec![d.join("a/one.txt")],
                to: d.join("b/a"),
            },
            Some((Answer::Both, true)),
        );
        assert_eq!(r(&d.join("b/a/one (2).txt")), "one");
        // move and back
        run(
            Task::Move {
                src: vec![d.join("a/deep")],
                to: d.join("b"),
            },
            None,
        );
        assert_eq!(r(&d.join("b/deep/two.txt")), "two");
        assert!(!d.join("a/deep").exists());
        undo();
        assert_eq!(r(&d.join("a/deep/two.txt")), "two");
        // into itself
        let j = run(
            Task::Move {
                src: vec![d.join("a")],
                to: d.join("a/deep"),
            },
            None,
        );
        assert_eq!(j.state(), State::Failed);
        assert_eq!(r(&d.join("a/one.txt")), "one");
        let j = run(
            Task::Copy {
                src: vec![d.join("a")],
                to: d.join("a/deep"),
            },
            None,
        );
        assert_eq!(j.state(), State::Failed);
        // trash and back, with an odd name
        let odd = d.join("a/странный %20 #файл.txt");
        w(&odd, "x");
        run(
            Task::Trash {
                src: vec![odd.clone()],
            },
            None,
        );
        assert!(!odd.exists());
        let t = trashed();
        assert!(t.iter().any(|t| t.1 == odd), "{t:?}");
        undo();
        assert_eq!(r(&odd), "x");
        // names in a circle
        w(&d.join("c/1"), "1");
        w(&d.join("c/2"), "2");
        w(&d.join("c/3"), "3");
        run(
            Task::Rename {
                pairs: vec![
                    (d.join("c/1"), d.join("c/2")),
                    (d.join("c/2"), d.join("c/3")),
                    (d.join("c/3"), d.join("c/1")),
                ],
            },
            None,
        );
        assert_eq!(
            (r(&d.join("c/1")), r(&d.join("c/2")), r(&d.join("c/3"))),
            ("3".into(), "1".into(), "2".into())
        );
        undo();
        assert_eq!(
            (r(&d.join("c/1")), r(&d.join("c/2")), r(&d.join("c/3"))),
            ("1".into(), "2".into(), "3".into())
        );
        let j = run(
            Task::Rename {
                pairs: vec![(d.join("c/1"), d.join("c/2"))],
            },
            None,
        );
        assert_eq!(j.state(), State::Failed);
        assert_eq!(r(&d.join("c/2")), "2");
        // archives, with and without a password
        for e in ["zip", "7z", "tar.gz", "tar.zst", "tar.xz"] {
            let out = d.join(format!("pack.{e}"));
            let j = run(
                Task::Compress {
                    src: vec![d.join("a"), d.join("c")],
                    out: out.clone(),
                    password: None,
                },
                None,
            );
            assert_eq!(j.state(), State::Done, "{e} {:?}", j.errors.lock().unwrap());
            run(
                Task::Extract {
                    src: vec![out],
                    to: d.join("out"),
                    password: None,
                },
                None,
            );
            assert_eq!(r(&d.join("out/pack/a/deep/two.txt")), "two", "{e}");
            fs::remove_dir_all(d.join("out")).unwrap();
        }
        for (e, word) in [("zip", "key 1"), ("7z", "тайна 1")] {
            let out = d.join(format!("closed.{e}"));
            run(
                Task::Compress {
                    src: vec![d.join("c")],
                    out: out.clone(),
                    password: Some(word.into()),
                },
                None,
            );
            let j = run(
                Task::Extract {
                    src: vec![out.clone()],
                    to: d.join("out"),
                    password: Some("no".into()),
                },
                None,
            );
            assert!(
                j.needs_password.load(Relaxed),
                "{e} {:?}",
                j.errors.lock().unwrap()
            );
            assert!(!d.join("out/c").exists());
            let j = run(
                Task::Extract {
                    src: vec![out],
                    to: d.join("out"),
                    password: Some(word.into()),
                },
                None,
            );
            assert_eq!(j.state(), State::Done, "{e} {:?}", j.errors.lock().unwrap());
            assert_eq!(r(&d.join("out/c/1")), "1");
            fs::remove_dir_all(d.join("out")).unwrap();
        }
        // stop in the middle leaves nothing behind
        let f = fs::File::create(d.join("big")).unwrap();
        f.set_len(3 << 30).unwrap();
        let other = PathBuf::from("/dev/shm/files-test");
        fs::remove_dir_all(&other).ok();
        fs::create_dir_all(&other).unwrap();
        let j = engine().run(Task::Copy {
            src: vec![d.join("big")],
            to: other.clone(),
        });
        while j.done.load(Relaxed) < 1 << 20 {
            std::thread::yield_now()
        }
        j.paused.store(true, Relaxed);
        std::thread::sleep(Duration::from_millis(80));
        let (a, b) = (j.done.load(Relaxed), {
            std::thread::sleep(Duration::from_millis(80));
            j.done.load(Relaxed)
        });
        assert_eq!(a, b, "pause");
        j.stop();
        wait(&j, None);
        assert_eq!(j.state(), State::Stopped);
        assert_eq!(fs::read_dir(&other).unwrap().count(), 0);
        // a move to another disk and back
        run(
            Task::Move {
                src: vec![d.join("a")],
                to: other.clone(),
            },
            None,
        );
        assert_eq!(r(&other.join("a/deep/two.txt")), "two");
        assert!(!d.join("a").exists());
        undo();
        assert_eq!(r(&d.join("a/deep/two.txt")), "two");
        assert!(!other.join("a").exists());
        fs::remove_dir_all(&other).unwrap();
        // delete for good
        run(
            Task::Delete {
                src: vec![d.join("c")],
            },
            None,
        );
        assert!(!d.join("c").exists());
        fs::remove_dir_all(&d).unwrap();
    }
}
