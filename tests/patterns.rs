//! Every regular expression written in src/ must compile (they are built on first use, so a typo would only show up
//! when that request comes). This test finds them in the source and builds each one the same way the server does.

use ankurit::jsre::JsRe;
use std::fs;

fn raw_strings_after(src: &str, marker: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = src;
    while let Some(i) = rest.find(marker) {
        let after = &rest[i + marker.len()..];
        let hashes = after.chars().take_while(|c| *c == '#').count();
        if after[hashes..].starts_with('"') {
            let body = &after[hashes + 1..];
            let close = format!("\"{}", "#".repeat(hashes));
            if let Some(end) = body.find(&close) {
                out.push(body[..end].to_string());
            }
        }
        rest = &rest[i + marker.len()..];
    }
    out
}

#[test]
fn every_pattern_compiles() {
    let mut n = 0;
    for entry in fs::read_dir("src").unwrap() {
        let path = entry.unwrap().path();
        let src = fs::read_to_string(&path).unwrap();
        for p in raw_strings_after(&src, "util::re(r").into_iter().chain(raw_strings_after(&src, " re(r")) {
            regex::Regex::new(&p).unwrap_or_else(|e| panic!("{}: {:?}: {}", path.display(), p, e));
            n += 1;
        }
        for p in raw_strings_after(&src, "util::fre(r") {
            fancy_regex::Regex::new(&p).unwrap_or_else(|e| panic!("{}: {:?}: {}", path.display(), p, e));
            n += 1;
        }
        for p in raw_strings_after(&src, "JsRe::i(r").into_iter().chain(raw_strings_after(&src, "JsRe::cs(r")) {
            let _ = JsRe::i(&p);
            n += 1;
        }
    }
    assert!(n > 80, "only {} patterns found", n);
}
