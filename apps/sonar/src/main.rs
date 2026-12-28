//! Sonar: what runs, how hard the computer works, what starts by itself
mod tasks;
#[cfg(test)]
mod walk;

use coral::{app, store};

fn main() {
    app::args("reef-sonar   what runs and how hard the computer works");
    store::adopt(
        &store::state_home().join("shell-apps/monitor-window.json"),
        &store::state_dir("sonar").join("window.json"),
    );
    app::run("sonar", 940., 720., tasks::Tasks::new)
}
