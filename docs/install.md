# Install

## What it needs

Linux with Wayland and a graphics driver that has Vulkan or OpenGL ES. X11 is not supported.

To build: Rust 1.95 or newer, a C compiler, `pkg-config`, and the development files of `wayland`, `libxkbcommon`,
`fontconfig`, `freetype` and `libmpv`.

To run, each program looks for the tools below. When one is missing, only what depends on it does not work.

| Program | Needs | Uses when it is there |
|:--|:--|:--|
| all | a font such as Inter, Noto Sans or DejaVu Sans | `ffmpeg`, `poppler`, `imagemagick`, `librsvg` for small pictures of files |
| Burrow | | `libarchive` (`bsdtar`) and `7zip` for archives, `udisks2` for disks, `gvfs` for servers and phones, `wl-clipboard` |
| Pearl | | `imagemagick` for other formats, with `libheif` for avif and `libjxl` for jxl; `exiv2` for what the camera wrote down |
| Siren | `libmpv` | `ffmpeg` for the picture and the wave of a song, `yt-dlp` for addresses |
| Logbook | `poppler` for pdf, `libarchive` for epub | |
| Ballast | `python` 3, `udisks2` | `btrfs-progs`, `snapper`, `pacman` |
| Sonar | `python` 3, `systemd` | `nvidia-smi` |
| Cove | `pacman` or `flatpak` | `paru` or `yay` for the AUR, `expac`, `curl`, `jq` |
| Inkling | | `git` for other machines, earlier versions and plugins from an address |
| Abacus | `libqalculate` (`qalc`) | |
| Tide | `systemd`, which keeps alarms and timers | `pw-play` or `paplay` for the sound |
| Periscope | `ffmpeg` | |
| Scrimshaw | `fontconfig` | |
| Cuttle | a compositor with `wlr-screencopy` and `wlr-layer-shell`, or `xdg-desktop-portal` | `wl-clipboard` for `--copy` |

On Arch Linux:

```sh
sudo pacman -S --needed git rust just pkgconf wayland libxkbcommon fontconfig freetype2 mpv \
    ffmpeg poppler imagemagick libheif libjxl librsvg libarchive 7zip udisks2 gvfs wl-clipboard exiv2 python libqalculate jq expac
```

Reef is developed and used on Arch-based systems. On other distributions it should build with the same libraries, but
nobody has tried yet; reports are welcome.

## For one user

```sh
git clone https://github.com/flxxxxddd/reef.git
cd reef
just install
```

Without `just`: `cargo build --release --locked && scripts/install.sh install`.

It goes into `~/.local`, needs no root and changes no defaults. `~/.local/bin` has to be in `PATH`. The release build
uses link-time optimisation for thirteen programs, so it takes a while and wants a few gigabytes of memory.

One program alone: `cargo build --release --locked -p reef-tide`, then take `target/release/reef-tide`.

## As a package

[packaging/arch](../packaging/arch) has a PKGBUILD for Arch Linux:

```sh
cd packaging/arch
makepkg -si
```

Other packages can use the same script:

```sh
scripts/install.sh install --prefix /usr --destdir "$pkgdir"
```

## Make it the default

Nothing opens in Reef by itself. Choose what should:

```sh
xdg-mime default cloud.cyka.reef.burrow.desktop inode/directory
xdg-mime default cloud.cyka.reef.logbook.desktop application/pdf application/epub+zip
xdg-mime default cloud.cyka.reef.pearl.desktop image/png image/jpeg image/webp
xdg-mime default cloud.cyka.reef.siren.desktop video/mp4 video/x-matroska audio/mpeg audio/flac
```

All types that a program can open are in its file in [packaging/applications](../packaging/applications).

### Burrow as a service

```sh
systemctl --user daemon-reload
systemctl --user enable --now reef-burrow.service
```

It waits in the background, so windows open at once, and it answers as `org.freedesktop.FileManager1`: that is what
browsers call for "show in folder". When another file manager already has that name, Burrow leaves it alone.

### Open and save dialogs

Burrow can also draw the open and save dialogs of other programs, through
[xdg-desktop-portal](https://github.com/flatpak/xdg-desktop-portal). Say so in
`~/.config/xdg-desktop-portal/portals.conf`; when your desktop has a file of its own, such as `niri-portals.conf`, copy
that one from `/usr/share/xdg-desktop-portal` and add the line to it:

```ini
[preferred]
org.freedesktop.impl.portal.FileChooser=reef
```

Then restart the portal: `systemctl --user restart xdg-desktop-portal.service`.

## Take it away

```sh
systemctl --user disable --now reef-burrow.service   # if you turned it on
just uninstall
```

Settings and notes stay. They are in the folders below.

## Where things are kept

| Folder | What |
|:--|:--|
| `~/.config/reef` | `theme.json`, which you write, and `burrow/settings.json` |
| `~/.local/state/reef/NAME` | what a program remembers: the size of its window, reading positions, alarms, the past sums |
| `~/.cache/reef` | lists of updates and other things that can be fetched again |
| `~/.cache/thumbnails` | small pictures of files, shared with other programs |

Notes are markdown files in a folder that you choose, not in the state folder. The `XDG_*` variables are respected.

### Coming from the older programs

Before Reef these programs were a part of the author's dotfiles, under the names `shell-files`, `shell-photos`,
`shell-player` and `shell-apps`. On its first start each program copies what the older one kept: settings, places,
reading positions, marks, past sums, alarms. The old files stay where they were.

Alarms are the exception to "nothing is touched": systemd would ring for the old and for the new one, so Tide takes the
old timers over and turns them off.
