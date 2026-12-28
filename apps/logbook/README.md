<img src="../../packaging/icons/cloud.cyka.reef.logbook.svg" width="64" align="right" alt="">

# Logbook

**Books.** A reader for PDF, EPUB and FB2.

- several books in tabs, and a shelf of what was read
- a book opens where it was left
- search, contents, marks
- dark pages, also for pdf
- the text of a pdf can be chosen and copied

![Logbook](../../assets/screenshots/logbook.png)

## Use

```text
reef-logbook [BOOK...]
```

| Key | |
|:--|:--|
| `space`, `shift + space` | a page down, up |
| `←` `→` | turn the page |
| `ctrl + f`, `n`, `p` | search, next, previous |
| `h` | mark the chosen words, or keep the page |
| `b` | contents and marks |
| `d` | dark pages |
| `+` `-` `0` | larger, smaller, as it was |
| `f` | whole screen |

## Good to know

PDF pages are drawn by poppler, so it has to be installed. Positions and marks are in `~/.local/state/reef/logbook/books`.

What it needs: [docs/install.md](../../docs/install.md#what-it-needs) · Colours: [docs/theming.md](../../docs/theming.md) · [All programs](../../README.md)
