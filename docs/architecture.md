# Architecture

Reef is one Cargo workspace: two libraries and thirteen programs. A program never depends on another program.

```mermaid
flowchart BT
    gpui([gpui])
    coral["<b>coral</b><br/>look, movement, widgets,<br/>files, storage, tests"]
    anchor["<b>anchor</b><br/>disks, services,<br/>autostart, updates"]
    coral --> gpui
    anchor --> coral

    subgraph own["programs with a window of their own making"]
        burrow
        pearl
        siren
    end
    subgraph small["programs in the common window"]
        logbook
        inkling
        abacus
        tide
        periscope
        scrimshaw
        cuttle
    end
    subgraph system["the same, and they manage the system"]
        ballast
        sonar
        cove
    end
    own --> coral
    small --> coral
    system --> coral
    system --> anchor
    siren --> mpv([libmpv])
```

An arrow means "depends on". `coral` and `anchor` are the names in the code; the packages are `reef-coral` and
`reef-anchor`, as every package and every binary of Reef begins with `reef-`.

## Folders

```text
crates/coral       the shared library
crates/anchor      what programs that manage the system share
apps/NAME          one program: Cargo.toml, README.md, src
packaging          menu entries, icons, D-Bus and systemd files, the portal, the PKGBUILD
scripts            install, tests in a home of their own, the check of commit messages
docs               you are here
```

## coral

| Module | What is in it |
|:--|:--|
| `app` | how a program starts: one window that remembers its size, its id, `--help` and `--version`; one window for all starts, when a program wants that |
| `win` | the common window: head, messages, questions, menu, keys |
| `kit` | pieces to draw with: buttons, rows, switches, icons |
| `input`, `area` | one line of text, and many lines with markdown |
| `menu` | the menu under the pointer |
| `motion` | values that go to a new place instead of jumping there |
| `theme` | colours, corners, fonts, and where they come from ([theming.md](theming.md)) |
| `model` | files: entries, kinds, sizes, order |
| `thumbs` | small pictures of files, made by a few threads and kept in `~/.cache/thumbnails` |
| `trash` | the trash of freedesktop |
| `store` | where things are kept, written whole or not at all; copying from older names |
| `desktop` | the other programs of the desktop: file manager, terminal, sound |
| `text` | words out of html, time as text |
| `testing` | a hand that presses real buttons in tests; only with the feature `test-support` |

## anchor

Ballast, Sonar and Cove need to know about disks, services, autostart and updates.

- `system.py` reads them and carries out orders, as json in and json out. `anchor::read` and `anchor::order` call it with
  `python3 -I`; it is built into the binary. What needs root goes through polkit with fixed commands.
- `updates.sh` counts the updates of pacman, the AUR and flatpak without root.

When the dotfiles that Reef comes from are installed, `anchor` uses their list of updates instead, so that the shell and
Cove show the same.

## How a program is put together

Take [scrimshaw](../apps/scrimshaw), one of the smallest:

```text
apps/scrimshaw/src/main.rs    reads the arguments, opens the window
apps/scrimshaw/src/fonts.rs   the state, what it can do, how it is drawn
apps/scrimshaw/src/walk.rs    a test that walks through the window
```

1. `main` reads the arguments with `app::args`, which also answers `--help` and `--version`.
2. `store::adopt` copies what an older version left under another name, once.
3. `app::run` starts GPUI, loads the theme, opens the window and calls the function that makes the state.
4. The state holds a `Core` and implements two traits. `Win` gives it a title, an icon, keys, messages and questions.
   `Render` draws it: a program puts its content into the frame of `coral::win`.
5. Slow work, such as reading files or running a tool, goes to a thread through `later`, and its result comes back to the
   window. Nothing slow runs while a frame is drawn.

Burrow, Pearl and Siren came first and draw their own frame. They are larger, so their code is split: `window.rs` or
`files.rs` knows and does, `view.rs` draws, `bus.rs` talks to D-Bus.

## Talking to the desktop

| Name | Who | What for |
|:--|:--|:--|
| `cloud.cyka.reef.Burrow` | Burrow | a second start opens a window in the program that runs |
| `org.freedesktop.FileManager1` | Burrow | "show in folder" of other programs |
| `org.freedesktop.impl.portal.desktop.reef` | Burrow | open and save dialogs |
| `cloud.cyka.reef.Siren` | Siren | a second file goes to the player that runs |
| `org.mpris.MediaPlayer2.reef_siren` | Siren | media keys and the media controls of the desktop |

Cove and Cuttle use a socket, `reef-cove.sock` and `reef-cuttle.sock` in `XDG_RUNTIME_DIR`, for the same purpose
(`app::elsewhere` and `app::listen` of coral). The other programs open a new window each time.

Cuttle copies the screen by `wlr-screencopy` and lays its magnifying glass over it by `wlr-layer-shell`. Where the
compositor has neither, it calls `PickColor` of `org.freedesktop.portal.Screenshot`.

The app id of a window is `cloud.cyka.reef.NAME`, the same as the name of its menu entry and icon.

## What a missing part means

Reef has to work on a desktop it knows nothing about. The rules in the code:

- a program is looked for with `desktop::which` before a button for it is shown, or its failure is told in words
- a file of a shell may be missing; then there is a default
- nothing asks for root at the start; an action that needs it goes through polkit

## Tests

`src/walk.rs` of each program opens its window without a screen and presses its buttons by name, on files in a temporary
folder. `coral::testing::tree` points `HOME` and the `XDG_*` variables there, and `scripts/test.sh` does the same once
more from the outside.

Two tests are ignored because they change the system: one formats a loop device, the other installs a flatpak. Run them
by hand, on a machine you do not mind.

## Environment variables

They are for tests and debugging:

| Variable | What |
|:--|:--|
| `REEF_ONE_TRASH` | only the trash of the home folder, not those of other disks |
| `REEF_CAMERA` | what ffmpeg reads instead of a camera |
| `REEF_STORAGE_ONLY` | the only device that Ballast may see |
| `REEF_PICK` | `portal`: Cuttle lets the desktop pick, also where it could do it itself |
