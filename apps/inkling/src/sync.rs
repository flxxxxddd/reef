//! Notes on several machines, and their earlier versions: a git repository in the folder and any
//! server that git can talk to.
//!
//! The merge is made beside the folder, never in it, so no note ever has marks of a conflict in
//! it. Where two machines have changed the same lines, both versions stay as two notes.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// a few words for a person
#[derive(Debug, PartialEq)]
pub enum Trouble {
    Said(String),
    /// so many notes are gone at once that somebody should say it is meant
    Gone(usize),
}
impl From<String> for Trouble {
    fn from(s: String) -> Self {
        Trouble::Said(s)
    }
}
impl From<&str> for Trouble {
    fn from(s: &str) -> Self {
        Trouble::Said(s.into())
    }
}
impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Trouble::Said(s) => f.write_str(s),
            Trouble::Gone(n) => write!(f, "{n} files are gone from the folder at once"),
        }
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Done {
    /// files that went away, and that came
    pub sent: usize,
    pub got: usize,
    /// the second versions of notes that were changed on two machines
    pub twice: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub repo: bool,
    pub address: Option<String>,
    /// the last version that was kept, in seconds
    pub last: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Version {
    pub id: String,
    pub at: i64,
    /// how the file was called then
    pub path: String,
}

const BRANCH: &str = "inkling.branch";
/// what no other machine needs
const QUIET: &str = "\
# written by inkling
.*.new
.trash/
.stfolder
.stversions/
.stignore
.obsidian/workspace*
.DS_Store
";

pub fn host() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|s| s.trim().to_string())
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "a machine".into())
}

/// git without anything that asks, waits for a person or runs programs of the repository
pub fn command(dir: Option<&Path>) -> Command {
    let mut c = Command::new("git");
    for k in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_NAMESPACE",
        "GIT_COMMON_DIR",
        "GIT_PREFIX",
    ] {
        c.env_remove(k);
    }
    if let Some(d) = dir {
        c.arg("-C").arg(d);
    }
    for o in [
        "core.hooksPath=/dev/null",
        "core.fsmonitor=false",
        "core.quotePath=false",
        "core.autocrlf=false",
        // a link from another machine must not lead out of the folder
        "core.symlinks=false",
        "commit.gpgSign=false",
        "merge.directoryRenames=false",
        "gc.autoDetach=true",
        "advice.addEmbeddedRepo=false",
        // a server that says nothing for half a minute is not there
        "http.lowSpeedLimit=1",
        "http.lowSpeedTime=30",
    ] {
        c.args(["-c", o]);
    }
    c.env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "true")
        .env("LC_ALL", "C.UTF-8")
        .stdin(Stdio::null());
    if std::env::var_os("GIT_SSH_COMMAND").is_none() {
        c.env(
            "GIT_SSH_COMMAND",
            "ssh -o BatchMode=yes -o ConnectTimeout=15 -o ServerAliveInterval=15",
        );
    }
    c
}

pub fn run(mut c: Command) -> Result<String, String> {
    let o = c.output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "git is not installed".into()
        } else {
            format!("git: {e}")
        }
    })?;
    if o.status.success() {
        return Ok(String::from_utf8_lossy(&o.stdout).into_owned());
    }
    let e = String::from_utf8_lossy(&o.stderr).into_owned();
    Err(words(&e))
}

