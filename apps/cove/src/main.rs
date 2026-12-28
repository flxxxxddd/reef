//! Cove: programs from pacman, the AUR and Flathub; one window for all who ask for it
mod store;
#[cfg(test)]
mod walk;

use coral::{app, store as keep};

const HELP: &str = "reef-cove [WORDS]              look for a program
reef-cove --show NAME          the page of one program
reef-cove --tab discover | installed | updates
reef-cove --kind KIND          a shelf, for example games
reef-cove --flatpak            only what comes from flathub";

fn main() {
    let args = app::args(HELP);
    if store::elsewhere(&args) {
        return;
    }
    keep::adopt(
        &keep::state_home().join("shell-apps/store-window.json"),
        &keep::state_dir("cove").join("window.json"),
    );
    let q = store::want(&args);
    app::run("cove", 1060., 760., move |w, cx| {
        store::Store::new(q, w, cx)
    })
}
