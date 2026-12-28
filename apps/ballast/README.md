<img src="../../packaging/icons/cloud.cyka.reef.ballast.svg" width="64" align="right" alt="">

# Ballast

**Disks.** What takes the room, what can go, the disks and the snapshots.

- a map of a folder: the larger the rectangle, the more it takes
- folders of builds and caches that can be made again, to clear
- disks, partitions and their health; a partition or a stick can be formatted
- snapshots of snapper

## Use

```text
reef-ballast [FOLDER]
```

| Key | |
|:--|:--|
| `1` … `4` | the pages |
| `backspace` | the folder above, in the map |
| `r` | look again |

## Good to know

Formatting destroys data, so it is guarded: the name of the device has to be typed, and the check is done again right before the start. The system, anything that is mounted or in use, boot and recovery partitions are refused.

Disks are read by `system.py` of [anchor](../../crates/anchor) and need Python 3 and udisks2.

What it needs: [docs/install.md](../../docs/install.md#what-it-needs) · Colours: [docs/theming.md](../../docs/theming.md) · [All programs](../../README.md)
