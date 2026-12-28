// the headings of the note that is open

fn commands() {
    [ #{ id: "insert", title: "Insert the contents of this note", icon: "list-details" } ]
}

fn panel() {
    let n = note();
    if n == () { return []; }
    let rows = [];
    for h in headings(n.text) {
        rows.push(#{ text: h.text, depth: h.depth - 1, note: n.path, line: h.line });
    }
    if rows.len() < 2 { return []; }
    [ #{ title: "Contents", icon: "list-details", rows: rows } ]
}

fn run(id, arg) {
    let n = note();
    if n == () { return; }
    let out = "";
    for h in headings(n.text) {
        for i in 1..h.depth { out += "  "; }
        out += "- [[#" + h.text + "]]\n";
    }
    if out == "" { say("this note has no headings"); } else { insert(out); }
}
