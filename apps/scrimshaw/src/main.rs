//! Scrimshaw: how fonts look, which are here, and new ones
mod fonts;
#[cfg(test)]
mod walk;

use coral::{app, store};

const HELP: &str =
    "reef-scrimshaw [FONT]   a file to look at and to install, else what is installed";

fn main() {
    let font = app::paths(&app::args(HELP)).into_iter().next();
    store::adopt(
        &store::state_home().join("shell-apps/fonts-window.json"),
        &store::state_dir("scrimshaw").join("window.json"),
    );
    app::run("scrimshaw", 900., 760., move |w, cx| {
        fonts::Fonts::new(font, w, cx)
    })
}
