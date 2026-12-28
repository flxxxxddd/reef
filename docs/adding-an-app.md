# Adding an app

This makes a program named `kelp` with one window and one button. [scrimshaw](../apps/scrimshaw) is a small real one to
look at next.

## 1. A name

From the sea, with a hint of what it does. The binary is `reef-NAME`, so it will hardly clash with another package, but
check that no well-known desktop program is called the same.

## 2. The crate

The workspace takes every folder in `apps`, so there is no list to change.

`apps/kelp/Cargo.toml`:

```toml
[package]
name = "reef-kelp"
description = "Counts leaves"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
repository.workspace = true
publish.workspace = true

[dependencies]
coral.workspace = true
gpui.workspace = true

[dev-dependencies]
coral = { workspace = true, features = ["test-support"] }
gpui = { workspace = true, features = ["test-support"] }
```

## 3. The window

`apps/kelp/src/main.rs`:

```rust
//! Kelp: counts leaves
mod leaves;
#[cfg(test)]
mod walk;

use coral::app;

fn main() {
    app::args("reef-kelp   counts leaves");
    app::run("kelp", 480., 360., leaves::Leaves::new)
}
```

`apps/kelp/src/leaves.rs`:

```rust
//! leaves: how many there are
use coral::kit::*;
use coral::win::*;
use gpui::prelude::*;
use gpui::*;

pub struct Leaves {
    core: Core<Leaves>,
    pub count: usize,
}

impl Win for Leaves {
    const TITLE: &'static str = "kelp";
    const ICON: &'static str = "plus";
    fn core(&mut self) -> &mut Core<Self> {
        &mut self.core
    }
    fn key(
        &mut self,
        k: &str,
        _m: Modifiers,
        typing: bool,
        _w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if k == "space" && !typing {
            self.more(cx);
            return true;
        }
        false
    }
}

impl Leaves {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Leaves {
        Leaves {
            core: Core::new(window, cx),
            count: 0,
        }
    }

    fn more(&mut self, cx: &mut Context<Self>) {
        self.count += 1;
        cx.notify()
    }
}

impl Render for Leaves {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = begin(self, window, cx);
        let body = div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(16.))
            .child(bold(self.count.to_string(), 46.))
            .child(
                button("more", "one more", true, false, &t)
                    .debug_selector(|| "more".into())
                    .on_click(cx.listener(|s, _, _, cx| s.more(cx))),
            );
        frame(self, "kelp", vec![], body, window, &t, cx)
    }
}
```

What to use from coral:

- `later` for everything that takes time: it runs on a thread, then its result comes to the window
- `told_by` to run a tool and get its words or its error; `coral::desktop::which` to see if it is there
- `self.say`, `self.wrong` and `self.ask` for messages and questions
- `coral::store` for what is kept: settings in `config_dir("kelp")`, the rest in `state_dir("kelp")`
- the colours of the theme `t`, never your own, and `t.ms(…)` for the length of a movement

## 4. A test

`apps/kelp/src/walk.rs`. `press` finds a button by its `debug_selector`:

```rust
//! walks through the window as a hand would
use core::prelude::v1::test;

use coral::testing::{press, tree, window};
use gpui::*;

#[gpui::test]
fn one_more(cx: &mut TestAppContext) {
    tree("kelp");
    let (k, cx) = window(cx, crate::leaves::Leaves::new);
    press(cx, "more");
    assert_eq!(k.read_with(cx, |k, _| k.count), 1);
}
```

A test never touches the real home, real disks or packages.

## 5. The menu

- `packaging/applications/cloud.cyka.reef.kelp.desktop`: copy one of the others. `Name` is the name, `GenericName` says
  in a plain word what it is.
- `packaging/icons/cloud.cyka.reef.kelp.svg`: copy one, change two colours and the mark.

`scripts/install.sh` takes both by itself.

## 6. The words

A `README.md` in the folder of the app, a line in the table of the main [README](../README.md), the tools it needs in
[install.md](install.md), and a line in [CHANGELOG.md](../CHANGELOG.md).

Then `just check`, and a commit such as `feat(kelp): count leaves`.
