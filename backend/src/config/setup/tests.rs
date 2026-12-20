use std::{fs, path::PathBuf};

use super::{Diagnostic, InvalidLocal, compile};

struct Deployment(PathBuf);

impl Deployment {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("setup-{}", crate::chats::new_creation_id()));
        fs::create_dir(&path).unwrap();
        fs::create_dir(path.join("suites")).unwrap();
        Self(path)
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn run(&self) -> (String, Vec<Diagnostic>) {
        let local = self.0.join("local.toml");
        let original = match fs::read_to_string(&local) {
            Ok(raw) => Some(raw),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => panic!("{e}"),
        };
        let mut report = Vec::new();
        let raw =
            compile(&self.0, Some(&self.0.join("suites")), &local, original.as_deref(), &mut report).unwrap();
        if !raw.is_empty() {
            assert_eq!(fs::read_to_string(local).unwrap(), raw);
        }
        (raw, report)
    }
}

impl Drop for Deployment {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn keys<'a>(report: &'a [Diagnostic], kind: &str) -> Vec<&'a str> {
    report.iter().filter(|d| d.kind == kind).map(|d| d.key.as_str()).collect()
}

#[test]
fn setup_never_creates_or_fills_the_listener_url() {
    let deployment = Deployment::new();
    deployment.write("setup.toml", "config.core.values.api_url = '/*unset*/'\nconfig.core.values.label = 'local'\n");
    let (raw, report) = deployment.run();
    assert_eq!(keys(&report, "added"), ["core.values.label"]);
    assert!(!raw.contains("api_url"));
    assert!(!report.iter().any(|item| item.key == "core.values.api_url"));

    let original = "core.values.api_url = '/*unset*/' # retained until migration\n";
    deployment.write("local.toml", original);
    deployment.write("setup.toml", "config.core.values.api_url = 'http://127.0.0.1:1'\n");
    let (raw, report) = deployment.run();
    assert_eq!(raw, original);
    assert!(report.is_empty());
}

#[test]
fn shipped_suites_resolve_from_their_own_declarations_and_share_local_choices() {
    use crate::{
        paths::Roots,
        suites::{Definition, Suites},
        tasks::Agent,
    };
    use std::collections::BTreeSet;

    let shipped = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../meta-data/suites");
    let combined = Deployment::new();
    let mut pending = BTreeSet::new();
    for id in [
        "rust-omp",
        "pstack-grilling-suite-omp",
        "browse-pi",
        "code-implementation-omp",
        "codebase-exploration-omp",
        "codebase-exploration-pi",
        "impeccable-omp",
        "modern-web-guidance-omp",
        "ok-use-omp",
        "ok-use-pi",
        "pi-codemode-pi",
        "scrapling-pi",
        "taste-skill-omp",
        "web-access-pi",
    ] {
        let single = Deployment::new();
        let source = shipped.join(id);
        let manifest = fs::read_to_string(source.join("setup.toml")).unwrap();
        let path = format!("suites/{id}/setup.toml");
        single.write(&path, &manifest);
        combined.write(&path, &manifest);
        let (raw, report) = single.run();
        assert!(keys(&report, "error").is_empty(), "{id}: {report:?}");
        let unset = keys(&report, "unset");
        pending.extend(unset.iter().map(|key| key.to_string()));
        let mut local: toml::Value = toml::from_str(&raw).unwrap();
        match id {
            "scrapling-pi" => {
                assert!(unset.contains(&"features.roots.myhub"));
                assert!(unset.contains(&"features.server.proxy"));
            }
            "pi-codemode-pi" => assert!(unset.contains(&"features.cleanup.temp")),
            "codebase-exploration-omp" => assert!(unset.contains(&"features.suite.skills.zephinel")),
            _ => {}
        }
        // Stand in for the recipient filling local paths, leaving derived expressions untouched.
        for key in keys(&report, "added") {
            let value = key.split('.').fold(&mut local, |table, k| table.get_mut(k).unwrap());
            let expected = match key {
                "features.suite.skills.matt_pocock_skills" => "${features.suite.skills.matt_pocock}/skills",
                "features.suite.skills.wayfinder_skills" => "${features.suite.skills.wayfinder}/skills",
                _ => "/*unset*/",
            };
            assert_eq!(value.as_str(), Some(expected), "{id}: {key}");
            if expected == "/*unset*/" {
                assert!(unset.contains(&key), "{id}: {key}");
                *value = match key {
                    "features.server.proxy" => "http://127.0.0.1:8080",
                    "features.suite.lsp.jdtls" => "tools/jdtls.cmd",
                    "features.suite.lsp.pyright" => "tools/pyright-langserver.cmd",
                    "features.suite.lsp.typescript_language_server" => "tools/typescript-language-server.cmd",
                    _ => "tools",
                }
                .into();
            }
        }
        assert!(local.get("environment").is_none(), "{id}: {raw}");
        single.write("setup.toml", include_str!("../../../../setup.toml"));
        single
            .write("filled.toml", &format!("core.chat.toolkit = 'toolkit'\n{}", toml::to_string(&local).unwrap()));
        let directory = single.0.join("suites");
        for file in ["suite.json", "mcp.json", "lsp.json", "dap.json"] {
            if source.join(file).is_file() {
                fs::copy(source.join(file), directory.join(id).join(file)).unwrap();
            }
        }
        let roots = Roots::load_with_suites(&single.0.join("filled.toml"), &directory).unwrap();
        let suites = Suites::new(directory, single.0.join("generated"));
        let list = suites.list().unwrap();
        let [suite] = list.as_slice() else { panic!("无法加载 {id}") };
        let agent = match suite.definition {
            Definition::Omp { .. } => Agent::Omp,
            Definition::Pi { .. } => Agent::Pi,
        };
        suites.validate_environment(Some(suite), agent, &roots).unwrap();
    }

    let (raw, report) = combined.run();
    assert!(keys(&report, "conflict").is_empty() && keys(&report, "error").is_empty(), "{report:?}");
    let (again, restarted) = combined.run();
    assert_eq!(again, raw);
    assert!(keys(&restarted, "added").is_empty() && keys(&restarted, "filled").is_empty());
    let expected: Vec<_> = pending.iter().map(String::as_str).collect();
    for diagnostics in [&report, &restarted] {
        let mut actual = keys(diagnostics, "unset");
        actual.sort_unstable();
        assert_eq!(actual, expected);
    }
}

