<img src="../../packaging/icons/cloud.cyka.reef.tide.svg" width="64" align="right" alt="">

# Tide

**Clock.** Cities, alarms, a timer and a stopwatch.

- the time in the cities you choose
- alarms, once or on days of the week
- a timer and a stopwatch with laps
- alarms and the timer ring when the window is closed: systemd keeps them

![Tide](../../assets/screenshots/tide.png)

## Use

```text
reef-tide
reef-tide ring WHAT   the window that rings; systemd calls it
```

| Key | |
|:--|:--|
| `1` … `4` | cities, alarms, timer, stopwatch |
| `space` | start and stop |
| `l`, `r` | lap, from the beginning (stopwatch) |

## Good to know

Alarms are timers of the user in systemd, named `reef-alarm-N`. They do not wake a computer that sleeps.

What it needs: [docs/install.md](../../docs/install.md#what-it-needs) · Colours: [docs/theming.md](../../docs/theming.md) · [All programs](../../README.md)
