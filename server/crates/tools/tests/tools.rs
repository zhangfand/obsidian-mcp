use std::fs;
use std::path::Path;

use serde_json::{Value, json};
use tools::{REPLY_LIMIT, Tools};
use vault::Vault;

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

fn fixture() -> (tempfile::TempDir, Tools) {
    let dir = tempfile::tempdir().unwrap();
    let r = dir.path();
    write(
        r,
        "Projects/Alpha.md",
        "---\naliases: [The First]\ntags: [project/alpha]\nstatus: Active\npriority: 2\n---\n# Alpha\nIntro with the word Zebra.\n## Plan\nStep one, see [[Beta#Goals|goals]].\n## Notes\n#active thing\n",
    );
    write(
        r,
        "Beta.md",
        "---\nstatus: done\ntags: project\n---\n# Goals\n![[Alpha]] and [[The First]] and [[Projects/Alpha#Plan]].\n",
    );
    write(r, "Gamma.md", "Nothing links here. #projects\n");
    write(r, "Long.md", &long_note());
    write(r, "Flat.md", &"a line without headings\n".repeat(800));
    let tools = Tools::new(Vault::open(r).unwrap());
    (dir, tools)
}

fn long_note() -> String {
    let mut s = String::from("# Week 1\n## Plan\n");
    s.push_str(&"monday tasks\n".repeat(50));
    s.push_str("# Week 2\n## Plan\n");
    s.push_str(&"tuesday tasks are long\n".repeat(600));
    s.push_str("## Review\ndone\n");
    s
}

fn call(t: &Tools, name: &str, args: Value) -> (Value, bool) {
    let r = t.call(name, Some(args));
    assert!(
        r.text.len() <= REPLY_LIMIT,
        "{name} reply is {} bytes",
        r.text.len()
    );
    (serde_json::from_str(&r.text).unwrap(), r.is_error)
}

fn ok(t: &Tools, name: &str, args: Value) -> Value {
    let (v, err) = call(t, name, args);
    assert!(!err, "unexpected error: {v}");
    v
}

fn err(t: &Tools, name: &str, args: Value) -> Value {
    let (v, err) = call(t, name, args);
    assert!(err, "expected an error: {v}");
    v
}

