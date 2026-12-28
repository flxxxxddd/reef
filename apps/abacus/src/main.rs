//! Abacus: a calculator that knows units and money
mod calc;
#[cfg(test)]
mod walk;

use coral::{app, store};

const HELP: &str = "reef-abacus [SUM...]   for example: reef-abacus 100 usd to eur";

fn main() {
    let args = app::args(HELP);
    let q = (!args.is_empty()).then(|| args.join(" "));
    let (old, own) = (
        store::state_home().join("shell-apps"),
        store::state_dir("abacus"),
    );
    store::adopt(&old.join("calculator.json"), &own.join("past.json"));
    store::adopt(
        &old.join("calculator-window.json"),
        &own.join("window.json"),
    );
    app::run("abacus", 400., 700., move |w, cx| calc::Calc::new(q, w, cx))
}
