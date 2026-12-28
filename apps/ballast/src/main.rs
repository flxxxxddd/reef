//! Ballast: what takes the room, what can go, the disks and the snapshots
mod disks;
#[cfg(test)]
mod walk;

use coral::{app, store};

const HELP: &str = "reef-ballast [FOLDER]   what takes the room in it, else in the home folder";

fn main() {
    let at = app::paths(&app::args(HELP)).into_iter().next();
    store::adopt(
        &store::state_home().join("shell-apps/disks-window.json"),
        &store::state_dir("ballast").join("window.json"),
    );
    app::run("ballast", 1120., 740., move |w, cx| {
        disks::Disks::new(at, w, cx)
    })
}
