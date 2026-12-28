// a note for every day

fn commands() {
    [
        #{ id: "day", arg: 0, title: "The note of today", icon: "calendar", keys: "ctrl-d" },
        #{ id: "day", arg: -1, title: "The note of yesterday", icon: "calendar" },
        #{ id: "day", arg: 1, title: "The note of tomorrow", icon: "calendar" },
    ]
}

fn run(id, days) {
    let day = date("%Y-%m-%d", days);
    let name = "Daily/" + day;
    if !exists(name) {
        let start = "# " + date("%A, %-d %B", days) + "\n\n";
        if exists("Templates/Daily") {
            start = text("Templates/Daily");
            start.replace("{{title}}", day);
            start.replace("{{date}}", day);
            start.replace("{{time}}", date("%H:%M"));
        }
        create(name, start);
    }
    open(name);
}
