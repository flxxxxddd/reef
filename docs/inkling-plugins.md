# Plugins for Inkling

A plugin is a folder with two files:

```text
~/.config/reef/inkling/plugins/NAME/
    plugin.json     what it is
    main.rhai       what it does
```

```json
{
  "name": "Hello",
  "about": "One line about it.",
  "version": "1",
  "icon": "note"
}
```

Only `name` has to be there. `icon` is the name of a file in [crates/coral/icons](../crates/coral/icons) without `.svg`.

The language is [Rhai](https://rhai.rs/book). After a change press "read them again" on the page with the plugins. What a
script prints goes to the standard error of `reef-inkling`. To share a plugin, put both files into the root of a git
repository. Those that come with Inkling are in [apps/inkling/plugins](../apps/inkling/plugins) and make good examples.

## What Inkling calls

All of these are optional.

```rust
// the lines in the palette, ctrl k
fn commands() {
    [ #{ id: "count", title: "Count the notes", icon: "hash", keys: "ctrl-shift-u", arg: 1 } ]
}

// one of them was chosen; arg is what stands above, or ()
fn run(id, arg) {
    say(`there are ${notes().len()} notes`);
}

// beside the note
fn panel() {
    [ #{ title: "New", rows: [
        #{ text: "opens a note", note: "Daily/2026-01-01", line: 3 },
        #{ text: "runs a command", about: "small words", depth: 1, run: "count", arg: 1 },
    ] } ]
}

// a note was written
fn on_save(path) {}
```

`commands` and `panel` are called often: when a note is opened or written. The keys of Inkling itself come first.

## What a script can read

A note is called by its path in the folder without `.md`, or only by its name, as in a link.

| | |
|:--|:--|
| `notes()` | all notes: `name`, `path`, `changed` (seconds), `tags` |
| `note()` | the open one, with its `text`, or `()` |
| `selection()` | the text that is picked in it |
| `text(note)`, `exists(note)` | |
| `search(words)` | the notes with these words in them |
| `links(note)` | where it leads |
| `backlinks(note)` | what leads to it: `path`, `line`, `text` |
| `tasks()` | all boxes: `text`, `done`, `note`, `path`, `line` |
| `headings(text)` | `depth`, `text`, `line` |
| `date(format)`, `date(format, days)` | today, or that many days from now, as in `strftime` |
| `recall(key)` | what it has remembered, or `()` |

Lines are counted from 0.

## What it can want

Nothing happens at once: the window does all of it when the call is over. When the script fails, nothing is done.

| | |
|:--|:--|
| `say(text)`, `warn(text)` | a few words at the bottom |
| `open(note)`, `open(note, line)` | not in `on_save` |
| `create(note, text)` | a new note; an old one is not touched |
| `write(note, text)` | the same, and over a note that this plugin has made |
| `append(note, text)` | at the end of any note |
| `insert(text)` | where one writes |
| `replace_all(text)` | all of the open note; ctrl z takes it back |
| `remember(key, value)` | for the next time |

## The box it lives in

There are no functions for files, the network or programs, and no `eval` or `import`. A call has a second and a half,
strings end at 4 MB, lists at 100 000 entries, and one call may want a hundred things. Still, a plugin reads all your notes
and can append to them: turn on what you trust.