/// what git has against it, in one line
fn words(e: &str) -> String {
    let low = e.to_lowercase();
    for (sign, say) in [
        (
            "host key verification failed",
            "ssh does not know this server yet: connect to it once in a terminal",
        ),
        (
            "permission denied",
            "the server did not let this machine in: check the ssh key",
        ),
        (
            "could not read username",
            "the server wants a name and a password: save them with a git credential helper, or use ssh",
        ),
        (
            "authentication failed",
            "the server did not take the name or the password",
        ),
        ("could not resolve host", "the server can't be found now"),
        (
            "unknown option `write-tree",
            "this needs git 2.40 or a newer one",
        ),
        (
            "unknown option `allow-unrelated",
            "this needs git 2.40 or a newer one",
        ),
    ] {
        if low.contains(sign) {
            return say.into();
        }
    }
    let v: Vec<&str> = e.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    v.iter()
        .find(|l| l.starts_with("fatal:") || l.starts_with("error:"))
        .or(v.last())
        .map_or("git did not say why".into(), |l| {
            l.trim_start_matches("fatal: ")
                .trim_start_matches("error: ")
                .to_string()
        })
}

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut c = command(Some(dir));
    c.args(args);
    run(c)
}
fn line(dir: &Path, args: &[&str]) -> Option<String> {
    git(dir, args)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// an address as it may be shown: without a password
pub fn shown(a: &str) -> String {
    if let Some((s, r)) = a.split_once("://")
        && let Some((who, host)) = r.split_once('@')
        && !who.contains('/')
        && let Some((name, _)) = who.split_once(':')
    {
        return format!("{s}://{name}@{host}");
    }
    a.into()
}

/// an address that is one, and not an option for git
pub fn address(a: &str) -> Result<String, String> {
    let a = a.trim();
    if a.is_empty() || a.starts_with('-') || a.chars().any(|c| c.is_control()) || a.contains("::") {
        return Err("this is no address of a repository".into());
    }
    if let Some(r) = a.strip_prefix("~/") {
        return Ok(coral::model::home().join(r).to_string_lossy().into_owned());
    }
    Ok(a.into())
}

/// the folder is a repository itself, not a part of a bigger one
fn whole(dir: &Path) -> Result<bool, String> {
    if !dir.is_dir() {
        return Err("the folder is not there".into());
    }
    let Some(top) = line(dir, &["rev-parse", "--show-toplevel"]) else {
        return Ok(false);
    };
    let same = |a: &Path, b: &Path| {
        std::fs::canonicalize(a)
            .ok()
            .zip(std::fs::canonicalize(b).ok())
            .is_some_and(|(a, b)| a == b)
    };
    if same(Path::new(&top), dir) {
        return Ok(true);
    }
    Err(format!(
        "the folder is a part of another repository, {top}: it is left alone"
    ))
}

pub fn state(dir: &Path) -> State {
    if !whole(dir).unwrap_or(false) {
        return State::default();
    }
    State {
        repo: true,
        address: line(dir, &["config", "remote.origin.url"]),
        last: line(dir, &["log", "-1", "--format=%ct"]).and_then(|s| s.parse().ok()),
    }
}

/// begins to keep versions here, and with an address to share them
pub fn begin(dir: &Path, to: Option<&str>) -> Result<(), Trouble> {
    let to = to.map(address).transpose()?;
    // the address has to answer before anything is changed here
    let there = match &to {
        Some(a) => Some(branch_of(dir, a)?),
        None => None,
    };
    if !whole(dir)? {
        git(
            dir,
            &["init", "-q", "-b", there.as_deref().unwrap_or("main")],
        )?;
    }
    if let Some(p) = line(dir, &["rev-parse", "--git-path", "info/exclude"]) {
        let p = dir.join(p);
        let t = std::fs::read_to_string(&p).unwrap_or_default();
        if !t.contains(QUIET) {
            if let Some(d) = p.parent() {
                std::fs::create_dir_all(d).ok();
            }
            std::fs::write(&p, format!("{t}{QUIET}")).map_err(|e| e.to_string())?
        }
    }
    if let (Some(a), Some(b)) = (to, there) {
        if line(dir, &["config", "remote.origin.url"]).is_some() {
            git(dir, &["remote", "set-url", "origin", &a])?;
        } else {
            git(dir, &["remote", "add", "origin", &a])?;
        }
        git(dir, &["config", BRANCH, &b])?;
    }
    Ok(())
}

fn branch_of(dir: &Path, a: &str) -> Result<String, String> {
    let t = git(
        dir,
        &["ls-remote", "--symref", "--", a, "HEAD", "refs/heads/*"],
    )?;
    let mut heads = vec![];
    for l in t.lines() {
        if let Some(r) = l.strip_prefix("ref: refs/heads/") {
            return Ok(r.split('\t').next().unwrap_or("main").into());
        }
        if let Some((_, h)) = l.split_once("\trefs/heads/") {
            heads.push(h)
        }
    }
    Ok(if heads.is_empty() || heads.contains(&"main") {
        "main".into()
    } else {
        heads[0].into()
    })
}

fn who(dir: &Path) -> Vec<String> {
    if line(dir, &["config", "user.email"]).is_some()
        && line(dir, &["config", "user.name"]).is_some()
    {
        return vec![];
    }
    vec![
        "-c".into(),
        "user.name=inkling".into(),
        "-c".into(),
        "user.email=inkling@localhost".into(),
    ]
}

/// a version of all that has changed; how many files that were
fn commit(dir: &Path, sure: bool) -> Result<usize, Trouble> {
    git(dir, &["add", "-A", "--", "."])?;
    let t = git(dir, &["status", "--porcelain", "-z", "--no-renames"])?;
    let v: Vec<&str> = t.split('\0').filter(|l| l.len() > 3).collect();
    if v.is_empty() {
        return Ok(0);
    }
    let gone = v.iter().filter(|l| l.starts_with('D')).count();
    if !sure && gone > 20 {
        let all = git(dir, &["ls-tree", "-r", "-z", "--name-only", "HEAD"])?;
        if gone * 2 > all.split('\0').count() {
            return Err(Trouble::Gone(gone));
        }
    }
    let id = who(dir);
    let mut a: Vec<&str> = id.iter().map(String::as_str).collect();
    let say = format!(
        "notes: {} from {}",
        coral::model::plural(v.len(), "file"),
        host()
    );
    a.extend(["commit", "-q", "-m", &say]);
    git(dir, &a)?;
    Ok(v.len())
}

fn count(dir: &Path, a: &str, b: &str) -> usize {
    git(dir, &["diff", "--name-only", "--no-renames", "-z", a, b])
        .map_or(0, |t| t.split('\0').filter(|l| !l.is_empty()).count())
}

/// Keeps a version of what is here, takes what others have, and gives them ours.
/// `sure`: also when most of the notes are gone
pub fn sync(dir: &Path, sure: bool) -> Result<Done, Trouble> {
    if !whole(dir)? {
        return Err("no versions are kept in this folder yet".into());
    }
    for x in [
        "MERGE_HEAD",
        "CHERRY_PICK_HEAD",
        "rebase-merge",
        "rebase-apply",
    ] {
        if line(dir, &["rev-parse", "--git-path", x]).is_some_and(|p| dir.join(p).exists()) {
            return Err("git is in the middle of something here: finish it by hand first".into());
        }
    }
    let mut done = Done::default();
    let new = commit(dir, sure)?;
    if line(dir, &["config", "remote.origin.url"]).is_none() {
        done.sent = new;
        return Ok(done);
    }
    let b = line(dir, &["config", BRANCH])
        .or_else(|| line(dir, &["symbolic-ref", "--short", "HEAD"]))
        .unwrap_or("main".into());
    let theirs = format!("refs/remotes/origin/{b}");
    let take = format!("+refs/heads/{b}:{theirs}");
    let give = format!("HEAD:refs/heads/{b}");
    // another machine may be faster than us between the two steps
    for turn in 0..4 {
        let there = match git(dir, &["fetch", "-q", "--no-tags", "origin", &take]) {
            Ok(_) => true,
            Err(e) if e.contains("find remote ref") => false,
            Err(e) => return Err(e.into()),
        };
        let mine = line(dir, &["rev-parse", "-q", "--verify", "HEAD"]);
        if there {
            match &mine {
                None => {
                    git(dir, &["merge", "-q", "--ff-only", &theirs])?;
                    done.got += count(dir, EMPTY, "HEAD");
                }
                Some(m) if git(dir, &["merge-base", "--is-ancestor", &theirs, "HEAD"]).is_err() => {
                    let next = merge(dir, &theirs, &mut done)?;
                    // it stops here when a note was changed a moment ago: the next time then
                    git(dir, &["merge", "-q", "--ff-only", &next])?;
                    done.got += count(dir, m, "HEAD");
                }
                _ => {}
            }
        }
        let Some(head) = line(dir, &["rev-parse", "-q", "--verify", "HEAD"]) else {
            return Ok(done);
        };
        let known = there.then(|| line(dir, &["rev-parse", &theirs])).flatten();
        if known.as_ref() == Some(&head) {
            return Ok(done);
        }
        match git(dir, &["push", "-q", "origin", &give]) {
            Ok(_) => {
                done.sent += count(dir, known.as_deref().unwrap_or(EMPTY), &head);
                return Ok(done);
            }
            Err(_) if turn < 3 => std::thread::sleep(std::time::Duration::from_millis(150 << turn)),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(done)
}

/// the tree with nothing in it, the same in every repository
const EMPTY: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// One version of ours and theirs, not yet in the folder
fn merge(dir: &Path, theirs: &str, done: &mut Done) -> Result<String, Trouble> {
    if git(dir, &["merge-base", "--is-ancestor", "HEAD", theirs]).is_ok() {
        return Ok(theirs.into());
    }
    let mut c = command(Some(dir));
    c.args([
        "merge-tree",
        "--write-tree",
        "--allow-unrelated-histories",
        "--no-messages",
        "-z",
        "HEAD",
        theirs,
    ]);
    let o = c.output().map_err(|e| e.to_string())?;
    // 1: there are conflicts, and we know what to do with them
    if !matches!(o.status.code(), Some(0 | 1)) {
        return Err(words(&String::from_utf8_lossy(&o.stderr)).into());
    }
    let t = String::from_utf8_lossy(&o.stdout).into_owned();
    let mut v = t.split('\0');
    let mut tree = v.next().unwrap_or_default().trim().to_string();
    // the versions of every file in question: 1 before, 2 ours, 3 theirs
    let mut torn: BTreeMap<String, [Option<(String, String)>; 3]> = BTreeMap::new();
    for l in v {
        let Some((m, p)) = l.split_once('\t') else {
            continue;
        };
        let m: Vec<&str> = m.split(' ').collect();
        if let [mode, id, n] = m[..]
            && let Some(n) = n.parse::<usize>().ok().filter(|n| (1..=3).contains(n))
        {
            torn.entry(p.into()).or_default()[n - 1] = Some((mode.into(), id.into()))
        }
    }
    if !torn.is_empty() {
        tree = settle(dir, &tree, torn, done)?
    }
    let id = who(dir);
    let mut a: Vec<&str> = id.iter().map(String::as_str).collect();
    let say = format!("notes: together on {}", host());
    a.extend(["commit-tree", &tree, "-p", "HEAD", "-p", theirs, "-m", &say]);
    Ok(git(dir, &a)?.trim().into())
}

/// both versions stay; what was changed here and thrown away there stays too
fn settle(
    dir: &Path,
    tree: &str,
    torn: BTreeMap<String, [Option<(String, String)>; 3]>,
    done: &mut Done,
) -> Result<String, Trouble> {
    let at = line(dir, &["rev-parse", "--absolute-git-dir"]).ok_or("no repository")?;
    let list = PathBuf::from(at).join(format!("inkling-index-{}", std::process::id()));
    let with = |a: &[&str]| {
        let mut c = command(Some(dir));
        c.env("GIT_INDEX_FILE", &list).args(a);
        run(c)
    };
    let r = (|| {
        with(&["read-tree", tree])?;
        for (p, v) in torn {
            let [_, ours, theirs] = v;
            with(&["update-index", "--force-remove", "--", &p])?;
            let add = |x: &(String, String), p: &str| {
                with(&[
                    "update-index",
                    "--add",
                    "--cacheinfo",
                    &format!("{},{},{p}", x.0, x.1),
                ])
            };
            match (ours, theirs) {
                (Some(a), Some(b)) => {
                    add(&a, &p)?;
                    if a != b {
                        let mut n = 0;
                        let other = loop {
                            let q = second(&p, n);
                            if with(&["ls-files", "--", &format!(":(literal){q}")])?.is_empty() {
                                break q;
                            }
                            n += 1
                        };
                        add(&b, &other)?;
                        done.twice.push(other)
                    }
                }
                (Some(x), None) | (None, Some(x)) => {
                    add(&x, &p)?;
                }
                (None, None) => {}
            }
        }
        with(&["write-tree"]).map(|s| s.trim().to_string())
    })();
    std::fs::remove_file(&list).ok();
    Ok(r?)
}

fn second(p: &str, n: usize) -> String {
    let (d, name) = p.rsplit_once('/').map_or(("", p), |(d, n)| (d, n));
    let (s, e) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    let k = if n == 0 {
        String::new()
    } else {
        format!(" {}", n + 1)
    };
    let name = format!("{s} (other version{k}){e}");
    if d.is_empty() {
        name
    } else {
        format!("{d}/{name}")
    }
}

/// the versions of a note, the newest first
pub fn versions(dir: &Path, p: &Path) -> Vec<Version> {
    let Ok(rel) = p.strip_prefix(dir) else {
        return vec![];
    };
    if !whole(dir).unwrap_or(false) {
        return vec![];
    }
    let rel = rel.to_string_lossy();
    let t = git(
        dir,
        &[
            "log",
            "-n",
            "200",
            "--follow",
            "--diff-filter=AMR",
            "--name-only",
            "--format=%x01%H %ct",
            "--",
            &rel,
        ],
    )
    .unwrap_or_default();
    t.split('\u{1}')
        .filter_map(|x| {
            let mut l = x.lines().filter(|l| !l.is_empty());
            let (id, at) = l.next()?.split_once(' ')?;
            Some(Version {
                id: id.into(),
                at: at.parse().ok()?,
                path: l.next().unwrap_or(&rel).into(),
            })
        })
        .collect()
}

pub fn version(dir: &Path, v: &Version) -> Result<String, String> {
    git(dir, &["show", &format!("{}:{}", v.id, v.path)])
}

/// syncthing keeps the folder in step already
pub fn syncthing(dir: &Path) -> bool {
    dir.ancestors().any(|d| d.join(".stfolder").exists())
}

#[cfg(test)]
mod tests {
    use super::*;
    use coral::testing::tree;
    use core::prelude::v1::test;
    use std::fs;

    /// two machines and a server between them
    fn pair(name: &str) -> (PathBuf, PathBuf, String) {
        let d = tree(name);
        let (a, b, s) = (d.join("a"), d.join("b"), d.join("s.git"));
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        let mut c = command(None);
        c.args(["init", "-q", "--bare"]).arg(&s);
        run(c).unwrap();
        (a, b, s.to_string_lossy().into_owned())
    }
    fn get(d: &Path, n: &str) -> String {
        fs::read_to_string(d.join(n)).unwrap_or_else(|_| "-".into())
    }

    #[test]
    fn two_machines() {
        let (a, b, s) = pair("sync-two");
        fs::write(a.join("one.md"), "1\n2\n3\n4\n5\n").unwrap();
        fs::write(a.join("имя два.md"), "x").unwrap();
        fs::write(b.join("own.md"), "of b").unwrap();
        fs::write(b.join("one.md"), "another").unwrap();
        begin(&a, Some(&s)).unwrap();
        assert_eq!(sync(&a, false).unwrap().sent, 2);
        begin(&b, Some(&s)).unwrap();
        // both had notes before, one of the same name
        let r = sync(&b, false).unwrap();
        assert_eq!(r.twice, ["one (other version).md"]);
        assert_eq!(
            (get(&b, "one.md"), get(&b, "one (other version).md")),
            ("another".into(), "1\n2\n3\n4\n5\n".into())
        );
        assert_eq!(
            (get(&b, "own.md"), get(&b, "имя два.md")),
            ("of b".into(), "x".into())
        );
        let r = sync(&a, false).unwrap();
        assert_eq!((r.sent, r.got), (0, 3));
        assert_eq!(get(&a, "one.md"), "another");
        assert_eq!(sync(&a, false).unwrap(), Done::default());
        assert_eq!(state(&a).address.as_deref(), Some(s.as_str()));
    }

    #[test]
    fn changes_on_both_sides() {
        let (a, b, s) = pair("sync-both");
        fs::write(a.join("n.md"), "1\n2\n3\n4\n5\n").unwrap();
        fs::write(a.join("t.md"), "same\n").unwrap();
        fs::write(a.join("u.md"), "same\n").unwrap();
        begin(&a, Some(&s)).unwrap();
        sync(&a, false).unwrap();
        begin(&b, Some(&s)).unwrap();
        sync(&b, false).unwrap();
        // different lines of one note, the same line of another, one thrown away and changed
        fs::write(a.join("n.md"), "one\n2\n3\n4\n5\n").unwrap();
        fs::write(b.join("n.md"), "1\n2\n3\n4\nfive\n").unwrap();
        fs::write(a.join("t.md"), "of a\n").unwrap();
        fs::write(b.join("t.md"), "of b\n").unwrap();
        fs::remove_file(a.join("u.md")).unwrap();
        fs::write(b.join("u.md"), "still needed\n").unwrap();
        sync(&a, false).unwrap();
        let r = sync(&b, false).unwrap();
        assert_eq!(r.twice, ["t (other version).md"]);
        sync(&a, false).unwrap();
        for d in [&a, &b] {
            assert_eq!(get(d, "n.md"), "one\n2\n3\n4\nfive\n");
            assert_eq!(get(d, "t.md"), "of b\n");
            assert_eq!(get(d, "t (other version).md"), "of a\n");
            assert_eq!(get(d, "u.md"), "still needed\n");
        }
        // and what it was before
        let v = versions(&a, &a.join("n.md"));
        assert_eq!(version(&a, v.last().unwrap()).unwrap(), "1\n2\n3\n4\n5\n");
    }

    #[test]
    fn it_is_careful() {
        let (a, _, s) = pair("sync-care");
        for i in 0..30 {
            fs::write(a.join(format!("{i}.md")), "x").unwrap();
        }
        assert!(sync(&a, false).is_err());
        assert!(begin(&a, Some("/nowhere/at/all")).is_err());
        assert!(!a.join(".git").exists(), "a wrong address changes nothing");
        begin(&a, None).unwrap();
        assert_eq!(sync(&a, false).unwrap().sent, 30);
        begin(&a, Some(&s)).unwrap();
        for i in 0..30 {
            fs::remove_file(a.join(format!("{i}.md"))).unwrap();
        }
        assert_eq!(sync(&a, false), Err(Trouble::Gone(30)));
        assert_eq!(sync(&a, true).unwrap().sent, 0);
        // a folder inside of a repository is not its own
        let sub = a.join("sub");
        fs::create_dir(&sub).unwrap();
        assert!(begin(&sub, None).is_err());
        assert!(address("--upload-pack=x").is_err() && address("ext::sh -c x").is_err());
        assert_eq!(shown("https://me:secret@x.y/z"), "https://me@x.y/z");
    }

    #[test]
    fn links_do_not_lead_out() {
        let (a, b, s) = pair("sync-links");
        std::os::unix::fs::symlink("/etc/hostname", a.join("x.md")).unwrap();
        begin(&a, Some(&s)).unwrap();
        sync(&a, false).unwrap();
        begin(&b, Some(&s)).unwrap();
        sync(&b, false).unwrap();
        assert!(!b.join("x.md").is_symlink() && b.join("x.md").exists());
    }
}
