//! Logbook: a reader for pdf, epub and fb2
mod book;
#[cfg(test)]
mod walk;

use coral::{app, store};

const HELP: &str = "reef-logbook [BOOK...]   books to open, else the shelf with what was read";

fn main() {
    let args = app::args(HELP);
    store::adopt(
        &store::state_home().join("shell-apps/books"),
        &store::state_dir("logbook").join("books"),
    );
    store::adopt(
        &store::state_home().join("shell-apps/books-window.json"),
        &store::state_dir("logbook").join("window.json"),
    );
    let books = app::paths(&args);
    app::run("logbook", 1080., 860., move |w, cx| {
        book::Books::new(books, w, cx)
    })
}
