<img src="../../packaging/icons/cloud.cyka.reef.burrow.svg" width="64" align="right" alt="">

# Burrow

**Files.** The file manager, and the open and save dialogs of other programs.

- grid, list, columns and tree; tabs; two sides next to each other
- quick look with `space`: pictures, films, pdf, text with colours
- search by name and inside of files, with words like `kind:picture`, `ext:pdf`, `size:>10m`, `date:<7d`
- undo for copying, moving, renaming and the trash
- rename many files by a pattern
- archives (zip, 7z, rar, tar, iso, deb and others) open like folders
- disks and sticks, servers (`smb://`, `sftp://`), phones, devices of a tailnet
- tags, colours of folders, details of a file, a list of what is going on

![Burrow](../../assets/screenshots/burrow.png)

## Use

```text
reef-burrow [FOLDER or FILE...]   a window; the running program opens it when there is one
reef-burrow --select FILE...      the folder of the files, with them chosen
reef-burrow --daemon              wait for others
```

| Key | |
|:--|:--|
| `f1` | all keys |
| `ctrl + k` | all commands |
| `space` | quick look |
| `ctrl + 1` … `4` | grid, list, columns, tree |
| `f3` | two sides |
| `ctrl + f`, `ctrl + shift + f` | search by name, inside of files |
| `f2` | rename |
| `ctrl + z` | undo |
| `ctrl + ,` | settings |

## Good to know

How to make it the default, run it as a service and use its dialogs: [docs/install.md](../../docs/install.md#make-it-the-default).

Settings are in `~/.config/reef/burrow/settings.json`, places and sizes in `~/.local/state/reef/burrow`.

What it needs: [docs/install.md](../../docs/install.md#what-it-needs) · Colours: [docs/theming.md](../../docs/theming.md) · [All programs](../../README.md)
