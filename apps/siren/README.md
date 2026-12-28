<img src="../../packaging/icons/cloud.cyka.reef.siren.svg" width="64" align="right" alt="">

# Siren

**Player.** Films and music, with mpv as the engine.

- one window: a second file goes to the player that runs
- a song brings the others of its folder; cover, wave and list
- a long film goes on where it was left
- subtitles, chapters, sound tracks, speed; files can be dropped on the window
- addresses from the clipboard, by yt-dlp
- media keys and the media controls of the desktop, over MPRIS

![Siren](../../assets/screenshots/siren.png)

## Use

```text
reef-siren [FILE or ADDRESS...]
```

| Key | |
|:--|:--|
| `space` | play, pause |
| `←` `→`, with `shift` | 5 seconds, a minute |
| `0` … `9` | a part of the whole |
| `n`, `p` | next, previous |
| `↑` `↓`, `m` | volume, silent |
| `[` `]`, `backspace` | slower, faster, usual speed |
| `c` | next subtitles |
| `.` `,` | one frame forward, back |
| `s` | keep the frame as a picture |
| `r`, `l`, `f` | repeat, list, whole screen |
| `ctrl + v` | open the address in the clipboard |

## Good to know

Subtitles are chosen in the language of the system, then English. `subtitles` in `~/.local/state/reef/siren/memory.json` changes the order, for example `"de,en,eng"`.

Siren links to libmpv; what that means for binaries is in [THIRD-PARTY.md](../../THIRD-PARTY.md#mpv).

What it needs: [docs/install.md](../../docs/install.md#what-it-needs) · Colours: [docs/theming.md](../../docs/theming.md) · [All programs](../../README.md)