#[test]
fn fills_only_missing_and_exact_placeholders_and_never_replaces_a_clean_file() {
    let d = Deployment::new();
    d.write(
        "setup.toml",
        r#"
        [config.core.chat]
        toolkit = "/*unset*/"
        [config.features]
        missing = 0
        unknown = "/*unset*/"
        keep = "/*unset*/"
        fill = false
        empty = "default"
        zero = 1
        no = true
        list = [1]
        near = "default"
        derived = "${core.chat.toolkit}/index.js"
    "#,
    );
    d.write(
        "suites/one/setup.toml",
        r#"
        [config.features]
        fill = "/*unset*/"
        missing = 0
        unknown = "/*unset*/"
    "#,
    );
    d.write(
        "local.toml",
        r#"[features]
        unknown = '/*unset*/'
        keep = 18
        fill = '/*unset*/' # fill here
        empty = ''
        zero = 0
        no = false
        list = []
        near = ' /*unset*/'
        unrelated = 0xC0FFEE
    "#,
    );
    let (raw, report) = d.run();
    let result: toml::Table = toml::from_str(&raw).unwrap();
    assert_eq!(result["core"]["chat"]["toolkit"].as_str(), Some("/*unset*/"));
    let features = &result["features"];
    assert_eq!(features["missing"].as_integer(), Some(0));
    assert_eq!(features["derived"].as_str(), Some("${core.chat.toolkit}/index.js"));
    assert_eq!(features["keep"].as_integer(), Some(18));
    assert!(raw.contains("fill = false # fill here"));
    assert!(raw.contains("empty = ''\n        zero = 0\n        no = false\n        list = []"));
    assert!(raw.contains("near = ' /*unset*/'\n        unrelated = 0xC0FFEE"));
    assert_eq!(keys(&report, "added"), ["core.chat.toolkit", "features.derived", "features.missing"]);
    assert_eq!(keys(&report, "filled"), ["features.fill"]);
    assert_eq!(
        keys(&report, "override"),
        ["features.empty", "features.list", "features.near", "features.no", "features.zero"]
    );
    let mut unset = keys(&report, "unset");
    unset.sort();
    assert_eq!(unset, ["core.chat.toolkit", "features.unknown"]);
    let source = report.iter().find(|d| d.kind == "source" && d.key == "features.missing").unwrap();
    assert_eq!(source.sources.len(), 2);
    assert!(source.sources.iter().all(|(file, value)| file.ends_with("setup.toml") && value == "0"));

    let local = d.0.join("local.toml");
    let timestamp = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    fs::File::options().write(true).open(&local).unwrap().set_modified(timestamp).unwrap();
    let (again, report) = d.run();
    assert_eq!(raw, again);
    assert_eq!(fs::metadata(local).unwrap().modified().unwrap(), timestamp);
    assert!(keys(&report, "added").is_empty() && keys(&report, "filled").is_empty());
}

