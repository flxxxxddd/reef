<img src="../../packaging/icons/cloud.cyka.reef.inkling.svg" width="64" align="right" alt="">

# Inkling

**Notes.** Plain markdown files with links between them.

- one folder of `.md` files, nothing else: a vault of Obsidian works too
- `[[links]]`, what leads to a note, `#tags`, and a graph of all of it
- plugins: small scripts that see the notes and nothing else
- your other machines, by any git server; earlier versions of every note
- markdown is drawn while you write; written by itself, whole or not at all

![Inkling](../../assets/screenshots/inkling.png)

## Use

```text
reef-inkling                      the notes
reef-inkling --new                begin an empty one
reef-inkling FOLDER               the notes of another folder
reef-inkling NOTE.md              one note, with the folder it belongs to
reef-inkling --graph              begin with the graph
reef-inkling --sync [FOLDER]      bring the notes in step without a window
```

| Key | |
|:--|:--|
| `ctrl + k` | all commands, and every note by its name |
| `ctrl + n` | new note |
| `ctrl + f` or `ctrl + p` | search; `#tag` finds a tag |
| `ctrl + click` or `ctrl + enter` | follow the link under the pointer or the cursor |
| `ctrl + g` | the graph |
| `ctrl + l` | links beside the note |
| `ctrl + d` | the note of today |
| `ctrl + s` | write now |
| `ctrl + tab` | next note |

## Links

Type `[[` and a few letters, and the names that fit are offered. `[[name|other words]]`, `[[name#heading]]` and
`[words](file.md)` work as well. A link to a note that does not exist begins it when you follow it. When a note gets
another name, the links to it follow.

Beside a note stands what leads to it, where it leads, and its pictures. A picture from the clipboard is kept as a file
next to the note.

## The graph

![The graph](../../assets/screenshots/inkling-graph.png)

Drag the points and the background, zoom with the wheel, click a point to open it. A ring is a note that nobody has
written yet. "Near this note" leaves only what is two steps away.

## Plugins

Four come with Inkling: a note for every day, templates, the open tasks of all notes, and the contents of a note. The
page with the plugins turns them on and off and takes in others, from a folder or a git address. A new one stays off until
you turn it on.

They are written in [Rhai](https://rhai.rs). A script gets the notes and says what it wants; it can't open files, use the
network or start programs, and it is stopped when it takes too long. [How to write one](../../docs/inkling-plugins.md).

## Other machines

Make an empty private repository on any git server, and give its address to Inkling on every machine. From then on the
notes go there soon after you stop writing, and come from there every few minutes.

- Different changes in one note are put together. When the same lines were changed on two machines, both versions stay:
  the second one as `NAME (other version).md`. No note ever gets marks of a conflict in it.
- A note that was thrown away on one machine and changed on another stays.
- When most of the notes are gone at once, it asks before the other machines lose them too.
- Without an address the earlier versions are kept on this machine only.
- It uses the `git` of the system with your ssh keys or credential helper, and never asks for a password. The messages of
  the commits have the name of the machine in them. The server can read the notes.

Syncthing and the like work too: changes from outside are seen at once.

## Good to know

`reef-inkling --new` is made for a shortcut of the desktop. The folders of Obsidian are taken over on the first start.

What it needs: [docs/install.md](../../docs/install.md#what-it-needs) · Colours: [docs/theming.md](../../docs/theming.md) · [All programs](../../README.md)