fn paths(v: &Value) -> Vec<&str> {
    v["notes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["path"].as_str().unwrap())
        .collect()
}

#[test]
fn find_by_tag_text_property() {
    let (_d, t) = fixture();
    assert_eq!(
        paths(&ok(&t, "find_notes", json!({"tag": "#project"}))),
        vec!["Beta.md", "Projects/Alpha.md"]
    );
    assert_eq!(
        paths(&ok(&t, "find_notes", json!({"tag": "Project/Alpha"}))),
        vec!["Projects/Alpha.md"]
    );
    assert_eq!(
        paths(&ok(&t, "find_notes", json!({"tag": "active"}))),
        vec!["Projects/Alpha.md"]
    );
    assert_eq!(
        paths(&ok(
            &t,
            "find_notes",
            json!({"property": {"name": "Status", "value": "active"}})
        )),
        vec!["Projects/Alpha.md"]
    );
    assert_eq!(
        paths(&ok(
            &t,
            "find_notes",
            json!({"property": {"name": "priority", "value": 2}})
        )),
        vec!["Projects/Alpha.md"]
    );
    assert_eq!(
        paths(&ok(
            &t,
            "find_notes",
            json!({"property": {"name": "status"}})
        )),
        vec!["Beta.md", "Projects/Alpha.md"]
    );
    assert_eq!(
        paths(&ok(&t, "find_notes", json!({"folder": "Projects"}))),
        vec!["Projects/Alpha.md"]
    );
    let v = ok(&t, "find_notes", json!({"text": "zebra"}));
    assert_eq!(paths(&v), vec!["Projects/Alpha.md"]);
    assert_eq!(
        v["notes"][0]["snippets"],
        json!([{"line": 8, "text": "Intro with the word Zebra."}])
    );
    assert!(
        ok(&t, "find_notes", json!({"tag": "project"}))["notes"][0]
            .get("snippets")
            .is_none()
    );
    err(&t, "find_notes", json!({"folder": "../x"}));
}

#[test]
fn find_pages_cover_each_note_once() {
    let dir = tempfile::tempdir().unwrap();
    for i in 0..400 {
        write(
            dir.path(),
            &format!("Many/Note number {i:03}.md"),
            "#bulk with some words\n",
        );
    }
    let t = Tools::new(Vault::open(dir.path()).unwrap());
    let mut seen = Vec::new();
    let mut page: Option<String> = None;
    let mut pages = 0;
    loop {
        let mut args = json!({"tag": "bulk", "text": "words"});
        if let Some(p) = &page {
            args["page"] = json!(p);
        }
        let v = ok(&t, "find_notes", args);
        assert_eq!(v["total"], 400);
        seen.extend(paths(&v).into_iter().map(String::from));
        pages += 1;
        match v["next_page"].as_str() {
            Some(p) => page = Some(p.to_string()),
            None => break,
        }
    }
    assert!(pages > 1);
    let mut want: Vec<String> = (0..400)
        .map(|i| format!("Many/Note number {i:03}.md"))
        .collect();
    want.sort();
    assert_eq!(seen, want);
    // A token is bound to its arguments.
    let first = ok(&t, "find_notes", json!({"tag": "bulk"}));
    let e = err(
        &t,
        "find_notes",
        json!({"tag": "other", "page": first["next_page"]}),
    );
    assert_eq!(e["error"], "bad_page");
}

#[test]
fn read_modes() {
    let (_d, t) = fixture();
    let v = ok(&t, "read_note", json!({"note": "the first"}));
    assert_eq!(v["mode"], "full");
    assert_eq!(v["path"], "Projects/Alpha.md");
    assert_eq!(v["aliases"], json!(["The First"]));
    assert_eq!(v["tags"], json!(["project/alpha", "active"]));
    assert_eq!(v["properties"]["priority"], 2);
    assert!(v["content"].as_str().unwrap().starts_with("# Alpha\n"));
    assert_eq!(v["version"].as_str().unwrap().len(), 16);

    let v = ok(&t, "read_note", json!({"note": "Long"}));
    assert_eq!(v["mode"], "outline");
    assert!(v.get("content").is_none());
    let sections: Vec<&str> = v["outline"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["section"].as_str().unwrap())
        .collect();
    assert_eq!(
        sections,
        vec!["Week 1", "Week 1#Plan", "Week 2", "Week 2#Plan", "Review"]
    );

    let e = err(&t, "read_note", json!({"note": "Long", "section": "plan"}));
    assert_eq!(e["error"], "ambiguous_section");
    assert_eq!(e["headings"], json!(["Week 1#Plan", "Week 2#Plan"]));
    let e = err(&t, "read_note", json!({"note": "Long", "section": "Nope"}));
    assert_eq!(e["error"], "section_not_found");

    let v = ok(
        &t,
        "read_note",
        json!({"note": "Long", "section": "Week 1#Plan"}),
    );
    assert_eq!(v["mode"], "section");
    assert_eq!(
        v["content"].as_str().unwrap(),
        format!("## Plan\n{}", "monday tasks\n".repeat(50))
    );
    assert!(v.get("next_page").is_none());
}

fn read_all(t: &Tools, mut args: Value) -> String {
    let mut out = String::new();
    loop {
        let v = ok(t, "read_note", args.clone());
        out.push_str(v["content"].as_str().unwrap());
        match v["next_page"].as_str() {
            Some(p) => args["page"] = json!(p),
            None => return out,
        }
    }
}

#[test]
fn long_text_pages_rejoin() {
    let (d, t) = fixture();
    let long = long_note();
    let start = long.find("## Plan\ntuesday").unwrap();
    let end = long.find("## Review").unwrap();
    assert_eq!(
        read_all(&t, json!({"note": "Long", "section": "Week 2#Plan"})),
        long[start..end]
    );
    assert_eq!(read_all(&t, json!({"note": "Long", "full": true})), long);
    // No headings: no outline to give, so the text is paged.
    assert_eq!(
        read_all(&t, json!({"note": "Flat"})),
        fs::read_to_string(d.path().join("Flat.md")).unwrap()
    );
}

#[test]
fn links_both_ways() {
    let (_d, t) = fixture();
    let v = ok(&t, "get_links", json!({"note": "Alpha"}));
    assert_eq!(
        v["outgoing"],
        json!([{"from": "Projects/Alpha.md", "to": "Beta.md", "target": "Beta", "kind": "wikilink", "heading": "Goals", "block": null, "display": "goals", "line": 10}])
    );
    let inc: Vec<(&str, &str, Value)> = v["incoming"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            (
                l["kind"].as_str().unwrap(),
                l["target"].as_str().unwrap(),
                l["heading"].clone(),
            )
        })
        .collect();
    // [[The First]] is an alias: Obsidian leaves it unresolved.
    assert_eq!(
        inc,
        vec![
            ("embed", "Alpha", Value::Null),
            ("wikilink", "Projects/Alpha", json!("Plan"))
        ]
    );
    let v = ok(&t, "get_links", json!({"note": "Alpha", "direction": "in"}));
    assert_eq!(v["outgoing"], json!([]));
}

#[test]
fn check_vault_reports() {
    let (_d, t) = fixture();
    let v = ok(&t, "check_vault", json!({}));
    assert_eq!(v["total_broken_links"], 1);
    assert_eq!(v["broken_links"][0]["target"], "The First");
    assert_eq!(v["broken_links"][0]["reason"], "missing_note");
    assert_eq!(v["broken_links"].as_array().unwrap().len(), 1);
    assert!(v.get("unlinked_notes").is_none());
}