#[test]
fn declaration_conflicts_are_order_independent_and_distinct_from_local_structure() {
    let d = Deployment::new();
    let a = r#"[config.features]
        missing = false
        placeholder = 12
        assigned = 12
        branch = 'leaf'
        array = [1, 2]
        expr = '${core.a}'
        rows = [{ x = 1, y = 2 }]
        blocked.nested = 'no'
        local_table = 1
        good = true
        [[config.features.steps]]
        name = 'a'
    "#;
    let b = r#"[config.features]
        missing = 0
        placeholder = 12.0
        assigned = 15
        branch.nested = 1
        array = [2, 1]
        expr = '${core.b}'
        rows = [{ y = 2, x = 1 }]
        good = '/*unset*/'
        [[config.features.steps]]
        name = 'b'
    "#;
    let original = "[features]\nplaceholder = '/*unset*/'\nassigned = 12\nblocked = 0\nlocal_table = { x = 2 }\n";
    let mut outputs = Vec::new();
    for (one, two) in [(a, b), (b, a)] {
        d.write("local.toml", original);
        d.write("suites/a/setup.toml", one);
        d.write("suites/b/setup.toml", two);
        let (raw, report) = d.run();
        assert_eq!(
            keys(&report, "conflict"),
            [
                "features.array",
                "features.assigned",
                "features.branch",
                "features.expr",
                "features.missing",
                "features.placeholder",
                "features.steps"
            ]
        );
        assert_eq!(keys(&report, "error"), ["features.blocked", "features.local_table"]);
        assert!(keys(&report, "unset").is_empty() && keys(&report, "override").is_empty());
        assert!(report.iter().filter(|d| d.kind == "conflict").all(|d| d.sources.len() == 2));
        let result: toml::Table = toml::from_str(&raw).unwrap();
        let features = &result["features"];
        assert_eq!(features["placeholder"].as_str(), Some("/*unset*/"));
        assert_eq!(features["assigned"].as_integer(), Some(12));
        assert_eq!(features["blocked"].as_integer(), Some(0));
        assert_eq!(features["local_table"]["x"].as_integer(), Some(2));
        assert_eq!(features["good"].as_bool(), Some(true));
        assert_eq!(features["rows"][0]["y"].as_integer(), Some(2));
        for absent in ["missing", "branch", "array", "expr", "steps"] {
            assert!(features.get(absent).is_none());
        }
        outputs.push(raw);
    }
    assert_eq!(outputs[0], outputs[1]);
}

