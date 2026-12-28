//! Inkling: short notes in plain files of markdown
mod notes;
#[cfg(test)]
mod walk;

use coral::{app, model, store};

const HELP: &str =
    "reef-inkling [--new] [FOLDER]   the notes of a folder; --new begins an empty one";

fn main() {
    let args = app::args(HELP);
    let new = args.iter().any(|a| a == "--new");
    let dir = args
        .iter()
        .find(|a| !a.starts_with("--"))
        .map(|a| model::expand(a));
    let (old, own) = (
        store::state_home().join("shell-apps"),
        store::state_dir("inkling"),
    );
    store::adopt(&old.join("notes.json"), &own.join("notes.json"));
    store::adopt(&old.join("notes-window.json"), &own.join("window.json"));
    app::run("inkling", 960., 700., move |w, cx| {
        notes::Notes::new(dir, new, w, cx)
    })
}
