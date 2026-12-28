#!/usr/bin/env -S python3 -I
"""READ | do     disks, autostart and services of this computer, as json

READ: storage autostart services
do: one order as json on stdin, {do: ...}; it says {} or {error}. What needs root goes through pkexec or polkit with fixed
commands. Nothing is changed by reading."""
import configparser, json, os, re, shutil, subprocess, sys
from pathlib import Path

HOME = Path.home()
CONFIG = Path(os.environ.get("XDG_CONFIG_HOME") or HOME / ".config")
DATA = Path(os.environ.get("XDG_DATA_HOME") or HOME / ".local/share")
CACHE = Path(os.environ.get("XDG_CACHE_HOME") or HOME / ".cache")


class Trouble(Exception):
    pass


def out(*cmd, timeout=12):
    try:
        return subprocess.run(cmd, capture_output=True, text=True, timeout=timeout, stdin=subprocess.DEVNULL).stdout
    except (OSError, subprocess.SubprocessError):
        return ""


def run(*cmd, send=None, timeout=300):
    """an order; the time is for the one who types the password"""
    try:
        r = subprocess.run(cmd, input=send, capture_output=True, text=True, timeout=timeout, **({} if send is not None else {"stdin": subprocess.DEVNULL}))
    except FileNotFoundError:
        raise Trouble(f"{cmd[0]} is not installed") from None
    except subprocess.TimeoutExpired:
        raise Trouble("it took too long") from None
    if r.returncode:
        said = (r.stderr.strip() or r.stdout.strip()).split("\n")[-1]
        if r.returncode in (126, 127) and cmd[0] == "pkexec" or re.search(r"not authorized|authentication|interactive authentication", said, re.I):
            raise Trouble("the password was not given")
        raise Trouble(re.sub(r"^\w+: ", "", said)[:160] or f"{cmd[0]} failed")
    return r.stdout


# ─── disks ───
UD = "org.freedesktop.UDisks2"
# how long a name each of them can carry, in bytes
FORMATS = {"exfat": 11, "vfat": 11, "ntfs": 32, "ext4": 16, "btrfs": 255, "xfs": 12, "f2fs": 80}
# what a computer starts from, and what is only a frame for other partitions
GUARDED = {"c12a7328-f81f-11d2-ba4b-00a0c93ec93b": "a computer starts from it", "21686148-6449-6e6f-744e-656564454649": "a computer starts from it", "0xef": "a computer starts from it",
           "e3c9e316-0b5c-4db8-817d-f92df00215ae": "windows keeps it for itself", "de94bba4-06d1-4d40-a16a-bfd50179d6ac": "windows repairs itself from it",
           "0x5": "other partitions are inside", "0xf": "other partitions are inside", "0x85": "other partitions are inside"}
# only for trying it out: nothing but this loop device is seen or touched
ONLY = os.environ.get("REEF_STORAGE_ONLY", "")


def in_fstab():
    try:
        rows = [x.split("#")[0].split() for x in Path("/etc/fstab").read_text().splitlines()]
    except OSError:
        rows = []
    return {os.path.realpath(r[0]) if r[0].startswith("/") else r[0].replace('"', "") for r in rows if r}


def in_use(p, fixed):
    """why nobody may format it now, or nothing"""
    at = [m for m in p.get("mountpoints") or [] if m]
    if any(m in ("/", "/home", "/usr", "/var", "[SWAP]") or m.startswith(("/boot", "/efi")) for m in at):
        return "the system lives there"
    if at:
        return "it is open, close it first"
    if p["path"] in fixed or any(f"{k.upper()}={p[k]}" in fixed for k in ("uuid", "partuuid", "label", "partlabel") if p.get(k)):
        return "the system opens it at every start"
    if p["type"] not in ("part", "disk", "loop") or p.get("children"):
        return "it is a piece of something larger"
    name = p["kname"]
    # a btrfs of several disks is mounted under the name of only one of them
    if any(Path("/sys/class/block", name, "holders").glob("*")) or any(Path("/sys/fs/btrfs").glob(f"*/devices/{name}")):
        return "it is in use as a part of something larger"
    return "it can only be read" if p["ro"] else ""


