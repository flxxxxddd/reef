<div align="center">

<img src="assets/banner.svg" alt="Reef" width="820">

**Thirteen small desktop programs for Wayland that belong together.**<br>
Files, photos, films, books, notes and the rest, in Rust and [GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui).

[Programs](#programs) · [Install](#install) · [Documentation](#documentation) · [Status](#status) · [License](#license)

</div>

They share one library, so they look, move and answer to keys in the same way. They follow the light or dark mode of the
desktop, and one small file changes the colours of all of them. None of them needs the others.

## Programs

| | Name | What it is | |
|:--:|:--|:--|:--|
| <img src="packaging/icons/cloud.cyka.reef.burrow.svg" width="36" alt=""> | [**Burrow**](apps/burrow) | Files | folders, archives, disks and servers, with quick look, search and undo |
| <img src="packaging/icons/cloud.cyka.reef.pearl.svg" width="36" alt=""> | [**Pearl**](apps/pearl) | Photos | look at pictures, crop them, draw on them, save them in other formats |
| <img src="packaging/icons/cloud.cyka.reef.siren.svg" width="36" alt=""> | [**Siren**](apps/siren) | Player | films and music, played by mpv |
| <img src="packaging/icons/cloud.cyka.reef.logbook.svg" width="36" alt=""> | [**Logbook**](apps/logbook) | Books | PDF, EPUB and FB2, with marks, search and dark pages |
| <img src="packaging/icons/cloud.cyka.reef.ballast.svg" width="36" alt=""> | [**Ballast**](apps/ballast) | Disks | a map of what takes the room, cleaning, formatting, snapshots |
| <img src="packaging/icons/cloud.cyka.reef.sonar.svg" width="36" alt=""> | [**Sonar**](apps/sonar) | System monitor | programs, load, autostart and services |
| <img src="packaging/icons/cloud.cyka.reef.cove.svg" width="36" alt=""> | [**Cove**](apps/cove) | Software | pacman, the AUR and Flathub in one place |
| <img src="packaging/icons/cloud.cyka.reef.inkling.svg" width="36" alt=""> | [**Inkling**](apps/inkling) | Notes | markdown notes with links, a graph, plugins and sync |
| <img src="packaging/icons/cloud.cyka.reef.abacus.svg" width="36" alt=""> | [**Abacus**](apps/abacus) | Calculator | numbers, units and money: `100 usd to eur` |
| <img src="packaging/icons/cloud.cyka.reef.tide.svg" width="36" alt=""> | [**Tide**](apps/tide) | Clock | cities, alarms, a timer and a stopwatch |
| <img src="packaging/icons/cloud.cyka.reef.periscope.svg" width="36" alt=""> | [**Periscope**](apps/periscope) | Camera | pictures and films |
| <img src="packaging/icons/cloud.cyka.reef.scrimshaw.svg" width="36" alt=""> | [**Scrimshaw**](apps/scrimshaw) | Fonts | look at fonts, install and remove them |
| <img src="packaging/icons/cloud.cyka.reef.cuttle.svg" width="36" alt=""> | [**Cuttle**](apps/cuttle) | Colour picker | any dot of the screen, palettes and contrast |

## Screenshots

| Burrow | Pearl |
|:--:|:--:|
| ![Burrow, the file manager](assets/screenshots/burrow.png) | ![Pearl, the photo viewer](assets/screenshots/pearl.png) |
| **Siren** | **Logbook** |
| ![Siren, the player](assets/screenshots/siren.png) | ![Logbook, the reader](assets/screenshots/logbook.png) |
| **Cuttle** | **Cuttle, picking** |
| ![Cuttle, the colour picker](assets/screenshots/cuttle.png) | ![Cuttle with its magnifying glass](assets/screenshots/cuttle-picking.png) |

<div align="center">
<img src="assets/screenshots/inkling.png" alt="Inkling, the notes" height="300">
<img src="assets/screenshots/tide.png" alt="Tide, the clock" height="300">
<img src="assets/screenshots/abacus.png" alt="Abacus, the calculator" height="300">
</div>

They show the dark colours that Reef has on its own, without a desktop shell.

## Install

On Arch Linux, with the [needed packages](docs/install.md#what-it-needs) there:

```sh
git clone https://github.com/flxxxxddd/reef.git
cd reef
just install        # builds, then installs into ~/.local
```

The binaries are named `reef-burrow`, `reef-pearl` and so on; the menu shows the names above. Nothing becomes a default
until you say so. [docs/install.md](docs/install.md) has the list of requirements, the PKGBUILD, defaults, the dialogs of
Burrow, and how to take everything away again.

## Build

```sh
cargo build --release --locked    # all of them, into target/release
just run tide                     # one of them, from the sources
just check                        # formatting, clippy and tests
```

It takes Rust 1.95 or newer.

## Documentation

| | |
|:--|:--|
| [Install](docs/install.md) | requirements, packages, defaults, where things are kept |
| [Theming](docs/theming.md) | colours, corners, fonts, and how a desktop shell can set them |
| [Architecture](docs/architecture.md) | the crates and how a program is put together |
| [Adding an app](docs/adding-an-app.md) | from an empty folder to the menu |
| [Plugins for Inkling](docs/inkling-plugins.md) | what a script can read and what it can want |
| [Contributing](CONTRIBUTING.md) | how to check a change, rules for code and commits |
| [Changelog](CHANGELOG.md) | what is new |

## Status

Version 0.1, the first release. The programs are in daily use on one Arch-based machine with
[niri](https://github.com/YaLTeR/niri); other compositors and distributions are little tested. Settings and file formats
may still change, and the changelog will say so.

The interface is in English.

## License

[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your choice. Icons, libraries and mpv have licenses of their own,
see [THIRD-PARTY.md](THIRD-PARTY.md). Siren links to libmpv, which most distributions build under the GPL.
