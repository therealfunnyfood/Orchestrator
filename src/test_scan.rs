//! Source scans for the guard tests (test builds only): which code in a file is production
//! code, and every source file under src/.

/// `src` without its inline test modules: each `#[cfg(test)]` (or `#[cfg(all(test, ...))]`)
/// followed by `mod x {` is cut out up to the `}` that closes it at the same indent. A
/// declaration (`mod x;`) cuts nothing, and code after an inline test module is kept.
/// `name` is the file, for the panic when a test module's end can't be found.
pub fn production(name: &str, src: &str) -> String {
    let src = src.replace("\r\n", "\n");
    let lines: Vec<&str> = src.lines().collect();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < lines.len() {
        let attr = lines[i].trim_start();
        if attr.starts_with("#[cfg(test)]") || attr.starts_with("#[cfg(all(test") {
            // The item it applies to: the next line that isn't another attribute or blank.
            let mut j = i + 1;
            while j < lines.len() && (lines[j].trim().is_empty() || lines[j].trim_start().starts_with("#[")) {
                j += 1;
            }
            if let Some(item) = lines.get(j) {
                let body = item.trim_start();
                let indent: String = item.chars().take_while(|c| c.is_whitespace()).collect();
                let vis = ["pub(crate) ", "pub(super) ", "pub "].iter().find_map(|v| body.strip_prefix(v)).unwrap_or(body);
                if vis.starts_with("mod ") && vis.trim_end().ends_with('{') {
                    let close = format!("{indent}}}");
                    let end = (j + 1..lines.len()).find(|&k| lines[k] == close).unwrap_or_else(|| {
                        panic!("{name}:{}: the test module `{}` has no `}}` alone at its indent: the scan can't tell where it ends (write its close on its own line)", j + 1, body.trim_end())
                    });
                    i = end + 1;
                    continue;
                }
            }
        }
        out.push_str(lines[i]);
        out.push('\n');
        i += 1;
    }
    out
}

/// Every .rs file under src/: its path relative to src/ ("api/auth.rs") and its text (LF).
pub fn sources() -> Vec<(String, String)> {
    fn walk(dir: &std::path::Path, root: &std::path::Path, out: &mut Vec<(String, String)>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, root, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                let rel = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                out.push((rel, std::fs::read_to_string(&p).unwrap().replace("\r\n", "\n")));
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut out = vec![];
    walk(&root, &root, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::production;

    #[test]
    fn a_mod_declaration_doesnt_end_the_scan() {
        let src = "#[cfg(test)]\nmod legacy_tests;\n#[cfg(all(test, windows))]\npub(crate) mod tests;\npub fn real() { app.client_enroll_cancel(); }\n";
        assert!(production("t.rs", src).contains("client_enroll_cancel"));
    }

    #[test]
    fn an_inline_test_module_is_cut_and_code_after_it_kept() {
        let src = "fn a() {}\n#[cfg(test)]\nmod tests {\n    fn t() { ClientProof { x } }\n    mod inner {\n    }\n    fn u() { after_inner() }\n}\n\npub fn after() { WindowSeal(()) }\n";
        let p = production("t.rs", src);
        assert!(!p.contains("ClientProof {") && !p.contains("after_inner"), "{p}");
        assert!(p.contains("fn a()") && p.contains("WindowSeal(())"), "{p}");
    }

    #[test]
    fn a_nested_test_module_ends_at_its_own_indent() {
        let src = "mod imp {\n    fn live() {}\n    #[cfg(test)]\n    pub(crate) mod trace {\n        fn t() { secret() }\n    }\n    fn after() { kept() }\n}\n";
        let p = production("t.rs", src);
        assert!(!p.contains("secret()") && p.contains("kept()") && p.contains("fn live()"), "{p}");
    }

    #[test]
    fn crlf_reads_the_same() {
        let src = "#[cfg(test)]\r\nmod x;\r\npub fn f() { y() }\r\n#[cfg(test)]\r\nmod tests {\r\n    z()\r\n}\r\n";
        let p = production("t.rs", src);
        assert!(p.contains("y()") && !p.contains("z()"), "{p}");
    }

    /// rereview2-073b LOW: a test module whose closing brace isn't alone at its indent
    /// (`} // end tests`) must fail the scan loudly, naming the file, never silently cut the
    /// rest of the file (a pairing call after it would go unseen).
    #[test]
    #[should_panic(expected = "src/odd.rs")]
    fn a_test_module_without_its_close_fails_loudly() {
        let src = "#[cfg(test)]\nmod tests {\n    fn t() {}\n} // end tests\npub fn after() { app.client_enroll_cancel(); }\n";
        let p = production("src/odd.rs", src);
        assert!(p.contains("client_enroll_cancel"), "the code after the test module was cut: {p}");
    }
}