def storage():
    try:
        tree = json.loads(out("lsblk", "-J", "-b", *([ONLY] if ONLY else []), "-o", "NAME,KNAME,PATH,LABEL,PARTLABEL,SIZE,FSTYPE,MOUNTPOINTS,TYPE,RM,HOTPLUG,FSUSED,FSSIZE,MODEL,TRAN,RO,UUID,PARTUUID,PARTTYPE,SERIAL"))["blockdevices"]
    except (ValueError, KeyError):
        tree = []
    health = {}
    names = re.findall(r"/org/freedesktop/UDisks2/drives/\S+", out("busctl", "tree", "--list", "org.freedesktop.UDisks2"))
    for path in names:
        say = lambda i, k: out("busctl", "--json=short", "get-property", "org.freedesktop.UDisks2", path, "org.freedesktop.UDisks2." + i, k)
        get = lambda i, k: (json.loads(t)["data"] if (t := say(i, k)) else None)
        model = (get("Drive", "Model") or "").strip()
        bad = get("NVMe.Controller", "SmartCriticalWarning")
        ata = None if bad is not None else get("Drive.Ata", "SmartFailing")
        hot = get("NVMe.Controller", "SmartTemperature") or get("Drive.Ata", "SmartTemperature") or 0
        hours = (get("NVMe.Controller", "SmartPowerOnHours") or 0) or (get("Drive.Ata", "SmartPowerOnSeconds") or 0) // 3600
        health[model] = {"state": "" if bad is None and ata is None else "bad" if bad or ata else "good", "heat": round(hot - 273.15) if hot else 0, "hours": hours}
    disks, fixed = [], in_fstab()

    def leaves(d):
        kids = d.get("children") or []
        return [x for k in kids for x in leaves(k)] if kids else [d]
    for d in tree:
        if d["type"] not in ("disk", "rom", "loop") or d["name"].startswith(("zram", "loop")) and not (ONLY and d["path"] == ONLY):
            continue
        parts, whole = [], "" if d["type"] != "rom" else "it can only be read"
        for p in leaves(d):
            whole = whole or in_use(p, fixed)
        for p in leaves(d):
            if p["type"] in ("disk", "loop", "rom") and not p["fstype"]:
                continue
            at = [m for m in p.get("mountpoints") or [] if m]
            home = next((m for m in ("/", "/home") if m in at), at[0] if at else "")
            parts.append({"path": p["path"], "name": p["label"] or ("system" if home == "/" else "boot" if home.startswith(("/boot", "/efi")) else p["partlabel"]) or p["name"], "type": p["fstype"] or "", "size": int(p["size"] or 0), "at": home,
                          "used": int(p["fsused"] or 0), "room": int(p["fssize"] or 0), "own": any(m in ("/", "/home", "/usr", "/var", "[SWAP]") or m.startswith("/boot") or m.startswith("/efi") for m in at),
                          "can": bool(p["fstype"]) and p["fstype"] not in ("swap", "crypto_LUKS", "LVM2_member", "linux_raid_member"),
                          "no": ("it can only be read" if d["type"] == "rom" else "") or in_use(p, fixed) or GUARDED.get((p["parttype"] or "").lower(), "")})
        model = (d["model"] or d["name"]).strip()
        away = bool(d["rm"] or d["hotplug"])
        # a disk that stays inside is made anew as a whole only when it is empty
        if not away and (d.get("children") or d["fstype"]):
            whole = whole or "it has partitions, choose one of them"
        disks.append({"path": d["path"], "name": model, "serial": d["serial"] or "", "size": int(d["size"] or 0), "bus": d["tran"] or "", "out": away, "no": whole, "parts": parts, **health.get(model, {"state": "", "heat": 0, "hours": 0})})
    trash = DATA / "Trash"
    cache = Path("/var/cache/pacman/pkg")
    return {"disks": disks, "formats": [f for f in FORMATS if '[true,' in out("busctl", "--json=short", "call", UD, "/org/freedesktop/UDisks2/Manager", UD + ".Manager", "CanFormat", "s", f)], "clean": {"trash": weigh(trash / "files"), "packages": weigh(cache), "journal": weigh(Path("/var/log/journal")), "thumbnails": weigh(CACHE / "thumbnails")}, "paccache": bool(shutil.which("paccache"))}


def weigh(path):
    total, stack = 0, [path]
    while stack:
        try:
            with os.scandir(stack.pop()) as it:
                for e in it:
                    if e.is_dir(follow_symlinks=False):
                        stack.append(e.path)
                    else:
                        total += e.stat(follow_symlinks=False).st_blocks * 512
        except OSError:
            pass
    return total


def empty(path):
    for x in list(path.iterdir()) if path.is_dir() and not path.is_symlink() else []:
        shutil.rmtree(x, ignore_errors=True) if x.is_dir() and not x.is_symlink() else x.unlink(missing_ok=True)


def udisks(path, face, call, *args):
    try:
        return run("busctl", "--json=short", "--timeout=3600", "call", UD, path, f"{UD}.{face}", call, *args, timeout=3700)
    except Trouble as e:
        raise Trouble(str(e).removeprefix("Call failed: ")) from None


