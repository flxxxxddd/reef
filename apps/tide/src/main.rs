//! Tide: a clock with cities, alarms, a timer and a stopwatch
mod clock;
#[cfg(test)]
mod walk;

use coral::{app, store};

const HELP: &str = "reef-tide             the clock
reef-tide ring WHAT   the window that rings: the number of an alarm, or timer";

fn main() {
    let args = app::args(HELP);
    let (old, own) = (
        store::state_home().join("shell-apps"),
        store::state_dir("tide"),
    );
    store::adopt(&old.join("clock-window.json"), &own.join("window.json"));
    if store::adopt(&old.join("clock.json"), &own.join("clock.json")) {
        clock::take_over();
    }
    if args.first().is_some_and(|a| a == "ring") {
        let what = args.get(1).cloned().unwrap_or("timer".into());
        return app::run("tide.alarm", 420., 360., move |w, cx| {
            clock::Ring::new(what, w, cx)
        });
    }
    app::run("tide", 560., 700., clock::Clock::new)
}
