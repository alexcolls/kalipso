//! Unit tests for `src/skills.rs`. Compiled as its `tests` module through the `#[path]` there, so
//! they reach private items.

use super::*;
use crate::term::Kind;

/// A fresh HOME (with Claude Code's folder in it) and project, under the temp folder.
fn dirs(name: &str) -> (Dirs, PathBuf) {
    let top = std::env::temp_dir().join(format!("kalipso-skills-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&top);
    let home = top.join("home");
    let dirs = Dirs {
        claude: home.join(".claude"),
        home,
        root: top.join("project"),
    };
    fs::create_dir_all(&dirs.claude).unwrap();
    fs::create_dir_all(&dirs.root).unwrap();
    (dirs, top)
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn skill(folder: &Path, name: &str, description: &str) {
    write(
        &folder.join(name).join("SKILL.md"),
        &format!("---\nname: {name}\ndescription: {description}\n---\n\n# {name}\n"),
    );
}

fn spec(program: &str) -> &'static Spec {
    spec_of(program).unwrap()
}

/// Each skill's name and whether it's on.
fn states(skills: &[Skill]) -> Vec<(&str, bool)> {
    (skills.iter())
        .map(|skill| (skill.name.as_str(), skill.on))
        .collect()
}

#[test]
fn reads_names_and_descriptions_in_the_shapes_skills_write_them() {
    let folded = "---\nname: alpha\ndescription: >\n  Forces the laziest\n  solution.\nlicense: MIT\n---\nbody";
    assert_eq!(
        frontmatter(folded),
        (Some("alpha".into()), "Forces the laziest solution.".into())
    );
    let quoted = "---\nname: 'beta'\ndescription: \"Use when \\\"asked\\\"\"\n---\n";
    assert_eq!(
        frontmatter(quoted),
        (Some("beta".into()), "Use when \"asked\"".into())
    );
    assert_eq!(frontmatter("# no frontmatter\n"), (None, String::new()));
}

#[test]
fn finds_each_agents_skills_and_which_are_off() {
    let (dirs, top) = dirs("find");
    let user = dirs.claude.join("skills");
    skill(&user, "alpha", "the user's");
    skill(&dirs.root.join(".claude/skills"), "alpha", "the project's");
    skill(&user.join(".trash"), "gone", "hidden folders are skipped");
    // A plugin that's on, one that's off, and claude.ai's synced skills.
    let plugins = top.join("plugins");
    skill(&plugins.join("on/skills"), "tool", "a plugin's");
    skill(&plugins.join("off/skills"), "nope", "a plugin that's off");
    let installed = json!({"version": 2, "plugins": {
        "on@market": [{"scope": "user", "installPath": plugins.join("on")}],
        "off@market": [{"scope": "user", "installPath": plugins.join("off")}],
    }});
    write(
        &dirs.claude.join("plugins/installed_plugins.json"),
        &installed.to_string(),
    );
    write(
        &dirs.claude.join("settings.json"),
        r#"{"enabledPlugins": {"on@market": true, "off@market": false},
            "skillOverrides": {"on:tool": "off", "alpha": "off", "docx": "name-only"}}"#,
    );
    write(
        &user.join("synced/bucket/manifest.json"),
        r#"{"skills": [{"name": "docx", "description": "Word files"}]}"#,
    );
    let synced = dirs.claude.join("plugins/synced/bucket");
    skill(&synced.join("rules/skills"), "rules", "a synced plugin's");
    skill(&synced.join("rules~g2/skills"), "rules", "another copy");
    let claude = list(spec("claude"), &dirs);
    assert_eq!(
        states(&claude),
        [
            ("alpha", false),
            ("docx", true),
            ("on:tool", true),
            ("rules:rules", true)
        ]
    );
    assert_eq!(claude[0].description, "the project's", "the project's wins");
    let locked: Vec<bool> = claude.iter().map(|skill| skill.locked).collect();
    assert_eq!(
        locked,
        [false, false, true, true],
        "a plugin's skills go with it"
    );

    // Codex: its own bundled skills, the shared folder, and a path entry that turns one off.
    skill(
        &dirs.home.join(".codex/skills/.system"),
        "imagegen",
        "bundled",
    );
    let shared = dirs.home.join(".agents/skills");
    skill(&shared, "solana", "shared");
    let path = shared.join("solana/SKILL.md");
    let config =
        format!("[tui]\nx = true\n\n[[skills.config]]\npath = {path:?}\nenabled = false\n");
    write(&dirs.home.join(".codex/config.toml"), &config);
    let codex = list(spec("codex"), &dirs);
    assert_eq!(states(&codex), [("imagegen", true), ("solana", false)]);

    let programs = |open: &[&str]| -> Vec<&str> {
        (agents(&dirs, open).iter())
            .map(|spec| spec.program)
            .collect()
    };
    assert_eq!(
        programs(&[]),
        ["claude", "codex"],
        "only the agents the user has"
    );
    assert_eq!(
        programs(&["goose"]),
        ["claude", "codex", "goose"],
        "and those in a tab"
    );
    fs::remove_dir_all(top).unwrap();
}

#[test]
fn turns_a_skill_off_and_on_in_each_agents_own_config() {
    let (dirs, top) = dirs("switch");
    let round_trip = |program: &str, file: &Path, original: &str, check: &dyn Fn(&str)| {
        write(file, original);
        set(spec(program), &dirs, "x", false).unwrap();
        let changed = fs::read_to_string(file).unwrap();
        check(&changed);
        set(spec(program), &dirs, "x", true).unwrap();
        assert_eq!(
            fs::read_to_string(file).unwrap(),
            original,
            "{program} as it was"
        );
    };
    round_trip(
        "claude",
        &dirs.claude.join("settings.json"),
        "{\n  \"model\": \"opus\",\n  \"theme\": \"dark\"\n}\n",
        &|text| {
            let model = text.find("model").unwrap();
            assert!(
                text.find("theme").unwrap() > model,
                "keeps the order: {text}"
            );
            assert!(
                text.contains("\"skillOverrides\": {\n    \"x\": \"off\""),
                "{text}"
            );
        },
    );
    round_trip(
        "codex",
        &dirs.home.join(".codex/config.toml"),
        "[tui]\nscreen_reader_detection_done = true\n",
        &|text| assert!(codex_off(text).contains("x"), "{text}"),
    );
    round_trip(
        "qwen",
        &dirs.home.join(".qwen/settings.json"),
        "{\n  \"skills\": {\n    \"disabled\": [\n      \"a\"\n    ]\n  }\n}\n",
        &|text| assert!(text.contains("\"a\",\n      \"x\""), "{text}"),
    );
    round_trip(
        "opencode",
        &dirs.home.join(".config/opencode/opencode.jsonc"),
        "{\n  \"$schema\": \"https://opencode.ai/config.json\"\n}",
        &|text| {
            let config: Value = serde_json::from_str(text).unwrap();
            let rule = json!({"action": "skill", "resource": "x", "effect": "deny"});
            assert_eq!(config["permissions"], json!([rule]));
        },
    );
    // A switch that turns a skill back on that Codex's own menu turned off.
    let path = "/somewhere/x/SKILL.md";
    let codex = format!("[[skills.config]]\npath = \"{path}\"\nenabled = false\n");
    assert!(codex_off(&codex).contains("x"));
    assert!(!codex_off(&codex_set(&codex, "x", true)).contains("x"));

    let copilot = dirs.home.join(".copilot/settings.json");
    set(spec("copilot"), &dirs, "x", false).unwrap();
    let saved: Value = serde_json::from_str(&fs::read_to_string(&copilot).unwrap()).unwrap();
    assert_eq!(saved, json!({"disabledSkills": ["x"]}), "made when missing");

    let commented = "{\n  // mine\n  \"skillOverrides\": {}\n}\n";
    write(&dirs.claude.join("settings.json"), commented);
    assert!(set(spec("claude"), &dirs, "x", false).is_err());
    let after = fs::read_to_string(dirs.claude.join("settings.json")).unwrap();
    assert_eq!(after, commented, "a file it can't read is left alone");
    assert!(
        set(spec("cursor-agent"), &dirs, "x", false).is_err(),
        "no switch"
    );
    fs::remove_dir_all(top).unwrap();
}

#[test]
fn reads_the_skills_a_conversation_called() {
    let (dirs, top) = dirs("used");
    let transcript = dirs.root.join("chat.jsonl");
    let lines = [
        r#"{"type":"user","message":{"content":"<command-name>/ponytail:ponytail</command-name>"}}"#,
        r#"{"message":{"content":[{"type":"tool_use","id":"t","name":"Skill","input":{"skill":"solana-dev"}}]}}"#,
        r#"{"type":"user","message":{"content":"no skill here"}}"#,
    ];
    write(&transcript, &lines.join("\n"));
    let used = used(&transcript);
    assert_eq!(used.len(), 2, "{used:?}");
    assert!(named(&used, "ponytail:ponytail") && named(&used, "x:solana-dev"));
    assert!(!named(&used, "simplify"));
    fs::remove_dir_all(top).unwrap();
}

#[test]
fn every_skills_agent_runs_in_a_tab() {
    for spec in &SPECS {
        assert!(
            Kind::all().any(|kind| kind.name() == spec.program),
            "{}",
            spec.program
        );
    }
}

#[test]
fn lists_the_tabs_then_the_active_tabs_agent_first() {
    let tab = |number, kind, active| Running {
        number,
        title: format!("{number} {}", Kind::name(kind)),
        kind,
        session: None,
        active,
    };
    let codex = Kind::Agent(&crate::claude::AGENTS[0]);
    let tabs = [
        tab(1, Kind::Shell, false),
        tab(2, Kind::Claude, false),
        tab(3, codex, true),
    ];
    let skill = |name: &str, on| Skill {
        name: name.to_owned(),
        description: "does things".to_owned(),
        on,
        locked: false,
    };
    let mut view = View {
        agents: vec![
            (spec("claude"), vec![skill("ponytail:ponytail", true)]),
            (spec("codex"), vec![skill("solana", false)]),
            (spec("cursor-agent"), vec![skill("ponytail:ponytail", true)]),
        ],
        used: ["ponytail".to_owned()].into(),
        ..View::default()
    };
    let items = view.rebuild(&tabs);
    assert_eq!(
        items,
        [
            "Tab 2 claude · Claude Code",
            "Tab 3 codex · Codex",
            "Codex: 1 skill, 1 off",
            "$solana             does things",
            "Claude Code: 1 skill",
            "/ponytail:ponytail  Claude Code · used · does things",
            "Cursor CLI: 1 skill",
            "/ponytail:ponytail  Cursor CLI · does things",
        ]
    );
    let marks: Vec<_> = (0..items.len()).map(|index| view.mark(index)).collect();
    let (yes, no) = (Some(true), Some(false));
    assert_eq!(marks, [no, yes, None, no, None, yes, None, yes]);
    assert_eq!(
        view.rows[1],
        Row::Tab {
            number: 3,
            active: true
        }
    );
}
