//! What the programs ask of the system itself. Two small scripts are inside the program and are run by the interpreter that is
//! there anyway, so nothing has to be installed beside it: `system.py` (disks, autostart, services) and `updates.sh`
use std::path::PathBuf;

use coral::store;
use coral::win::told_by;
use serde_json::Value;

const SYSTEM: &str = include_str!("system.py");
const UPDATES: &str = include_str!("updates.sh");

/// `storage`, `autostart` or `services`, as json. Reading changes nothing
pub fn read(what: &str) -> Result<Value, String> {
    serde_json::from_str(&told_by("python3", &["-I", "-c", SYSTEM, what], "")?)
        .map_err(|e| e.to_string())
}

/// `{ "do": …, … }`: one change. The script looks at the system again before it touches anything
pub fn order(o: &Value) -> Result<(), String> {
    let t = told_by("python3", &["-I", "-c", SYSTEM, "do"], &o.to_string())?;
    match serde_json::from_str::<Value>(&t)
        .ok()
        .and_then(|v| v["error"].as_str().map(str::to_string))
    {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// Who looks for updates. A desktop shell of the dotfiles counts them too: then its script and its list are used, so that
/// both show the same number
pub struct Updates {
    script: Option<PathBuf>,
    pub news: PathBuf,
}

impl Updates {
    pub fn find() -> Updates {
        let p = store::config_home().join("quickshell/shell/plugins/updates/updates.sh");
        if p.is_file() {
            Updates {
                script: Some(p),
                news: store::state_home().join("qs-updates.json"),
            }
        } else {
            Updates {
                script: None,
                news: store::state_dir("cove").join("updates.json"),
            }
        }
    }

    /// the command for `check`, `recount` or `upgrade`; the last one wants a terminal
    pub fn command(&self, what: &str) -> Vec<String> {
        match &self.script {
            Some(p) => vec!["bash".into(), p.display().to_string(), what.into()],
            None => vec![
                "env".into(),
                format!("REEF_NEWS={}", self.news.display()),
                "bash".into(),
                "-c".into(),
                UPDATES.into(),
                "updates".into(),
                what.into(),
            ],
        }
    }

    pub fn run(&self, what: &str) -> Result<(), String> {
        let c = self.command(what);
        told_by(
            &c[0],
            &c[1..].iter().map(String::as_str).collect::<Vec<_>>(),
            "",
        )
        .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_and_refuses() {
        coral::testing::tree("anchor");
        assert!(read("storage").unwrap()["disks"].is_array());
        assert!(read("autostart").unwrap()["rows"].is_array());
        assert!(read("users").is_err());
        // orders that name nothing real end before anything is touched
        assert_eq!(
            order(&json!({ "do": "dance" })),
            Err("no such order".into())
        );
        assert_eq!(
            order(&json!({ "do": "mount", "path": "/dev/none9", "on": true })),
            Err("the system lives there".into())
        );
        assert_eq!(
            order(&json!({ "do": "eject", "path": "/dev/none9" })),
            Err("this disk stays in".into())
        );
        assert_eq!(
            order(&json!({ "do": "service", "id": "user/none-such.service", "act": "start" })),
            Err("there is no such service".into())
        );
        assert_eq!(
            order(&json!({ "do": "start-set", "id": "../x.desktop", "on": false })),
            Err("there is no such program".into())
        );
        let f = json!({ "do": "format", "path": "/dev/none9", "disk": "/dev/none9", "size": 1, "serial": "", "name": "x", "whole": true, "fs": "ext4", "label": "" });
        assert_eq!(
            order(&f),
            Err("another disk is there now, look again".into())
        );
    }

    #[test]
    fn autostart_goes_off_and_on() {
        let d = coral::testing::tree("start")
            .with_file_name("config")
            .join("autostart");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(
            d.join("a.desktop"),
            "[Desktop Entry]\nType=Application\nName=A\nExec=a %U\n",
        )
        .unwrap();
        let on = || {
            read("autostart").unwrap()["rows"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["id"] == "a.desktop")
                .unwrap()["on"]
                == true
        };
        assert!(on());
        order(&json!({ "do": "start-set", "id": "a.desktop", "on": false })).unwrap();
        assert!(!on());
        order(&json!({ "do": "start-set", "id": "a.desktop", "on": true })).unwrap();
        assert!(
            on() && std::fs::read_to_string(d.join("a.desktop"))
                .unwrap()
                .contains("Exec=a %U")
        );
    }

    #[test]
    fn the_scripts_can_be_read() {
        told_by("bash", &["-n", "-c", UPDATES], "").unwrap();
        coral::testing::tree("updates");
        let u = Updates::find();
        assert!(u.script.is_none() && u.news.ends_with("reef/cove/updates.json"));
        assert!(u.run("dance").is_err());
    }
}
