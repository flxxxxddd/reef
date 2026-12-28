<img src="../../packaging/icons/cloud.cyka.reef.cove.svg" width="64" align="right" alt="">

# Cove

**Software.** Programs from pacman, the AUR and Flathub in one place.

- a catalog by kinds, with pictures and descriptions
- what is installed, and removing it
- updates of all three in one list
- older versions that are still on the disk, to go back

## Use

```text
reef-cove [WORDS]              look for a program
reef-cove --show NAME          the page of one program
reef-cove --tab discover | installed | updates
reef-cove --kind KIND          a shelf, for example games
reef-cove --flatpak            only what comes from flathub
```

| Key | |
|:--|:--|
| `1` `2` `3` | discover, installed, updates |
| `ctrl + f` or `/` | search |
| `esc` | back |

## Good to know

Cove needs pacman or flatpak. The AUR is there when `paru` or `yay` is installed. On systems with other package managers it shows Flathub only.

Installing asks for the password through polkit. The AUR holds packages of users: read what they do before you install one.

What it needs: [docs/install.md](../../docs/install.md#what-it-needs) · Colours: [docs/theming.md](../../docs/theming.md) · [All programs](../../README.md)
