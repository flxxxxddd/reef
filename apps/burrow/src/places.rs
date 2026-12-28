//! disks, phones, other computers
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub struct Disk {
    pub dev: String,
    pub name: String,
    pub mount: Option<PathBuf>,
    pub size: u64,
    pub free: Option<u64>,
    pub removable: bool,
    pub locked: bool,
    pub fs: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Phone {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Peer {
    pub name: String,
    pub ip: String,
    pub os: String,
    pub online: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mounted {
    pub name: String,
    pub path: PathBuf,
}

fn out(c: &str, a: &[&str]) -> Option<String> {
    let v = crate::thumbs::output(Command::new(c).args(a), 6)?;
    Some(String::from_utf8_lossy(&v).into_owned())
}

/// free and whole size of the disk of a path
pub fn space(p: &Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(p.as_os_str().as_bytes()).ok()?;
    // SAFETY: a zeroed statvfs is valid and is filled by the call
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return None;
    }
    Some((s.f_bavail * s.f_frsize, s.f_blocks * s.f_frsize))
}

pub fn disks() -> Vec<Disk> {
    // the tests see only what can be pulled out
    let few = std::env::var_os("FILES_TEST").is_some();
    let Some(v) = out(
        "lsblk",
        &[
            "-J",
            "-b",
            "-o",
            "PATH,LABEL,MOUNTPOINTS,FSTYPE,SIZE,RM,HOTPLUG,TYPE,MODEL,PARTTYPENAME,PARTLABEL",
        ],
    )
    .and_then(|t| serde_json::from_str::<Value>(&t).ok()) else {
        return vec![];
    };
    let mut d = vec![];
    fn walk(v: &Value, model: &str, hot: bool, d: &mut Vec<Disk>) {
        let s = |k: &str| v[k].as_str().unwrap_or("").trim().to_string();
        let model = if s("model").is_empty() {
            model.to_string()
        } else {
            s("model")
        };
        let hot = hot || v["rm"].as_bool() == Some(true) || v["hotplug"].as_bool() == Some(true);
        let kids = v["children"].as_array();
        let fs = s("fstype");
        let part = s("parttypename").to_lowercase();
        let odd = fs.is_empty()
            || fs == "swap"
            || part.contains("efi")
            || part.contains("reserved")
            || part.contains("recovery")
            || part.contains("boot")
            || fs.ends_with("_member");
        let mounts: Vec<String> = v["mountpoints"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| m.as_str().map(str::to_string))
            .filter(|m| m.starts_with('/'))
            .collect();
        let locked = fs == "crypto_LUKS";
        if !odd && !(locked && kids.is_some()) && s("type") != "loop"
            || (s("type") == "loop" && mounts.iter().any(|m| m.starts_with("/run/media")))
        {
            let root = mounts.iter().any(|m| m == "/");
            let mount = if root {
                Some(PathBuf::from("/"))
            } else {
                mounts.iter().min_by_key(|m| m.len()).map(PathBuf::from)
            };
            // a disk of the system with nowhere to click makes only noise
            if !mount
                .as_ref()
                .is_some_and(|m| m.starts_with("/boot") || m.starts_with("/efi"))
            {
                let size = v["size"].as_u64().unwrap_or(0);
                let name = if root {
                    "system".into()
                } else if !s("label").is_empty() {
                    s("label")
                } else if hot && !model.is_empty() {
                    model.clone()
                } else {
                    format!("disk of {}", crate::model::size_text(size))
                };
                d.push(Disk {
                    dev: s("path"),
                    name,
                    free: mount.as_deref().and_then(space).map(|s| s.0),
                    mount,
                    size,
                    removable: hot,
                    locked,
                    fs,
                });
            }
        }
        for k in kids.into_iter().flatten() {
            walk(k, &model, hot, d)
        }
    }
    for b in v["blockdevices"].as_array().into_iter().flatten() {
        walk(b, "", false, &mut d)
    }
    if few {
        d.retain(|d| d.removable)
    }
    d.sort_by_key(|d| {
        (
            d.mount.as_deref() != Some(Path::new("/")),
            d.removable,
            d.name.clone(),
        )
    });
    d
}

fn said(o: std::io::Result<std::process::Output>) -> Result<String, String> {
    let o = o.map_err(|e| e.to_string())?;
    if o.status.success() {
        return Ok(String::from_utf8_lossy(&o.stdout).trim().to_string());
    }
    let t = String::from_utf8_lossy(&o.stderr).trim().to_string();
    let l = t.lines().last().unwrap_or("it did not work").to_string();
    // "Error unmounting /dev/sdb1: GDBus.Error:org…: target is busy"
    Err(if l.contains("busy") {
        "something still uses it".into()
    } else if l.contains("Not authorized") || l.contains("dismissed") {
        "not allowed".into()
    } else {
        l.rsplit(": ").next().unwrap_or(&l).to_string()
    })
}

pub fn mount(dev: &str) -> Result<PathBuf, String> {
    let t = said(
        Command::new("udisksctl")
            .args(["mount", "-b", dev])
            .stdin(Stdio::null())
            .output(),
    )?;
    let p = t
        .split_once(" at ")
        .map(|(_, p)| p.trim_end_matches('.').trim().to_string())
        .ok_or("it did not say where")?;
    Ok(p.into())
}

pub fn unlock(dev: &str, pw: &str) -> Result<String, String> {
    let mut p = Command::new("udisksctl")
        .args(["unlock", "-b", dev, "--key-file", "/dev/stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    if let Some(mut i) = p.stdin.take() {
        i.write_all(pw.as_bytes()).ok();
    }
    let t = said(p.wait_with_output())?;
    t.split_once(" as ")
        .map(|(_, p)| p.trim_end_matches('.').trim().to_string())
        .ok_or_else(|| "it did not say where".into())
}

/// off the disk, and for a stick the power too, so that it can be pulled out
pub fn eject(d: &Disk) -> Result<(), String> {
    said(
        Command::new("udisksctl")
            .args(["unmount", "-b", &d.dev])
            .stdin(Stdio::null())
            .output(),
    )?;
    if d.removable
        && !disks()
            .iter()
            .any(|o| o.mount.is_some() && base(&o.dev) == base(&d.dev))
    {
        said(
            Command::new("udisksctl")
                .args(["power-off", "-b", &d.dev])
                .stdin(Stdio::null())
                .output(),
        )
        .ok();
    }
    Ok(())
}

fn base(dev: &str) -> &str {
    let t = dev.trim_end_matches(|c: char| c.is_ascii_digit());
    t.strip_suffix('p')
        .filter(|t| t.ends_with(|c: char| c.is_ascii_digit()))
        .unwrap_or(t)
}

pub fn phones() -> Vec<Phone> {
    // asking would start the program, and nobody asked for that
    if out("busctl", &["--user", "status", "org.kde.kdeconnect"]).is_none() {
        return vec![];
    }
    out("kdeconnect-cli", &["-a", "--id-name-only"])
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_once(' '))
        .map(|(i, n)| Phone {
            id: i.into(),
            name: n.into(),
        })
        .collect()
}

pub fn phone_files(id: &str) -> Result<PathBuf, String> {
    let path = format!("/modules/kdeconnect/devices/{id}/sftp");
    let call = |m: &str| {
        said(
            Command::new("busctl")
                .args([
                    "--user",
                    "--timeout=20",
                    "call",
                    "org.kde.kdeconnect",
                    &path,
                    "org.kde.kdeconnect.device.sftp",
                    m,
                ])
                .output(),
        )
    };
    if !call("mountAndWait")?.contains("true") {
        return Err("the phone did not let us in: allow files in kde connect on it".into());
    }
    let p = call("mountPoint")?;
    let root = PathBuf::from(p.trim_start_matches("s ").trim_matches('"'));
    let inside = root.join("storage/emulated/0");
    Ok(if inside.is_dir() { inside } else { root })
}

pub fn peers() -> Vec<Peer> {
    let Some(v) = out("tailscale", &["status", "--json"])
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
    else {
        return vec![];
    };
    let mut p: Vec<Peer> = v["Peer"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(_, p)| Peer {
            name: p["DNSName"]
                .as_str()
                .and_then(|n| n.split('.').next())
                .filter(|n| !n.is_empty())
                .or(p["HostName"].as_str())
                .unwrap_or("?")
                .to_string(),
            ip: p["TailscaleIPs"][0].as_str().unwrap_or("").into(),
            os: p["OS"].as_str().unwrap_or("").to_lowercase(),
            online: p["Online"].as_bool() == Some(true),
        })
        .collect();
    p.sort_by_key(|p| (!p.online, p.name.clone()));
    p
}

pub fn gvfs() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| "/run/user/1000".into())
        .join("gvfs")
}

