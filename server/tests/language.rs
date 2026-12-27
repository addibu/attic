mod common;
use common::*;
use attic::language::table;
use std::{collections::BTreeSet, fs};

/// The sentences with accents or punctuation in the code, where the errors shown to people are created.
fn sentences() -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for f in fs::read_dir("src").unwrap().flatten() {
        let name = f.file_name().into_string().unwrap();
        if !name.ends_with(".rs") || ["main.rs", "language.rs", "sync.rs"].contains(&name.as_str()) {
            continue;
        }
        let mut text = fs::read_to_string(f.path()).unwrap();
        if name == "catalog.rs" {
            // What follows speaks to developers, in the terminal.
            text.truncate(text.find("// ---------- Tools for developers").unwrap());
        }
        for line in text.lines().filter(|l| !l.trim_start().starts_with("//") && !l.contains("println!")) {
            for start in ["Error::new(", "bad(", "refuse(", "format!(", "Err(", "map_err(|_| "] {
                for (_, rest) in line.match_indices(start).map(|(n, s)| line.split_at(n + s.len())) {
                    let Some((_, q)) = rest.split_once('"').filter(|(b, _)| b.len() < 40 && !b.contains(')')) else { continue };
                    let q = q.split('"').next().unwrap();
                    // A sentence: words, and not a header, a request or an address.
                    if q.split(' ').count() > 2 && !q.contains("; ") && !q.contains(" WHERE ") && q.matches(char::is_alphabetic).count() > 8 && !["SELECT", "DELETE", "INSERT", "UPDATE"].iter().any(|s| q.starts_with(s)) {
                        let mut out = String::new();
                        let mut inside = false;
                        for c in q.chars() {
                            if c == '{' { inside = true; out.push(c) } else if c == '}' { inside = false; out.push(c) } else if !inside { out.push(c) }
                        }
                        found.insert(out);
                    }
                }
            }
        }
    }
    found
}

#[test]
fn every_message_has_a_french_translation() {
    let all = sentences();
    assert!(all.len() > 90, "{}", all.len());
    // Command line, and the catalogue checked before publishing.
    let terminal = ["no account is called", "no Attic in", "another Attic is", "this data comes", "catalogue.json is", "invalid GitHub address", "can’t be read"];
    let missing: Vec<_> = all.iter().filter(|s| !terminal.iter().any(|t| s.starts_with(t)) && !table().iter().any(|(en, _)| en == s)).collect();
    assert!(missing.is_empty(), "to be added to src/fr.txt: {missing:#?}");
    for (en, fr) in table() {
        assert_eq!(en.matches("{}").count(), fr.matches("{}").count(), "{en}");
    }
}

#[tokio::test]
async fn messages_follow_the_person() {
    let c = Client::new().await;
    let ask = async |uri: &str, l: &[(&str, &str)]| serde_json::from_slice::<serde_json::Value>(&c.send("GET", uri, l, "").await.2).unwrap();
    let gone = "/api/files/unknown/versions";
    assert_eq!(ask(gone, &[]).await["error"], "This item no longer exists.", "English when nothing is stated");
    assert_eq!(ask(gone, &[("accept-language", "fr-FR,fr;q=0.9,en;q=0.8")]).await["error"], "Cet élément n’existe plus.");
    assert_eq!(ask(gone, &[("accept-language", "de-DE,en;q=0.8")]).await["error"], "This item no longer exists.");
    let r = c.send("GET", gone, &[("accept-language", "en")], "").await;
    assert_eq!((r.0.as_u16(), r.1["content-type"].to_str().unwrap()), (404, "application/json"), "the rest of the response does not change");

    // A value in the middle of the sentence, and an extension's texts.
    let dir = c.dir.join("extensions/trial");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("extension.json"), r#"{"api":1,"name":"Trial","version":"1","permissions":["magic"]}"#).unwrap();
    assert_eq!(ask("/api/extensions", &[("accept-language", "en")]).await[0]["error"], "Unknown permission: magic");
    fs::write(dir.join("p.html"), "").unwrap();
    fs::write(dir.join("extension.json"), r#"{"api":1,"name":"Trial","version":"1","contributes":{"pages":[{"id":"p","title":"Trial","entry":"p.html"}]},"translations":{"fr":{"Trial":"Essai","Nothing":"Rien"}}}"#).unwrap();
    let fr = &ask("/api/extensions", &[("accept-language", "fr")]).await[0];
    assert_eq!((&fr["name"], &fr["contributes"]["pages"][0]["title"]), (&"Essai".into(), &"Essai".into()));
    assert_eq!(ask("/api/extensions", &[]).await[0]["name"], "Trial");
    assert!(attic::catalog::review(&dir).iter().any(|f| f.contains("“Nothing”")), "a useless translation is reported");
}