def make_anew(c):
    """format a partition, or a whole disk with one partition on it. everything is looked at again: the window may be old"""
    now, fs, label, whole = storage(), c["fs"], c["label"].strip(), c["whole"] is True
    d = next((d for d in now["disks"] if d["path"] == c["disk"]), None)
    p = d if whole else next((p for p in d["parts"] if p["path"] == c["path"]), None) if d else None
    if not p or p["path"] != c["path"] or p["size"] != c["size"] or d["serial"] != c["serial"] or d["name"] != c["name"]:
        raise Trouble("another disk is there now, look again")
    if p["no"]:
        raise Trouble(f"{p['path']}: {p['no']}")
    if fs not in now["formats"]:
        raise Trouble("this kind can't be made here")
    if fs == "vfat":
        label = label.upper()
    if len(label.encode()) > FORMATS[fs]:
        raise Trouble(f"the name is too long, {fs} takes {FORMATS[fs]} letters")
    if any(ord(x) < 32 for x in label) or fs in ("vfat", "exfat") and re.search(r'[^ -~]|["*/:<>?\\|+,;=\[\].]', label) or fs in ("xfs", "btrfs") and "/" in label or fs == "xfs" and " " in label:
        raise Trouble("the name has letters that don't fit")
    spot = json.loads(udisks("/org/freedesktop/UDisks2/Manager", "Manager", "ResolveDevice", "a{sv}a{sv}", "1", "path", "s", p["path"], "0"))["data"][0]
    if len(spot) != 1:
        raise Trouble("this disk is not known to udisks")
    how = ["label", "s", label, "update-partition-type", "b", "true"] + (["take-ownership", "b", "true"] if fs in ("ext4", "btrfs", "xfs", "f2fs") else [])
    how = [str(len(how) // 3), *how]
    if not whole:
        udisks(spot[0], "Block", "Format", "sa{sv}", fs, *how)
        return
    # old cameras and televisions only know the old kind of table
    udisks(spot[0], "Block", "Format", "sa{sv}", "dos" if fs in ("vfat", "exfat", "ntfs") and p["size"] < 2 << 40 else "gpt", "0")
    udisks(spot[0], "PartitionTable", "CreatePartitionAndFormat", "ttssa{sv}sa{sv}", "0", "0", "", "", "0", fs, *how)


def do_storage(c, what):
    if what == "format":
        return make_anew(c)
    if what == "mount":
        parts = [p for d in storage()["disks"] for p in d["parts"]]
        p = next((p for p in parts if p["path"] == c["path"]), None)
        if not p or p["own"]:
            raise Trouble("the system lives there")
        run("udisksctl", "mount" if c["on"] else "unmount", "-b", p["path"])
    elif what == "eject":
        d = next((d for d in storage()["disks"] if d["path"] == c["path"]), None)
        if not d or not d["out"] or any(p["own"] for p in d["parts"]):
            raise Trouble("this disk stays in")
        for p in d["parts"]:
            if p["at"]:
                run("udisksctl", "unmount", "-b", p["path"])
        run("udisksctl", "power-off", "-b", d["path"])
    elif what == "clean":
        if c["what"] == "trash":
            for part in ("files", "info", "expunged"):
                empty(DATA / "Trash" / part)
            (DATA / "Trash/directorysizes").unlink(missing_ok=True)
        elif c["what"] == "thumbnails":
            empty(CACHE / "thumbnails")
        elif c["what"] == "packages":
            run("pkexec", "paccache", "-rk2")
        elif c["what"] == "journal":
            run("pkexec", "journalctl", "--vacuum-size=200M")


# ─── autostart ───
def desktop(path):
    p = configparser.RawConfigParser(strict=False, delimiters=("=",))
    p.optionxform = str
    try:
        p.read_string(path.read_text(errors="replace"))
        return dict(p["Desktop Entry"])
    except (OSError, KeyError, configparser.Error):
        return {}


def starts():
    """the entries of xdg autostart, those of the user over those of the system"""
    seen = {}
    here = {x.lower() for x in os.environ.get("XDG_CURRENT_DESKTOP", "").split(":")}
    for d in [CONFIG / "autostart", Path("/etc/xdg/autostart")]:
        for f in sorted(d.glob("*.desktop")) if d.is_dir() else []:
            if f.name in seen:
                continue
            e = desktop(f)
            split = lambda k: {x.lower() for x in e.get(k, "").split(";") if x}
            # not for this desktop: those would never start here
            if split("OnlyShowIn") and not split("OnlyShowIn") & here or split("NotShowIn") & here:
                continue
            seen[f.name] = (f, e)
    return seen


def autostart():
    rows = []
    for id, (f, e) in starts().items():
        mine = f.parent == CONFIG / "autostart"
        name = e.get("Name")
        system = Path("/etc/xdg/autostart") / id
        if not name and system.is_file():
            name = desktop(system).get("Name")
        rows.append({"id": id, "name": name or id.removesuffix(".desktop"), "detail": e.get("Comment") or e.get("Exec", ""), "icon": e.get("Icon", ""), "on": e.get("Hidden") != "true" and e.get("X-GNOME-Autostart-enabled") != "false", "mine": mine and not system.is_file()})
    return {"rows": sorted(rows, key=lambda r: (not r["mine"], r["name"].lower()))}


def do_autostart(c, what):
    own = CONFIG / "autostart"
    id = c["id"]
    if "/" in id or not id.endswith(".desktop"):
        raise Trouble("there is no such program")
    if id not in starts():
        raise Trouble("there is no such program")
    f, e = starts()[id]
    system = Path("/etc/xdg/autostart") / id
    if c["on"]:
        if system.is_file() and f.parent == own:
            f.unlink()          # the entry of the system counts again
        else:
            f.write_text(re.sub(r"^(Hidden|X-GNOME-Autostart-enabled)=.*\n?", "", f.read_text(), flags=re.M))
    else:
        own.mkdir(parents=True, exist_ok=True)
        text = re.sub(r"^Hidden=.*\n?", "", f.read_text(), flags=re.M)
        (own / id).write_text(re.sub(r"^\[Desktop Entry\]\s*$", "[Desktop Entry]\nHidden=true", text, count=1, flags=re.M))


# ─── services ───
# without these the session or the computer is gone
HOLD = re.compile(r"^(dbus|systemd-(logind|journald|udevd|resolved)|greetd|gdm|sddm|lightdm|display-manager|polkit|user@|NetworkManager|init|sysinit|xdg-desktop-portal|niri|gnome-shell|org\.gnome\.Shell|plasma-(kwin|plasmashell)|wayland-wm|pipewire|wireplumber)")


def services():
    rows = []
    for scope in ("system", "user"):
        flag = ["--user"] if scope == "user" else []
        files = {}
        for l in out("systemctl", *flag, "list-unit-files", "--type=service,timer,socket", "--no-legend", "--plain").splitlines():
            p = l.split()
            if len(p) > 1 and "@." not in p[0] and p[1] in ("enabled", "disabled", "enabled-runtime"):
                files[p[0]] = p[1]
        try:
            units = json.loads(out("systemctl", *flag, "list-units", "--all", "--type=service,timer,socket", "--output=json") or "[]")
        except ValueError:
            units = []
        live = {u["unit"]: u for u in units}
        for n in {*files, *(u for u, x in live.items() if x["active"] == "failed" or x["active"] == "active" and u.endswith(".service") and x["load"] == "loaded")}:
            if n.startswith("app-") and scope == "user" and n not in files or re.match(r"(run-|user@|user-runtime|getty@|modprobe@|dbus-:|systemd-(fsck|cryptsetup))", n):
                continue
            u = live.get(n, {})
            rows.append({"id": scope + "/" + n, "unit": n, "scope": scope, "about": u.get("description") or "", "state": u.get("active", "inactive"), "sub": u.get("sub", ""), "on": files.get(n, "").startswith("enabled"), "can": n in files, "hold": bool(HOLD.match(n))})
    rows.sort(key=lambda r: (r["state"] != "failed", r["state"] != "active", r["unit"].lower()))
    return {"rows": rows}


def do_services(c, what):
    row = next((r for r in services()["rows"] if r["id"] == c["id"]), None)
    act = c["act"]
    if not row or act not in ("start", "stop", "restart", "enable", "disable"):
        raise Trouble("there is no such service")
    if row["hold"] and act in ("stop", "disable", "restart"):
        raise Trouble("the session does not live without it")
    run("systemctl", *(["--user"] if row["scope"] == "user" else []), act, row["unit"])


READ = {f.__name__: f for f in (storage, autostart, services)}
DO = {"mount": do_storage, "eject": do_storage, "format": do_storage, "clean": do_storage, "start-set": do_autostart, "service": do_services}

if sys.argv[1:] == ["do"]:
    try:
        order = json.load(sys.stdin)
        what = order["do"]
        work = DO.get(what)
        if not work:
            raise Trouble("no such order")
        work(order, what)
        print("{}")
    except Trouble as e:
        print(json.dumps({"error": str(e)}, ensure_ascii=False))
    except (KeyError, ValueError, TypeError, OSError) as e:
        print(json.dumps({"error": f"it did not work: {e if isinstance(e, OSError) else type(e).__name__}"}, ensure_ascii=False))
elif len(sys.argv) == 2 and sys.argv[1] in READ:
    print(json.dumps(READ[sys.argv[1]](), ensure_ascii=False))
else:
    sys.exit(__doc__)
