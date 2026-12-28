//! Inkling: notes in plain files of markdown, with links between them
mod aside;
mod graph;
mod links;
mod notes;
mod pages;
mod palette;
mod plugins;
mod sync;
mod vault;
#[cfg(test)]
mod walk;

use std::path::{Path, PathBuf};

use coral::{app, model, store};

const HELP: &str = "\
reef-inkling [--new] [FOLDER | NOTE.md]   the notes of a folder; --new begins an empty one
reef-inkling --graph [FOLDER]             begin with the graph
reef-inkling --sync [FOLDER]              bring the notes in step without a window";

fn main() {
    let args = app::args(HELP);
    let has = |n: &str| args.iter().any(|a| a == n);
    let given = args
        .iter()
        .find(|a| !a.starts_with("--"))
        .map(|a| model::expand(a));
    let (old, own) = (
        store::state_home().join("shell-apps"),
        store::state_dir("inkling"),
    );
    store::adopt(&old.join("notes.json"), &own.join("notes.json"));
    store::adopt(&old.join("notes-window.json"), &own.join("window.json"));
    if has("--sync") {
        std::process::exit(step(given))
    }
    let mut begin = begin(given, has("--new"));
    if has("--graph") {
        begin.view = notes::View::Graph
    }
    app::run("inkling", 1120., 740., move |w, cx| {
        notes::Notes::new(begin, w, cx)
    })
}

/// a note opens with the folder it belongs to
fn begin(given: Option<PathBuf>, new: bool) -> notes::Start {
    let Some(p) = given.map(|p| std::path::absolute(&p).unwrap_or(p)) else {
        return notes::Start {
            new,
            ..Default::default()
        };
    };
    if !p.is_file() {
        return notes::Start {
            dir: Some(p),
            new,
            ..Default::default()
        };
    }
    let known = vault::Kept::read().folders();
    let dir = known
        .into_iter()
        .filter(|d| p.starts_with(d))
        .max_by_key(|d| d.components().count())
        // a folder that somebody keeps as a whole
        .or_else(|| {
            p.ancestors()
                .skip(1)
                .find(|d| d.join(".obsidian").is_dir() || d.join(".git").exists())
                .map(Path::to_path_buf)
        })
        .or_else(|| p.parent().map(Path::to_path_buf));
    notes::Start {
        dir,
        note: Some(p),
        new,
        ..Default::default()
    }
}

fn step(given: Option<PathBuf>) -> i32 {
    let mut dirs = vault::Kept::read().synced;
    if let Some(d) = given {
        dirs.retain(|x| *x == d);
        if dirs.is_empty() {
            eprintln!(
                "{}: not in step with anything, turn it on in the window",
                d.display()
            );
            return 1;
        }
    }
    let mut code = 0;
    for d in dirs {
        match sync::sync(&d, false) {
            Ok(x) => println!("{}: {} sent, {} came", d.display(), x.sent, x.got),
            Err(e) => {
                eprintln!("{}: {e}", d.display());
                code = 1
            }
        }
    }
    code
}
