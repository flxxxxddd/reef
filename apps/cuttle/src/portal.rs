//! the way of the desktop itself, for those where a program may not copy the screen: org.freedesktop.portal.Screenshot
use std::collections::HashMap;

use futures::StreamExt;
use zbus::{OwnedVariant, Variant};

use crate::colour::Colour;

const BUS: &str = "org.freedesktop.portal.Desktop";
const AT: &str = "/org/freedesktop/portal/desktop";

/// somebody wants it this way even where the other one works
pub fn wanted() -> bool {
    std::env::var_os("REEF_PICK").is_some_and(|v| v == "portal")
}

/// what the desktop answered: 0 is a colour, 1 is a change of mind
fn answer(code: u32, said: HashMap<String, OwnedVariant>) -> Result<Option<Colour>, String> {
    match code {
        0 => said
            .get("color")
            .and_then(|v| <(f64, f64, f64)>::try_from(v.try_clone().ok()?).ok())
            .map(|(r, g, b)| Some(Colour([r, g, b].map(|x| x.clamp(0., 1.))).whole()))
            .ok_or_else(|| "the desktop gave no colour".into()),
        1 => Ok(None),
        _ => Err("the desktop gave no colour".into()),
    }
}

pub fn pick() -> Result<Option<Colour>, String> {
    let say = |e: zbus::Error| format!("the desktop can't pick a colour: {e}");
    futures::executor::block_on(async {
        let c = zbus::Connection::session().await.map_err(say)?;
        let me = c.unique_name().map(|n| n.to_string()).unwrap_or_default();
        let token = format!("cuttle{}", std::process::id());
        // the answer may come before the call is over, so it is waited for where it will be
        let at = format!(
            "{AT}/request/{}/{token}",
            me.trim_start_matches(':').replace('.', "_")
        );
        let r = zbus::Proxy::new(&c, BUS, at, "org.freedesktop.portal.Request")
            .await
            .map_err(say)?;
        let mut heard = r.receive_signal("Response").await.map_err(say)?;
        let mut o: HashMap<&str, Variant> = HashMap::new();
        o.insert("handle_token", token.as_str().into());
        c.call_method(
            Some(BUS),
            AT,
            Some("org.freedesktop.portal.Screenshot"),
            "PickColor",
            &("", o),
        )
        .await
        .map_err(say)?;
        let m = heard.next().await.ok_or("the desktop went away")?;
        let (code, said) = m
            .body()
            .deserialize::<(u32, HashMap<String, OwnedVariant>)>()
            .map_err(say)?;
        answer(code, said)
    })
}
