# Theming

All programs read the same colours, in `crates/coral/src/theme.rs`. From the strongest to the weakest:

1. `~/.config/reef/theme.json`, if you write one
2. the palette of a desktop shell, if there is one
3. Reef's own light and dark colours

Every value is looked up by itself, so a file with one line in it is fine. Programs that are open see a change at once.
Two things need a restart: fonts, and the very first file when `~/.config/reef` was not there yet.

## Your own file

```json
{
  "mode": "dark",
  "colors": {
    "bg": "#101820",
    "bgAlt": "#1a2530",
    "fg": "#e6eef5",
    "accent": "#5cc8d7",
    "accentFg": "#08222a",
    "muted": "#8fa3b3",
    "danger": "#ff6b61"
  },
  "radius": 18,
  "opacity": 1,
  "glass": false,
  "borders": true,
  "speed": 1,
  "font": "Inter",
  "mono": "JetBrains Mono"
}
```

| Key | What | Without it |
|:--|:--|:--|
| `mode` | `dark` or `light` | what the desktop prefers |
| `colors.bg`, `colors.bgAlt` | the window, and a card on it | a warm dark or light |
| `colors.fg`, `colors.muted` | text, and text that is less important | |
| `colors.accent`, `colors.accentFg` | what is chosen, and text on it | coral |
| `colors.danger` | what can not be taken back | red |
| `radius` | corners of the window, in pixels | 28 |
| `opacity` | of a window without glass, 0 to 1 | 1 |
| `glass` | thin panels; wants a compositor that blurs what is behind a window | false |
| `borders` | a line around the window | true |
| `speed` | how long movement takes: 0.5 is twice as fast | 1 |
| `font`, `mono` | the names of installed fonts | the first of a list that is installed |

Colours are `#rrggbb`. The colours of files and folders are made from the accent, so they fit whatever you choose.

Burrow has more on its settings page (`ctrl + ,`): movement, the air between files, corners, the colour of folders.

## From a desktop shell

A shell that makes its palette from the wallpaper can hand it to Reef. It writes two files; both are optional, and both
are watched:

| File | What Reef takes from it |
|:--|:--|
| `~/.local/state/rice/look.json` | `mode` and `colors`, with the same keys as above |
| `~/.local/state/quickshell-shell.json` | `glass`, `borders`, `opacity`, `radius`, `speed` |

The names come from the dotfiles that these programs were first made for. A
palette for the other mode is ignored when you set `mode` yourself.