/// where a stick or a server begins, for a path inside of it
pub fn root_of(p: &Path) -> Option<(PathBuf, String)> {
    let g = gvfs();
    if let Ok(r) = p.strip_prefix(&g) {
        let r = g.join(r.components().next()?);
        let n = mounted().into_iter().find(|m| m.path == r)?.name;
        return Some((r, n));
    }
    let mut c = p.strip_prefix("/run/media").ok()?.components();
    let (u, n) = (c.next()?, c.next()?);
    Some((
        Path::new("/run/media").join(u).join(n),
        n.as_os_str().to_string_lossy().into_owned(),
    ))
}

pub fn mounted() -> Vec<Mounted> {
    let mut v: Vec<Mounted> = fs::read_dir(gvfs())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            let get = |k: &str| {
                n.split([':', ','])
                    .find_map(|p| p.strip_prefix(&format!("{k}=")))
                    .map(str::to_string)
            };
            let name = match (get("share"), get("server").or(get("host"))) {
                (Some(s), Some(h)) => format!("{s} on {h}"),
                (None, Some(h)) => h,
                _ => n.clone(),
            };
            Mounted {
                name,
                path: e.path(),
            }
        })
        .collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

#[derive(Debug, Clone, PartialEq)]
pub enum Hurdle {
    Login,
    Trust(String),
    Failed(String),
}

