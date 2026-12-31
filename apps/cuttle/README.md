<img src="../../packaging/icons/cloud.cyka.reef.cuttle.svg" width="64" align="right" alt="">

# Cuttle

**Colour picker.** Colours from the screen, written in every way, with palettes and a contrast checker.

- the screen stands still, a magnifying glass goes with the pointer, and a click takes exactly that dot, on every screen
- hex, rgb, hsl, hsv, hwb, cmyk, oklch, oklab, lch, lab, xyz and vec3; a click copies one
- type or paste a colour in any of these forms, or change it with sliders
- the colours of late and your palettes stay; palettes can be copied as a list, for CSS and for GIMP
- lighter and darker ones, neighbours and opposites, made from the colour in OKLCH
- contrast of a text and its background by WCAG 2, and the nearest colour that passes

![Cuttle](../../assets/screenshots/cuttle.png)

## Use

```text
reef-cuttle [COLOUR]          the window, for example with '#ff7f50' or 'hsl(16 100% 66%)'
reef-cuttle --pick            choose a colour on the screen, then show it in the window
reef-cuttle --copy [FORMAT]   choose one, copy it and print it, without a window
```

A key of the compositor is the quickest way. For niri:

```kdl
Mod+Alt+C { spawn "reef-cuttle" "--copy"; }
```

`--copy` ends with 1 when nothing was chosen, so it is good for scripts too: `c=$(reef-cuttle --copy rgb) && echo "$c"`.

| Key | |
|:--|:--|
| `space` or `p` | pick from the screen |
| `c` | copy, in the format with the pin |
| `1` … `9`, `0` | copy the first ten formats of the list |
| `ctrl + v` | take the colour in the clipboard |
| `/` or `ctrl + l` | type a colour |
| `←`, `→` | back and forth in the colours of late |
| `k` | keep it in the palette with the heart |
| `x` | swap text and background |
| `tab` | next page |

## Picking

![The magnifying glass](../../assets/screenshots/cuttle-picking.png)

| | |
|:--|:--|
| click, `enter` | take the colour |
| `shift` + click | take it and go on |
| arrows, with `shift` ten at once | dot by dot |
| wheel, `+`, `-` | closer, farther |
| `esc`, right click | leave |

## Palettes and contrast

| Palettes | Contrast |
|:--:|:--:|
| ![Palettes](../../assets/screenshots/cuttle-palettes.png) | ![Contrast](../../assets/screenshots/cuttle-contrast.png) |

A right click on a format, a colour or the heart of a palette shows what else can be done with it. On the page with the
contrast the colour of the window is the text or the background, whichever is chosen, so picking and sliders work there
as well.

## Good to know

The magnifying glass wants a compositor with `wlr-screencopy` and `wlr-layer-shell`, such as niri, Sway or Hyprland. GNOME
and Plasma do not let programs copy the screen; there Cuttle asks the desktop, by
[xdg-desktop-portal](https://github.com/flatpak/xdg-desktop-portal), to pick in its own way.

Everything is sRGB with eight bits, as the screen gets it. A colour in OKLCH or Lab that no such screen can show becomes the
nearest one with the same hue and light. How much shines through (`#rrggbbaa`) is left out.

What it needs: [docs/install.md](../../docs/install.md#what-it-needs) · Colours: [docs/theming.md](../../docs/theming.md) · [All programs](../../README.md)
