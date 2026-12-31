# Changelog

The format is that of [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), the versions follow
[Semantic Versioning](https://semver.org).

## [Unreleased]

## [0.1.0] - 2026-12-31

The first version of Reef. The programs were a part of the author's dotfiles before; here they are on their own.

### Added

- Thirteen programs: Burrow (files), Pearl (photos), Siren (player), Logbook (books), Ballast (disks), Sonar (system
  monitor), Cove (software), Inkling (notes), Abacus (calculator), Tide (clock), Periscope (camera), Scrimshaw (fonts)
  and Cuttle (colour picker).
- Cuttle takes the colour of any dot of the screen under a magnifying glass, writes it in twelve ways, keeps palettes and
  checks contrast by WCAG. `reef-cuttle --copy` picks without a window, for a key of the compositor.
- Inkling has links between notes, a graph, tags, plugins, and keeps notes in step with other machines by git.
- Two libraries: `coral` for what all of them share, `anchor` for those that manage the system.
- Light and dark colours of their own that follow the desktop, and `~/.config/reef/theme.json` to change them.
- Windows can be resized by their edges on desktops that leave this to the program.
- Menu entries, icons, a systemd service for Burrow, an install script and a PKGBUILD.

### Changed

For those who used the programs before Reef:

- `shell-apps` is split: `shell-apps notes` is now `reef-inkling`, and so on. The menu shows the new names, with the
  function as the generic name.
- Settings and data are copied from the old places on the first start, the old files stay.
- The shell of the dotfiles is optional: the button to its hub, its list of updates and its wallpaper command appear only
  where they exist.
- Cove works with `yay` as well as `paru`, and on systems that have flatpak but no pacman.
- Siren takes subtitles in the language of the system, then English. Copied settings keep Russian first.
- The sample text of Scrimshaw is an English pangram; type your own to see other letters.

[Unreleased]: https://github.com/flxxxxddd/reef/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/flxxxxddd/reef/releases/tag/v0.1.0