/// the number of the answer that goes on; gio counts from one, and nought means "cancel"
fn yes_of(seen: &str) -> usize {
    seen.lines()
        .rev()
        .find_map(|l| {
            let (n, t) = l.strip_prefix('[')?.split_once(']')?;
            let t = t.to_lowercase();
            (t.contains("anyway") || t.trim() == "yes")
                .then(|| n.trim().parse().ok())
                .flatten()
        })
        .unwrap_or(1)
}

/// user, host and port of an address
fn parts(a: &str) -> Option<(&str, Option<&str>, &str, Option<&str>)> {
    let (scheme, rest) = a.split_once("://")?;
    let all = rest.split('/').next()?;
    let (user, host) = match all.rsplit_once('@') {
        Some((u, h)) => (Some(u), h),
        None => (None, all),
    };
    let (host, port) = match host.rsplit_once(':') {
        Some((h, p))
            if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) && !h.contains(':') =>
        {
            (h, Some(p))
        }
        _ => (host, None),
    };
    (!host.is_empty()).then_some((scheme, user, host, port))
}

/// who and where, however it was written: an address, or a folder of gvfs like "sftp:host=h,user=u"
#[derive(Debug, Clone, PartialEq)]
pub struct Far {
    scheme: String,
    pub host: String,
    port: Option<String>,
    user: Option<String>,
    share: Option<String>,
}

impl Far {
    pub fn of(a: &str) -> Option<Far> {
        let (s, u, h, p) = parts(a)?;
        let share = (s == "smb")
            .then(|| {
                a.split("://")
                    .nth(1)?
                    .split('/')
                    .nth(1)
                    .filter(|x| !x.is_empty())
                    .map(str::to_lowercase)
            })
            .flatten();
        let usual = match s {
            "sftp" => "22",
            "ftp" => "21",
            _ => "",
        };
        Some(Far {
            scheme: s.into(),
            host: h.to_lowercase(),
            port: p.filter(|p| *p != usual).map(str::to_string),
            user: u.map(|u| u.split(':').next().unwrap_or(u).to_string()),
            share,
        })
    }
    pub fn of_mount(p: &Path) -> Option<Far> {
        let n = p.file_name()?.to_string_lossy().into_owned();
        let (kind, rest) = n.split_once(':')?;
        let get = |k: &str| {
            rest.split(',')
                .find_map(|x| x.strip_prefix(k)?.strip_prefix('='))
                .map(|v| {
                    percent_encoding::percent_decode_str(v)
                        .decode_utf8_lossy()
                        .into_owned()
                })
        };
        let scheme = match kind {
            "smb-share" => "smb",
            "dav" if get("ssl").as_deref() == Some("true") => "davs",
            k => k,
        };
        Some(Far {
            scheme: scheme.into(),
            host: get("host").or(get("server"))?.to_lowercase(),
            port: get("port"),
            user: get("user"),
            share: get("share").map(|s| s.to_lowercase()),
        })
    }
    /// one computer and one person; who did not say a name may be anyone
    pub fn same(&self, o: &Far) -> bool {
        self.scheme == o.scheme
            && self.host == o.host
            && self.port == o.port
            && self.share == o.share
            && (self.user.is_none() || o.user.is_none() || self.user == o.user)
    }
}