#[test]
fn errors_say_what_next() {
    let (_d, t) = fixture();
    let e = err(&t, "read_note", json!({"note": "Alhpa"}));
    assert_eq!(e["error"], "not_found");
    assert_eq!(e["candidates"][0], "Alpha");
    for q in [
        "../etc/passwd",
        "/etc/passwd",
        ".obsidian/app.json",
        ".git/HEAD",
        "a/../../b",
    ] {
        assert_eq!(
            err(&t, "read_note", json!({"note": q}))["error"],
            "outside_vault",
            "{q}"
        );
    }
    assert_eq!(err(&t, "read_note", json!({}))["error"], "invalid_argument");
    assert_eq!(
        err(&t, "read_note", json!({"note": "Alpha", "bogus": 1}))["error"],
        "invalid_argument"
    );
    assert_eq!(err(&t, "nope", json!({}))["error"], "invalid_argument");
}

#[test]
fn the_outline_starts_with_the_lead() {
    let dir = tempfile::tempdir().unwrap();
    let lead = "Some words before any heading.\n\n";
    let text = format!("---\na: 1\nb: 2\n---\n{lead}{}", long_note());
    write(dir.path(), "Led.md", &text);
    let t = Tools::new(Vault::open(dir.path()).unwrap());
    let v = ok(&t, "read_note", json!({"note": "Led"}));
    assert_eq!(v["mode"], "outline");
    assert_eq!(
        v["outline"][0],
        json!({"section": "", "level": 0, "line": 5, "bytes": lead.len()})
    );
    assert_eq!(v["outline"][1]["section"], "Week 1");
    assert_eq!(v["outline"][1]["line"], 7);
    let v = ok(&t, "read_note", json!({"note": "Led", "section": ""}));
    assert_eq!(v["section"], "");
    assert_eq!(v["content"], lead);
}

