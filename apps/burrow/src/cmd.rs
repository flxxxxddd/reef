//! everything the window can do, once: the keys, the palette, the menus and the help read it from here
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Cmd {
    Open,
    OpenTab,
    OpenSide,
    OpenWith,
    QuickLook,
    Properties,
    Rename,
    Cut,
    Copy,
    Paste,
    PasteLink,
    CopyPath,
    Duplicate,
    Trash,
    Delete,
    Restore,
    EmptyTrash,
    NewFolder,
    NewFile,
    Gather,
    Compress,
    Extract,
    ExtractTo,
    SelectAll,
    Invert,
    Undo,
    Redo,
    Star,
    Wallpaper,
    ShareLink,
    CopyAcross,
    MoveAcross,
    Back,
    Forward,
    Up,
    Home,
    Reload,
    EditPath,
    Filter,
    Search,
    SearchInside,
    Palette,
    NewTab,
    CloseTab,
    ReopenTab,
    NextTab,
    PrevTab,
    NewWindow,
    Split,
    OtherSide,
    Grid,
    List,
    Columns,
    Tree,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Hidden,
    Sidebar,
    Inspector,
    Terminal,
    Connect,
    Settings,
    Keys,
    Jobs,
    SortName,
    SortSize,
    SortModified,
    SortType,
    SortFlip,
    Trashcan,
    Recent,
}

pub struct Def {
    pub cmd: Cmd,
    pub title: &'static str,
    pub icon: &'static str,
    pub keys: &'static [&'static str],
    pub group: &'static str,
}

macro_rules! table { ($($group:literal { $($c:ident $t:literal $i:literal [$($k:literal),*];)* })*) => { pub const ALL: &[Def] = &[$($(Def { cmd: Cmd::$c, title: $t, icon: $i, keys: &[$($k),*], group: $group },)*)*]; } }