/// a server that is open already, by whatever address
fn opened(address: &str) -> Option<PathBuf> {
    let far = Far::of(address)?;
    // the others keep more in their addresses than a way inside
    if !matches!(far.scheme.as_str(), "sftp" | "ftp") {
        return None;
    }
    let m = mounted()
        .into_iter()
        .find(|m| Far::of_mount(&m.path).is_some_and(|x| x.same(&far)))?;
    let inside = address
        .split("://")
        .nth(1)?
        .split_once('/')
        .map(|x| x.1)
        .unwrap_or("");
    let p = m.path.join(
        percent_encoding::percent_decode_str(inside.trim_matches('/'))
            .decode_utf8_lossy()
            .as_ref(),
    );
    p.is_dir().then_some(p)
}

/// all the ways one server is open in
pub fn twins(p: &Path) -> Vec<PathBuf> {
    let Some(far) = Far::of_mount(p) else {
        return vec![p.into()];
    };
    let mut v = vec![p.to_path_buf()];
    v.extend(
        mounted()
            .into_iter()
            .map(|m| m.path)
            .filter(|q| q != p && Far::of_mount(q).is_some_and(|x| x.same(&far))),
    );
    v
}

pub fn user_of(a: &str) -> Option<String> {
    parts(a)?
        .1
        .map(|u| u.split(':').next().unwrap_or(u).to_string())
}

/// the address that remembers who comes: only the password is asked for the next time
pub fn with_user(a: &str, user: &str) -> String {
    match parts(a) {
        Some((s, None, ..))
            if !user.is_empty()
                && user
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) =>
        {
            a.replacen(&format!("{s}://"), &format!("{s}://{user}@"), 1)
        }
        _ => a.into(),
    }
}

