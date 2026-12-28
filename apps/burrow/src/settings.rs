//! what the user chose, and what is worth remembering between the starts
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::model::{GroupBy, SortBy, View, home};
pub use coral::store::{config_home, read, state_home, user_dir, write};
pub use coral::theme::HUES;

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
#[serde(default)]
pub struct Look {
    pub view: View,
    pub sort: SortBy,
    pub desc: bool,
    pub group: GroupBy,
    pub zoom: f32,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            view: View::Grid,
            sort: SortBy::Name,
            desc: false,
            group: GroupBy::None,
            zoom: 88.,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct Server {
    pub name: String,
    pub address: String,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Settings {
    pub look: Look,
    /// folders that keep a look of their own
    pub folders: BTreeMap<PathBuf, Look>,
    pub remember_folders: bool,
    pub hidden: bool,
    pub dirs_first: bool,
    pub previews: bool,
    pub single_click: bool,
    pub ask_trash: bool,
    pub ask_delete: bool,
    pub restore_tabs: bool,
    pub extensions: bool,
    pub inspector: bool,
    pub sidebar: bool,
    pub sidebar_width: f32,
    pub inspector_width: f32,
    pub terminal: String,
    pub places: Vec<PathBuf>,
    pub closed_groups: BTreeSet<String>,
    pub servers: Vec<Server>,
    pub tags: Vec<(String, f32)>,
    pub sounds_in_preview: bool,
    /// how it is drawn: air between things, round corners, movement (none, calm, lively)
    pub density: f32,
    pub corners: f32,
    pub motion: u8,
    pub status: bool,
    /// the colour of all folders (none: the accent), and of some of them
    pub folder_hue: Option<f32>,
    pub tints: BTreeMap<PathBuf, f32>,
    pub hidden_groups: BTreeSet<String>,
    /// the settings know about the new looks
    pub version: u32,
}

impl Settings {
    pub fn style(&self) -> coral::motion::Style {
        coral::motion::Style {
            density: self.density,
            corners: self.corners,
            motion: self.motion,
            folder: self.folder_hue,
            tints: self.tints.clone(),
        }
    }

    /// pictures were small by default before: who never chose a size gets the new one
    pub fn fresh(mut self) -> Settings {
        if self.version == 0 {
            if self.look.zoom == 72. {
                self.look.zoom = Look::default().zoom
            }
            self.version = 1
        }
        self
    }
}

impl Default for Settings {
    fn default() -> Self {
        let mut places = vec![];
        for n in [
            "DESKTOP",
            "DOWNLOAD",
            "DOCUMENTS",
            "PICTURES",
            "MUSIC",
            "VIDEOS",
            "PROJECTS",
        ] {
            if let Some(d) = user_dir(n)
                && d.is_dir()
                && d != home()
                && !places.contains(&d)
            {
                places.push(d)
            }
        }
        Settings {
            look: Look::default(),
            folders: BTreeMap::new(),
            remember_folders: true,
            hidden: false,
            dirs_first: true,
            previews: true,
            single_click: false,
            ask_trash: false,
            ask_delete: true,
            restore_tabs: false,
            extensions: true,
            inspector: false,
            sidebar: true,
            sidebar_width: 214.,
            inspector_width: 290.,
            terminal: String::new(),
            places,
            closed_groups: BTreeSet::new(),
            servers: vec![],
            tags: vec![
                ("important".into(), 6.),
                ("work".into(), 214.),
                ("home".into(), 140.),
                ("later".into(), 42.),
                ("love".into(), 338.),
            ],
            sounds_in_preview: true,
            density: 1.,
            corners: 15.,
            motion: 2,
            status: true,
            folder_hue: None,
            tints: BTreeMap::new(),
            hidden_groups: BTreeSet::new(),
            version: 0,
        }
    }
}

/// what changes by itself; losing it hurts nobody
#[derive(Clone, Serialize, Deserialize, Debug, Default)]
#[serde(default)]
pub struct Memory {
    pub size: Option<(f32, f32)>,
    pub tabs: Vec<PathBuf>,
    pub visited: Vec<PathBuf>,
    pub searches: Vec<String>,
    /// files that carry a tag, so that the tag can show them without a walk over the disk
    pub tagged: BTreeMap<String, BTreeSet<PathBuf>>,
    pub dialog_size: Option<(f32, f32)>,
    pub dialog_dir: BTreeMap<String, PathBuf>,
}

pub fn settings_file() -> PathBuf {
    coral::store::config_dir("burrow").join("settings.json")
}
pub fn memory_file() -> PathBuf {
    coral::store::state_dir("burrow").join("memory.json")
}
