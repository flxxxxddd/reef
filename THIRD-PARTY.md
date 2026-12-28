# Third-party notices

The sources of Reef are under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your choice.
What was not written for Reef keeps its own license.

## In this repository

| What | Where | License |
|:--|:--|:--|
| [Tabler Icons](https://tabler.io/icons), copyright (c) 2020-2026 Paweł Kuna | `crates/coral/icons`, except `shape-*.svg`; the white marks in `packaging/icons` | [MIT](crates/coral/icons/LICENSE) |
| parts of `updates.sh`, by neverlane, from their dotfiles | `crates/anchor/src/updates.sh` | WTFPL |

The icons are built into every program, so the notice of Tabler goes with the binaries too: `scripts/install.sh` puts
this file and the licenses into `share/licenses/reef`.

## Rust crates

All of them come from crates.io and are listed in `Cargo.lock`. Nearly all are under MIT, Apache-2.0, BSD, ISC, Zlib or
Unicode-3.0. GPUI, which draws the windows, is under Apache-2.0.

These are not in that group:

- `option-ext` and `smartstring` (by way of `rhai`) are under MPL-2.0. They are used unchanged; their sources are on
  [crates.io](https://crates.io/crates/option-ext) ([smartstring](https://crates.io/crates/smartstring)).
- `cbindgen` (MPL-2.0) is a tool of the build, and `dwrote` (MPL-2.0) belongs to Windows. Neither ends up in a program
  for Linux.
- `notify` and `tiny-keccak` are under CC0-1.0, `xxhash-rust` under BSL-1.0.

Whoever hands out binaries has to pass the notices of the crates along.
[cargo-about](https://github.com/EmbarkStudios/cargo-about) can collect them.

## mpv

Siren plays with libmpv. Nothing of mpv is copied here: Siren declares the few functions it calls and links to the
`libmpv.so` of the system.

mpv is under GPL-2.0-or-later unless it was built without its GPL parts, and most distributions ship the GPL build. A
`reef-siren` binary that is handed out together with such a libmpv has to follow the GPL as a whole. Because some crates
are under Apache-2.0 only, that means GPL-3.0 or later. The source of Siren stays under MIT or Apache-2.0, and the other
programs do not link to mpv.

## Programs that are started

ffmpeg, poppler, ImageMagick, qalc, libarchive, 7-Zip and others are run as separate programs when they are installed.
They are not a part of Reef. The list is in [docs/install.md](docs/install.md#what-it-needs).