/// what gvfs shows as ??? : the key of the other computer, and whether it is known by another name
fn finger(address: &str) -> Option<String> {
    let (scheme, _, host, port) = parts(address)?;
    if scheme != "sftp" || host.starts_with('-') {
        return None;
    }
    let line = out(
        "ssh-keyscan",
        &["-T", "5", "-t", "ed25519", "-p", port.unwrap_or("22"), host],
    )?
    .lines()
    .find(|l| !l.starts_with('#') && l.contains("ssh-ed25519"))?
    .to_string();
    let mut p = Command::new("ssh-keygen")
        .args(["-lf", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    writeln!(p.stdin.take()?, "{line}").ok()?;
    let t = String::from_utf8(p.wait_with_output().ok()?.stdout).ok()?;
    let print = t.split_whitespace().find(|w| w.starts_with("SHA256:"))?;
    let key = line.split_whitespace().nth(2)?;
    let known =
        fs::read_to_string(crate::model::home().join(".ssh/known_hosts")).unwrap_or_default();
    let same = known
        .lines()
        .filter(|l| l.split_whitespace().nth(2) == Some(key))
        .filter_map(|l| l.split_whitespace().next())
        .find(|n| !n.starts_with(['|', '@']));
    Some(match same {
        Some(n) => format!("{print}\nthe same key as {n}, which you know already"),
        None => print.to_string(),
    })
}

/// smb://, sftp://, ftp://, dav(s)://, mtp:// through gvfs. Answers its questions on stdin: nothing secret in the arguments
pub fn connect(address: &str, user: &str, pw: &str, trust: bool) -> Result<PathBuf, Hurdle> {
    let where_ = |a: &str| {
        let t = Command::new("gio")
            .args(["info", a])
            .env("LC_ALL", "C")
            .output()
            .ok()?;
        String::from_utf8_lossy(&t.stdout)
            .lines()
            .find_map(|l| l.trim().strip_prefix("local path: ").map(PathBuf::from))
    };
    // the name goes into the address: without it the same server would be there twice
    let address = &with_user(address, user);
    if let Some(p) = opened(address).or_else(|| where_(address)) {
        return Ok(p);
    }
    let mut p = Command::new("gio")
        .args(["mount", address])
        .env("LC_ALL", "C")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| Hurdle::Failed(e.to_string()))?;
    let (mut i, mut o, mut e) = (
        p.stdin.take().unwrap(),
        p.stdout.take().unwrap(),
        p.stderr.take().unwrap(),
    );
    let err = std::thread::spawn(move || {
        let mut s = String::new();
        e.read_to_string(&mut s).ok();
        s
    });
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut b = [0u8; 512];
        while let Ok(n) = o.read(&mut b) {
            if n == 0
                || tx
                    .send(String::from_utf8_lossy(&b[..n]).into_owned())
                    .is_err()
            {
                break;
            }
        }
    });
    let (mut seen, mut hurdle, mut asked) = (String::new(), None, 0);
    let t = std::time::Instant::now();
    loop {
        match rx.recv_timeout(std::time::Duration::from_millis(500)) {
            Ok(s) => {
                seen.push_str(&s);
                let line = seen.rsplit('\n').next().unwrap_or("").to_string();
                let answer = if line.starts_with("User") {
                    Some(user.to_string())
                } else if line.starts_with("Domain") {
                    Some(String::new())
                } else if line.starts_with("Password") {
                    asked += 1;
                    if pw.is_empty() || asked > 1 {
                        hurdle = Some(Hurdle::Login);
                        None
                    } else {
                        Some(pw.to_string())
                    }
                } else if line.starts_with("Choice") {
                    if trust {
                        Some(yes_of(&seen).to_string())
                    } else {
                        hurdle = Some(Hurdle::Trust(finger(address).unwrap_or_else(|| {
                            seen.lines()
                                .filter(|l| {
                                    !l.starts_with('[')
                                        && !l.starts_with("Choice")
                                        && !l.trim().is_empty()
                                })
                                .collect::<Vec<_>>()
                                .join("\n")
                        })));
                        None
                    }
                } else {
                    continue;
                };
                match answer {
                    Some(a) => {
                        writeln!(i, "{a}").ok();
                        seen.push('\n')
                    }
                    None => {
                        p.kill().ok();
                        break;
                    }
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            Err(_) if t.elapsed().as_secs() > 45 => {
                p.kill().ok();
                hurdle = Some(Hurdle::Failed("no answer from there".into()));
                break;
            }
            Err(_) => {}
        }
    }
    let ok = p.wait().is_ok_and(|s| s.success());
    if let Some(h) = hurdle {
        return Err(h);
    }
    if !ok {
        let t = err.join().unwrap_or_default();
        let l = t
            .lines()
            .last()
            .unwrap_or("it did not work")
            .rsplit(": ")
            .next()
            .unwrap_or("")
            .to_string();
        if l.contains("already mounted")
            && let Some(p) = where_(address)
        {
            return Ok(p);
        }
        return Err(Hurdle::Failed(l.to_lowercase()));
    }
    where_(address)
        .ok_or_else(|| Hurdle::Failed("it is there, but without a place among the folders".into()))
}

pub fn disconnect(p: &Path) -> Result<(), String> {
    said(Command::new("gio").args(["mount", "-u"]).arg(p).output()).map(|_| ())
}

pub fn taildrop(files: &[PathBuf], to: &str) -> Result<(), String> {
    said(
        Command::new("tailscale")
            .args(["file", "cp"])
            .args(files)
            .arg(format!("{to}:"))
            .stdin(Stdio::null())
            .output(),
    )
    .map(|_| ())
}

pub fn to_phone(files: &[PathBuf], id: &str) -> Result<(), String> {
    for f in files {
        said(
            Command::new("kdeconnect-cli")
                .args(["-d", id, "--share"])
                .arg(f)
                .output(),
        )?;
    }
    Ok(())
}

/// files opened lately, by any program that tells about it
pub fn recent() -> Vec<(PathBuf, i64)> {
    let t =
        fs::read_to_string(crate::ops::data_home().join("recently-used.xbel")).unwrap_or_default();
    let mut v: Vec<(PathBuf, i64)> = t
        .split("<bookmark ")
        .skip(1)
        .filter_map(|b| {
            let at = |k: &str| {
                b.split_once(&format!("{k}=\""))
                    .and_then(|(_, r)| r.split_once('"'))
                    .map(|(v, _)| {
                        v.replace("&amp;", "&")
                            .replace("&apos;", "'")
                            .replace("&quot;", "\"")
                    })
            };
            let p = crate::model::from_uri(&at("href")?)?;
            let when = at("visited")
                .or(at("modified"))
                .and_then(|t| t.parse::<jiff::Timestamp>().ok())
                .map(|t| t.as_second())
                .unwrap_or(0);
            p.exists().then_some((p, when))
        })
        .collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1));
    v.truncate(300);
    v
}

