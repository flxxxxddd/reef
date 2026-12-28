// every note in the folder Templates can begin another one

fn commands() {
    let v = [];
    for n in notes() {
        if !n.path.starts_with("Templates/") { continue; }
        v.push(#{ id: "new", arg: n.path, title: "New note from " + n.name, icon: "file-plus" });
        v.push(#{ id: "insert", arg: n.path, title: "Insert " + n.name, icon: "forms" });
    }
    v
}

fn filled(path, title) {
    let t = text(path);
    t.replace("{{title}}", title);
    t.replace("{{date}}", date("%Y-%m-%d"));
    t.replace("{{time}}", date("%H:%M"));
    t
}

fn run(id, path) {
    if id == "insert" {
        let n = note();
        insert(filled(path, if n == () { "" } else { n.name }));
        return;
    }
    let name = path.sub_string(10) + " " + date("%Y-%m-%d %H-%M");
    create(name, filled(path, name));
    open(name);
}