#[test]
fn retains_dotted_inline_and_implicit_table_layout_and_literal_segments() {
    let d = Deployment::new();
    d.write("local.toml", "# header\r\nfeatures.'a.b' = '/*unset*/' # literal\r\nkeep   = 1\r\nfeatures.a.b = 2\r\n[features.extra.child] # notes\r\nobj = { sub.x = '/*unset*/', untouched=3 }\r\nempty = {}\r\n[core] # last");
    d.write(
        "setup.toml",
        r#"
        config.features.'a.b' = 1
        config.features.a.b = 2
        config.features.a.c = 3
        config.features.extra.other = true
        config.features.extra.child.obj = { sub.x = 4, sub.y = 5, new = 6 }
        config.features.extra.child.empty = { one = 1, two = 2 }
        config.core.item = 7
    "#,
    );
    let (raw, report) = d.run();
    assert!(raw.contains("# header\r\nfeatures.'a.b' = 1 # literal\r\nkeep   = 1\r\nfeatures.a.b = 2\r\n"));
    assert!(raw.contains("sub.x = 4, untouched=3 }"));
    assert!(!raw.replace("\r\n", "").contains('\n'));
    assert!(keys(&report, "filled").contains(&r#"features["a.b"]"#));
    let result: toml::Table = toml::from_str(&raw).unwrap();
    assert_eq!(result["features"]["a"]["c"].as_integer(), Some(3));
    let extra = &result["features"]["extra"];
    assert_eq!(extra["other"].as_bool(), Some(true));
    assert_eq!(extra["child"]["obj"]["sub"]["y"].as_integer(), Some(5));
    assert_eq!(extra["child"]["obj"]["new"].as_integer(), Some(6));
    assert_eq!(extra["child"]["empty"]["two"].as_integer(), Some(2));
    assert_eq!(result["core"]["item"].as_integer(), Some(7));
}

#[test]
fn isolates_invalid_sources_and_recomputes_without_removing_local_choices() {
    let d = Deployment::new();
    d.write("setup.toml", "config.features.bad = 1\nextra = 'not allowed'");
    d.write("suites/bad/setup.toml", "config.features.api_token = 'broken-secret' ]");
    d.write("suites/over/setup.toml", "config.features.bad = 2\nconfig.core.bad = true");
    d.write("suites/bad.id/setup.toml", "config.features.bad = 3");
    d.write("suites/other/nested/setup.toml", "config.features.bad = 4");
    d.write("suites/empty/setup.toml", "");
    d.write("suites/legacy/setup.toml", "[features]\nbad = 6");
    d.write("suites/good/setup.md", "config.features.bad = 5");
    d.write("suites/good/setup.toml", "config.features.api_token = 'private-value'");
    let (raw, report) = d.run();
    let result: toml::Table = toml::from_str(&raw).unwrap();
    assert_eq!(result["features"]["api_token"].as_str(), Some("private-value"));
    assert!(result.get("core").is_none() && result["features"].get("bad").is_none());
    let serialized = serde_json::to_string(&report).unwrap();
    assert!(!serialized.contains("broken-secret") && !serialized.contains("private-value"));
    for path in ["setup.toml", "suites/bad/setup.toml", "suites/over/setup.toml", "suites/legacy/setup.toml", "suites/bad.id"] {
        assert!(
            report
                .iter()
                .any(|diag| diag.kind == "error" && std::path::Path::new(&diag.sources[0].0) == d.0.join(path))
        );
    }
    d.write("local.toml", "");
    assert_eq!(d.run().0, raw);
    fs::remove_dir_all(d.0.join("suites")).unwrap();
    let (again, report) = d.run();
    assert_eq!(again, raw);
    assert!(report.iter().any(|d| d.kind == "error" && d.sources[0].0.ends_with("suites")));
    assert!(keys(&report, "source").is_empty());
}

#[test]
fn empty_manifests_need_no_file_and_failed_creation_reports_no_additions() {
    let d = Deployment::new();
    d.write("suites/blank/setup.toml", "# nothing to configure\n");
    let local = d.0.join("local.toml");
    let (raw, report) = d.run();
    assert!(raw.is_empty() && report.is_empty());
    assert!(!local.exists());

    d.write("setup.toml", "config.features.x = '/*unset*/'");
    d.write("not-a-directory", "keep");
    let mut report = Vec::new();
    let target = d.0.join("not-a-directory/local.toml");
    let error = compile(&d.0, None, &target, None, &mut report).unwrap_err();
    assert!(!error.is::<InvalidLocal>());
    assert_eq!(fs::read_to_string(d.0.join("not-a-directory")).unwrap(), "keep");
    assert_eq!(keys(&report, "source"), ["features.x"]);
    assert!(keys(&report, "added").is_empty() && keys(&report, "unset").is_empty());
}

#[cfg(unix)]
#[test]
fn linked_package_directory_and_linked_manifest_cannot_supply_values() {
    use std::os::unix::fs::symlink;
    let d = Deployment::new();
    d.write("outside/setup.toml", "features.crossed = true");
    fs::create_dir(d.0.join("suites/linkedfile")).unwrap();
    symlink(d.0.join("outside"), d.0.join("suites/linkeddir")).unwrap();
    symlink(d.0.join("outside/setup.toml"), d.0.join("suites/linkedfile/setup.toml")).unwrap();
    d.write("suites/valid/setup.toml", "config.features.good = 1");
    let (raw, report) = d.run();
    let result: toml::Table = toml::from_str(&raw).unwrap();
    assert_eq!(result["features"]["good"].as_integer(), Some(1));
    assert!(result["features"].get("crossed").is_none());
    for path in ["suites/linkeddir", "suites/linkedfile/setup.toml"] {
        assert!(
            report
                .iter()
                .any(|diag| diag.kind == "error" && std::path::Path::new(&diag.sources[0].0) == d.0.join(path))
        );
    }
}

#[test]
fn invalid_local_or_changed_revision_never_publishes_planned_values() {
    let d = Deployment::new();
    d.write("setup.toml", "config.core.path = 'new'\nconfig.features.unset = '/*unset*/'");
    let local = d.0.join("local.toml");
    for (observed, disk, malformed) in [
        (None, "external = true", false),
        (Some(""), "external = true", false),
        (Some("core.path = '/*unset*/'"), "core.path = 'external'", false),
        (Some("api_token = 'private' ]"), "api_token = 'private' ]", true),
    ] {
        d.write("local.toml", disk);
        let mut report = Vec::new();
        let err = compile(&d.0, None, &local, observed, &mut report).unwrap_err();
        assert_eq!(err.is::<InvalidLocal>(), malformed);
        assert!(!format!("{err:?}{report:?}").contains("private"));
        assert_eq!(fs::read_to_string(&local).unwrap(), disk);
        assert!(keys(&report, "added").is_empty() && keys(&report, "filled").is_empty());
        assert!(keys(&report, "unset").is_empty());
        assert!(keys(&report, "source").contains(&"core.path"));
    }
}