/// tells the others that we opened it
pub fn note_recent(p: &Path) {
    let f = crate::ops::data_home().join("recently-used.xbel");
    let esc = |s: String| {
        s.replace('&', "&amp;")
            .replace('"', "&quot;")
            .replace('\'', "&apos;")
            .replace('<', "&lt;")
    };
    let u = esc(crate::model::uri(p));
    let now = jiff::Timestamp::now().to_string();
    let head = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<xbel version=\"1.0\"\n      xmlns:bookmark=\"http://www.freedesktop.org/standards/desktop-bookmarks\"\n      xmlns:mime=\"http://www.freedesktop.org/standards/shared-mime-info\"\n>\n";
    let mut t = fs::read_to_string(&f).unwrap_or_else(|_| format!("{head}</xbel>\n"));
    if !t.contains("</xbel>") {
        return;
    }
    if let Some(a) = t.find(&format!("<bookmark href=\"{u}\""))
        && let Some(n) = t[a..].find("</bookmark>")
    {
        // it is there already: only the time changes
        let part = t[a..a + n].to_string();
        let mut new = part.clone();
        for k in ["modified", "visited"] {
            if let Some(i) = new.find(&format!(" {k}=\""))
                && let Some(j) = new[i + k.len() + 3..].find('"')
            {
                new.replace_range(i + k.len() + 3..i + k.len() + 3 + j, &now)
            }
        }
        t = t.replacen(&part, &new, 1);
    } else {
        let m = crate::apps::mime_of(p);
        let b = format!(
            "  <bookmark href=\"{u}\" added=\"{now}\" modified=\"{now}\" visited=\"{now}\">\n    <info>\n      <metadata owner=\"http://freedesktop.org\">\n        <mime:mime-type type=\"{m}\"/>\n        <bookmark:applications>\n          <bookmark:application name=\"reef-burrow\" exec=\"&apos;reef-burrow %u&apos;\" modified=\"{now}\" count=\"1\"/>\n        </bookmark:applications>\n      </metadata>\n    </info>\n  </bookmark>\n"
        );
        t = t.replacen("</xbel>", &format!("{b}</xbel>"), 1);
    }
    let tmp = f.with_extension(format!("{}.new", std::process::id()));
    if fs::write(&tmp, t).is_ok() {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600)).ok();
        fs::rename(&tmp, &f).ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    #[test]
    fn one_server_once() {
        let m = |n: &str| Far::of_mount(&Path::new("/run/user/1000/gvfs").join(n)).unwrap();
        let a = |n: &str| Far::of(n).unwrap();
        assert!(
            m("sftp:host=10.0.0.1").same(&a("sftp://me@10.0.0.1/"))
                && m("sftp:host=10.0.0.1,user=me").same(&a("sftp://10.0.0.1:22/x"))
        );
        assert!(m("sftp:host=10.0.0.1").same(&m("sftp:host=10.0.0.1,user=me")));
        assert!(
            !m("sftp:host=10.0.0.1,user=me").same(&a("sftp://you@10.0.0.1/"))
                && !m("sftp:host=10.0.0.1").same(&a("sftp://10.0.0.2/"))
                && !m("sftp:host=h,port=2222").same(&a("sftp://h/"))
        );
        assert!(
            m("smb-share:server=nas,share=films").same(&a("smb://nas/Films/new"))
                && !m("smb-share:server=nas,share=films").same(&a("smb://nas/music"))
        );
    }
    #[test]
    fn servers() {
        assert_eq!(
            yes_of("Identity\n[1] Log In Anyway\n[2] Cancel Login\nChoice: "),
            1
        );
        assert_eq!(yes_of("[1] No\n[2] Yes\nChoice: "), 2);
        assert_eq!(with_user("sftp://10.0.0.1/", "me"), "sftp://me@10.0.0.1/");
        assert_eq!(
            with_user("sftp://you@host:22/x", "me"),
            "sftp://you@host:22/x"
        );
        assert_eq!(user_of("sftp://you@host:22/x").as_deref(), Some("you"));
        assert_eq!(
            parts("sftp://h:2222/a").unwrap(),
            ("sftp", None, "h", Some("2222"))
        );
    }
}