#[test]
fn filter_compares_dates_by_time() {
    let dir = tempfile::tempdir().unwrap();
    let r = dir.path();
    write(r, "a.md", "---\ncreated: 2026-12-07 23:10\n---\n");
    write(r, "b.md", "---\ncreated: 2026-12-08 10:00\n---\n");
    write(r, "c.md", "---\ncreated: 2026-12-08T09:00:30\n---\n");
    write(r, "d.md", "---\ncreated: 2026-12-09\n---\n");
    write(r, "e.md", "---\ncreated: soon\n---\n");
    write(r, "f.md", "no properties\n");
    let t = Tools::new(Vault::open(r).unwrap());
    let find = |filter: &str| -> Vec<String> {
        paths(&ok(&t, "find_notes", json!({"filter": filter})))
            .into_iter()
            .map(String::from)
            .collect()
    };
    // As text, "2026-12-08 10:00" sorts after "2026-12-08", so a text
    // comparison would leave b out.
    assert_eq!(
        find(r#"note.created >= date("2026-12-08") && note.created < date("2026-12-09")"#),
        vec!["b.md", "c.md"]
    );
    assert_eq!(
        find(r#"note.created <= date("2026-12-08 09:00:30")"#),
        vec!["a.md", "c.md"]
    );
    // A date alone is midnight of that day.
    assert_eq!(
        find(r#"note.created == date("2026-12-09 00:00")"#),
        vec!["d.md"]
    );
    // A value that is not a date stays text.
    assert_eq!(find(r#"note.created == "soon""#), vec!["e.md"]);

    // Comparing a date with text fails on every dated note; the result says
    // so instead of looking like an empty match.
    let v = ok(
        &t,
        "find_notes",
        json!({"filter": r#"note.created >= "2026-12-08""#}),
    );
    assert_eq!(v["total"], 1, "{v}");
    assert_eq!(v["filter_errors"]["notes"], 4, "{v}");
    assert_eq!(v["filter_errors"]["example"]["path"], "a.md");
    let msg = v["filter_errors"]["example"]["message"].as_str().unwrap();
    assert!(msg.contains(r#"date("2026-12-01")"#), "{msg}");

    let v = ok(
        &t,
        "find_notes",
        json!({"filter": r#"note.created > date("next week")"#}),
    );
    let msg = v["filter_errors"]["example"]["message"].as_str().unwrap();
    assert!(msg.contains("not a date"), "{msg}");
    let v = ok(
        &t,
        "find_notes",
        json!({"filter": "has(note.created) && note.created"}),
    );
    assert!(v["filter_errors"]["notes"].as_u64().unwrap() > 0, "{v}");
}

#[test]
fn find_by_filter() {
    let dir = tempfile::tempdir().unwrap();
    let r = dir.path();
    write(
        r,
        "goals/a.md",
        "---\ncreated: 2026-11-30\nstatus: open\n---\n",
    );
    write(
        r,
        "goals/b.md",
        "---\ncreated: 2026-12-03\nstatus: open\ntags: [x/y]\n---\n",
    );
    write(
        r,
        "goals/c.md",
        "---\ncreated: 2026-12-05T09:00\nstatus: parked\npriority: 2\n---\n",
    );
    write(r, "notes/d.md", "no properties\n");
    let t = Tools::new(Vault::open(r).unwrap());
    let find = |filter: &str| -> Vec<String> {
        paths(&ok(&t, "find_notes", json!({"filter": filter})))
            .into_iter()
            .map(String::from)
            .collect()
    };
    let december = r#"note.created >= date("2026-12-01") && note.created < date("2027-01-01")"#;
    assert_eq!(find(december), vec!["goals/b.md", "goals/c.md"]);
    // A note that lacks a property the expression reads does not match.
    assert_eq!(
        find(r#"note.created < date("2026-12-01")"#),
        vec!["goals/a.md"]
    );
    assert_eq!(find("!has(note.created)"), vec!["notes/d.md"]);
    assert_eq!(
        find(r#"note.status == "open" || note.priority > 1"#),
        vec!["goals/a.md", "goals/b.md", "goals/c.md"]
    );
    assert_eq!(
        find(r#"file.folder == "goals" && "x/y" in file.tags && file.basename == "b""#),
        vec!["goals/b.md"]
    );
    assert_eq!(
        find(r#"file.path.startsWith("notes/")"#),
        vec!["notes/d.md"]
    );
    // Every given filter must match.
    assert_eq!(
        paths(&ok(
            &t,
            "find_notes",
            json!({"filter": december, "property": {"name": "status", "value": "open"}})
        )),
        vec!["goals/b.md"]
    );
    // A missing property is not reported as a failure.
    assert!(
        ok(&t, "find_notes", json!({"filter": "note.priority > 1"}))
            .get("filter_errors")
            .is_none()
    );
    let e = err(&t, "find_notes", json!({"filter": "note.created >="}));
    assert_eq!(e["error"], "invalid_argument");
    assert!(e["message"].as_str().unwrap().contains("CEL"), "{e}");
    assert_eq!(
        err(&t, "find_notes", json!({"filter": " "}))["error"],
        "invalid_argument"
    );
}

#[test]
fn find_sorted_with_values() {
    let dir = tempfile::tempdir().unwrap();
    let r = dir.path();
    write(r, "a.md", "---\ncreated: 2026-12-03\nstatus: open\n---\n");
    write(r, "b.md", "---\ncreated: 2026-11-30\n---\n");
    write(r, "c.md", "---\ncreated: 2026-12-03T09:00\n---\n");
    write(r, "d.md", "no properties\n");
    write(r, "e.md", "---\ncreated: 2026-12-03\n---\n");
    let t = Tools::new(Vault::open(r).unwrap());
    let sorted = |order: &str| -> Vec<String> {
        paths(&ok(
            &t,
            "find_notes",
            json!({"sort": {"property": "created", "order": order}}),
        ))
        .into_iter()
        .map(String::from)
        .collect()
    };
    // Equal values keep path order; a note without the value comes last.
    assert_eq!(sorted("asc"), ["b.md", "a.md", "e.md", "c.md", "d.md"]);
    assert_eq!(sorted("desc"), ["c.md", "a.md", "e.md", "b.md", "d.md"]);

    let v = ok(
        &t,
        "find_notes",
        json!({"filter": "has(note.status)", "show": ["created", "status", "missing"]}),
    );
    assert_eq!(
        v["notes"][0]["properties"],
        json!({"created": "2026-12-03", "status": "open"})
    );
    assert!(
        ok(&t, "find_notes", json!({}))["notes"][0]
            .get("properties")
            .is_none()
    );
    assert_eq!(
        err(&t, "find_notes", json!({"sort": {"property": " "}}))["error"],
        "invalid_argument"
    );
    assert_eq!(
        err(
            &t,
            "find_notes",
            json!({"sort": {"property": "x", "order": "up"}})
        )["error"],
        "invalid_argument"
    );
}

#[test]
fn find_sorts_numbers_before_text() {
    let dir = tempfile::tempdir().unwrap();
    let r = dir.path();
    write(r, "a.md", "---\nrank: Beta\n---\n");
    write(r, "b.md", "---\nrank: 10\n---\n");
    write(r, "c.md", "---\nrank: 9\n---\n");
    write(r, "d.md", "---\nrank: alpha\n---\n");
    let t = Tools::new(Vault::open(r).unwrap());
    assert_eq!(
        paths(&ok(&t, "find_notes", json!({"sort": {"property": "Rank"}}))),
        ["c.md", "b.md", "d.md", "a.md"]
    );
}
