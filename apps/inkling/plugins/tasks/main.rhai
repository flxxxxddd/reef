// what is still to do, in all notes

fn commands() {
    [ #{ id: "gather", title: "Gather all open tasks in a note", icon: "circle-check" } ]
}

fn panel() {
    let rows = [];
    for t in tasks() {
        if t.done || t.text == "" { continue; }
        rows.push(#{ text: t.text, about: t.note, note: t.path, line: t.line });
        if rows.len() == 40 { break; }
    }
    if rows.len() == 0 { return []; }
    [ #{ title: "To do", icon: "circle-check", rows: rows } ]
}

fn run(id, arg) {
    let out = "# To do\n";
    let last = "";
    for t in tasks() {
        // the list itself is made of tasks too
        if t.done || t.text == "" || t.path == "To do" { continue; }
        if t.path != last {
            out += "\n## [[" + t.path + "]]\n\n";
            last = t.path;
        }
        out += "- " + t.text + "\n";
    }
    write("To do", out);
    open("To do");
}
