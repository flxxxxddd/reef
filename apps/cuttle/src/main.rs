//! Cuttle: takes colours from the screen, writes them down in every way and tells whether they can be read
mod colour;
mod kept;
mod names;
mod picker;
mod portal;
mod screen;
mod view;
#[cfg(test)]
mod walk;
mod window;

use std::process::{Command, ExitCode, Stdio};

use coral::app;

use colour::{Colour, FORMS, Form};
use window::Cuttle;

const HELP: &str =
    "reef-cuttle [COLOUR]          the window, for example with '#ff7f50' or 'hsl(16 100% 66%)'
reef-cuttle --pick            choose a colour on the screen, then show it in the window
reef-cuttle --copy [FORMAT]   choose one, copy it and print it, without a window
                              hex, rgb, hsl, hsv, cmyk, oklch, oklab, lch, lab, hwb, xyz or vec3";

fn main() -> ExitCode {
    let args = app::args(HELP);
    let first = args.first().map(String::as_str);
    if first == Some("--copy") {
        let form = match args.get(1) {
            None => kept::Settings::load().form,
            Some(n) => match Form::named(n) {
                Some(f) => f,
                None => {
                    let all = FORMS.map(|f| f.1).join(", ");
                    eprintln!("reef-cuttle: there is no format {n}, only {all}");
                    return ExitCode::from(2);
                }
            },
        };
        alone(move |v| {
            for c in v {
                kept::remember(*c)
            }
            let t: Vec<String> = v.iter().map(|c| c.write(form)).collect();
            println!("{}", t.join("\n"));
            outlive(&t.join("\n"));
            None
        });
        return ExitCode::SUCCESS;
    }
    // a word that is no colour is told before a window opens
    let given = (first.is_some() && first != Some("--pick")).then(|| args.join(" "));
    let asked = match &given {
        Some(t) => match colour::read(t) {
            Some(c) => vec![c],
            None => {
                eprintln!("reef-cuttle: {t} is not a colour\n\n{HELP}");
                return ExitCode::from(2);
            }
        },
        None => vec![],
    };
    if app::elsewhere("cuttle", &args) {
        return ExitCode::SUCCESS;
    }
    if first == Some("--pick") {
        alone(|v| Some(v.to_vec()))
    } else {
        app::start(|cx| open(asked, cx))
    }
    ExitCode::SUCCESS
}

fn open(took: Vec<Colour>, cx: &mut gpui::App) {
    app::open(
        "cuttle",
        880.,
        690.,
        move |w, cx| {
            let mut s = Cuttle::new(took, w, cx);
            s.listen(cx);
            s
        },
        cx,
    )
}

/// The screen first, before there is any window. `then` gets what was chosen and says which colours a window should show;
/// with none of them this is the end
fn alone(then: impl FnOnce(&[Colour]) -> Option<Vec<Colour>> + 'static) {
    app::start(|cx| {
        cx.spawn(async move |cx| {
            let mut v = vec![];
            let r = picker::pick(cx, |t, _| v.push(t.colour)).await;
            if let Err(e) = r {
                eprintln!("reef-cuttle: {e}");
                std::process::exit(1)
            }
            // nothing chosen is not a success for a script that waits for a colour
            if v.is_empty() {
                std::process::exit(1)
            }
            match then(&v) {
                Some(v) => cx.update(|cx| open(v, cx)),
                None => std::process::exit(0),
            }
        })
        .detach()
    })
}

/// a clipboard on Wayland is empty when its program ends, so a tool that stays behind gets it
fn outlive(t: &str) {
    use std::io::Write;
    let r = Command::new("wl-copy")
        .stdin(Stdio::piped())
        // it would keep the pipe of whoever reads what we print
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .and_then(|mut p| {
            if let Some(mut i) = p.stdin.take() {
                i.write_all(t.as_bytes())?
            }
            p.wait()
        });
    if !r.is_ok_and(|s| s.success()) {
        eprintln!("reef-cuttle: not copied, that needs wl-copy of wl-clipboard")
    }
}