table! {
    "files" {
        Open "open" "external-link" ["enter", "alt-down"];
        OpenTab "open in a new tab" "folder-plus" ["ctrl-enter"];
        OpenSide "open on the other side" "columns-2" ["shift-enter"];
        OpenWith "open with…" "apps" [];
        QuickLook "quick look" "eye" ["space"];
        Rename "rename" "pencil" ["f2"];
        Cut "cut" "cut" ["ctrl-x"];
        Copy "copy" "copy" ["ctrl-c"];
        Paste "paste" "clipboard" ["ctrl-v"];
        PasteLink "paste as links" "link" ["ctrl-shift-v"];
        CopyPath "copy the path" "forms" ["ctrl-shift-c"];
        Duplicate "duplicate" "copy" ["ctrl-d"];
        CopyAcross "copy to the other side" "copy" ["f5"];
        MoveAcross "move to the other side" "arrows-move" ["f6"];
        Trash "move to the trash" "trash" ["delete"];
        Delete "delete for good" "trash-x" ["shift-delete"];
        Restore "put back" "arrow-back-up" [];
        EmptyTrash "empty the trash" "trash-x" [];
        Undo "undo" "arrow-back-up" ["ctrl-z"];
        Redo "redo" "arrow-forward-up" ["ctrl-shift-z", "ctrl-y"];
        Properties "properties" "info-circle" ["alt-enter", "ctrl-i"];
    }
    "make" {
        NewFolder "new folder" "folder-plus" ["ctrl-shift-n", "f7"];
        NewFile "new file" "file-plus" ["ctrl-alt-n"];
        Gather "new folder with the selection" "folder-heart" ["ctrl-alt-g"];
        Compress "compress…" "file-zip" ["ctrl-shift-a"];
        Extract "extract here" "package" ["ctrl-shift-e"];
        ExtractTo "extract to a folder…" "package" [];
        ShareLink "share by a link" "share" [];
        Wallpaper "set as the wallpaper" "wallpaper" [];
        Star "keep in the places" "star" ["ctrl-b"];
    }
    "go" {
        Back "back" "arrow-left" ["alt-left"];
        Forward "forward" "arrow-right" ["alt-right"];
        Up "folder above" "arrow-up" ["alt-up", "backspace"];
        Home "home" "home" ["alt-home"];
        Recent "recent files" "history" [];
        Trashcan "trash" "trash" [];
        EditPath "type a path" "forms" ["ctrl-l"];
        Search "search by name" "search" ["ctrl-f"];
        SearchInside "search inside of files" "file-text" ["ctrl-shift-f"];
        Filter "filter this folder" "filter" ["/", "ctrl-shift-i"];
        Palette "all commands" "command" ["ctrl-k", "ctrl-shift-p"];
        Connect "connect to a server…" "server" [];
        Reload "read again" "refresh" ["ctrl-r"];
    }
    "window" {
        NewTab "new tab" "plus" ["ctrl-t"];
        CloseTab "close the tab" "x" ["ctrl-w"];
        ReopenTab "bring back the closed tab" "history" ["ctrl-shift-t"];
        NextTab "next tab" "arrow-right" ["ctrl-tab", "ctrl-pagedown"];
        PrevTab "previous tab" "arrow-left" ["ctrl-shift-tab", "ctrl-pageup"];
        NewWindow "new window" "app-window" ["ctrl-n"];
        Split "two sides" "columns-2" ["f3"];
        OtherSide "to the other side" "arrows-move" ["tab"];
        Terminal "terminal here" "terminal-2" ["f4", "ctrl-alt-t"];
        Sidebar "places" "layout-sidebar" ["f9"];
        Inspector "details" "layout-sidebar-right" ["f11"];
        Jobs "what is going on" "history" ["ctrl-j"];
        Settings "settings" "settings" ["ctrl-,"];
        Keys "keys" "keyboard" ["f1"];
    }
    "view" {
        Grid "grid" "layout-grid" ["ctrl-1"];
        List "list" "list" ["ctrl-2"];
        Columns "columns" "layout-columns" ["ctrl-3"];
        Tree "tree" "binary-tree" ["ctrl-4"];
        ZoomIn "larger" "zoom-in" ["ctrl-=", "ctrl-+"];
        ZoomOut "smaller" "zoom-out" ["ctrl--"];
        ZoomReset "usual size" "maximize" ["ctrl-0"];
        Hidden "hidden files" "eye-off" ["ctrl-h"];
        SelectAll "select all" "select-all" ["ctrl-a"];
        Invert "invert the selection" "replace" ["ctrl-alt-a"];
        SortName "sort by name" "sort-ascending-letters" [];
        SortSize "sort by size" "sort-ascending" [];
        SortModified "sort by date" "clock" [];
        SortType "sort by type" "file-unknown" [];
        SortFlip "turn the order around" "sort-descending" [];
    }
}

pub fn def(c: Cmd) -> &'static Def {
    ALL.iter().find(|d| d.cmd == c).unwrap()
}

pub fn by_key(k: &str) -> Option<Cmd> {
    ALL.iter().find(|d| d.keys.contains(&k)).map(|d| d.cmd)
}

/// "ctrl-shift-n" → "ctrl shift n"
pub fn nice(k: &str) -> String {
    let (m, l) = if let Some(m) = k.strip_suffix("--") {
        (m, "-")
    } else {
        k.rsplit_once('-')
            .filter(|(_, l)| !l.is_empty())
            .unwrap_or(("", k))
    };
    m.split('-')
        .filter(|p| !p.is_empty())
        .chain([l])
        .map(|p| match p {
            "pagedown" => "page down",
            "pageup" => "page up",
            "left" => "←",
            "right" => "→",
            "up" => "↑",
            "down" => "↓",
            p => p,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    #[test]
    fn no_key_twice() {
        let mut seen = std::collections::HashMap::new();
        for d in ALL {
            for k in d.keys {
                if let Some(o) = seen.insert(k, d.title) {
                    panic!("{k}: {o} and {}", d.title)
                }
            }
        }
        assert_eq!(nice("ctrl--"), "ctrl -");
        assert_eq!(nice("alt-left"), "alt ←");
    }
}
