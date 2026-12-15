//! Agent Skills, the SKILL.md folders coding agents read, for the footer's Skills popover. Each
//! agent finds them in its own folders, calls one with its own syntax, and turns one off in its
//! own config, which Kalipso edits as that agent's own skills menu would.

use std::collections::HashSet;
use std::fs;
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use unicode_width::UnicodeWidthStr;

use crate::panes::editor::write_atomic;
use crate::panes::term::Running;

/// Where an agent turns one skill off, in a file under HOME.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Switch {
    None,
    /// Claude Code's settings: `"skillOverrides": {"name": "off"}`.
    Claude,
    /// Codex's config.toml: `[[skills.config]]` entries with `name` and `enabled`.
    Codex,
    /// OpenCode's config: `"permissions": [{"action": "skill", "resource": name, "effect": "deny"}]`.
    OpenCode,
    /// A list of the names that are off, in this JSON file at this key path.
    List(&'static str, &'static [&'static str]),
}

/// A coding agent that reads skills.
pub struct Spec {
    /// Its program, as `term::Kind::name` gives it.
    pub program: &'static str,
    pub label: &'static str,
    /// Its folder under HOME: there, the user has this agent.
    config: &'static str,
    /// Where it finds skills, under HOME and under the project.
    home: &'static [&'static str],
    project: &'static [&'static str],
    /// What its prompt takes to call a skill, `{}` standing for the name. Empty if it can't.
    pub call: &'static str,
    pub switch: Switch,
}

const fn spec(
    program: &'static str,
    label: &'static str,
    config: &'static str,
    (home, project): (&'static [&'static str], &'static [&'static str]),
    call: &'static str,
    switch: Switch,
) -> Spec {
    Spec {
        program,
        label,
        config,
        home,
        project,
        call,
        switch,
    }
}

/// The agents in the Terminal pane's menu that read skills, as their docs and code said in
/// December 2026. Aider reads none.
pub static SPECS: [Spec; 11] = [
    // Plus its plugins' and the synced claude.ai skills: see `claude_extras`.
    spec(
        "claude",
        "Claude Code",
        ".claude",
        (&[".claude/skills"], &[".claude/skills"]),
        "/{} ",
        Switch::Claude,
    ),
    spec(
        "codex",
        "Codex",
        ".codex",
        (
            &[".agents/skills", ".codex/skills", ".codex/skills/.system"],
            &[".agents/skills", ".codex/skills"],
        ),
        "${} ",
        Switch::Codex,
    ),
    // A skill counts once it's picked from the menu that @ opens, so this leaves it open.
    spec(
        "opencode",
        "OpenCode",
        ".config/opencode",
        (
            &[
                ".config/opencode/skills",
                ".claude/skills",
                ".agents/skills",
            ],
            &[".opencode/skills", ".claude/skills", ".agents/skills"],
        ),
        "@{}",
        Switch::OpenCode,
    ),
    spec(
        "cursor-agent",
        "Cursor CLI",
        ".cursor",
        (
            &[
                ".cursor/skills",
                ".cursor/skills-cursor",
                ".claude/skills",
                ".agents/skills",
            ],
            &[".cursor/skills", ".claude/skills", ".agents/skills"],
        ),
        "/{} ",
        Switch::None,
    ),
    spec(
        "copilot",
        "Copilot CLI",
        ".copilot",
        (
            &[".copilot/skills", ".agents/skills"],
            &[".github/skills", ".claude/skills", ".agents/skills"],
        ),
        "/{} ",
        Switch::List(".copilot/settings.json", &["disabledSkills"]),
    ),
    spec(
        "agy",
        "Antigravity CLI",
        ".gemini",
        (
            &[".gemini/config/skills", ".gemini/skills", ".agents/skills"],
            &[".agents/skills", ".agent/skills"],
        ),
        "/{} ",
        Switch::None,
    ),
    spec(
        "qwen",
        "Qwen Code",
        ".qwen",
        (
            &[".qwen/skills", ".agents/skills"],
            &[".qwen/skills", ".agents/skills"],
        ),
        "/{} ",
        Switch::List(".qwen/settings.json", &["skills", "disabled"]),
    ),
    // Amp starts skills itself, and since May 2026 has no command for them, so this asks.
    spec(
        "amp",
        "Amp",
        ".config/amp",
        (
            &[
                ".config/agents/skills",
                ".agents/skills",
                ".config/amp/skills",
                ".claude/skills",
            ],
            &[".agents/skills", ".claude/skills"],
        ),
        "Use the {} skill ",
        Switch::None,
    ),
    // Runs them only from its Ctrl+P menu. ponytail: no switch, as its global config file
    // couldn't be confirmed; its `options.disabled_skills` goes here once it is.
    spec(
        "crush",
        "Crush",
        ".config/crush",
        (
            &[
                ".config/agents/skills",
                ".config/crush/skills",
                ".agents/skills",
                ".claude/skills",
            ],
            &[".agents/skills", ".crush/skills", ".claude/skills"],
        ),
        "",
        Switch::None,
    ),
    spec(
        "goose",
        "Goose",
        ".config/goose",
        (
            &[".agents/skills", ".config/goose/skills", ".claude/skills"],
            &[".agents/skills", ".goose/skills", ".claude/skills"],
        ),
        "/skills {} ",
        Switch::None,
    ),
    spec(
        "droid",
        "Droid",
        ".factory",
        (
            &[".factory/skills", ".agents/skills"],
            &[".factory/skills", ".agents/skills"],
        ),
        "/{} ",
        Switch::List(".factory/settings.json", &["disabledSkills"]),
    ),
];

/// The agent `program` is, if it reads skills.
pub fn spec_of(program: &str) -> Option<&'static Spec> {
    SPECS.iter().find(|spec| spec.program == program)
}

/// The folders skills are looked for under.
pub struct Dirs {
    pub home: PathBuf,
    /// Claude Code's own folder, `~/.claude` unless `CLAUDE_CONFIG_DIR` says otherwise.
    pub claude: PathBuf,
    pub root: PathBuf,
}

impl Dirs {
    /// `path` under HOME, Claude Code's folder standing in for `.claude` in its own rows.
    fn home(&self, spec: &Spec, path: &str) -> PathBuf {
        match path.strip_prefix(".claude") {
            Some(rest) if spec.program == "claude" => {
                self.claude.join(rest.trim_start_matches('/'))
            }
            _ => self.home.join(path),
        }
    }
}

pub struct Skill {
    /// As its agent calls it, such as `ponytail:ponytail` for a Claude plugin's.
    pub name: String,
    pub description: String,
    pub on: bool,
    /// A Claude plugin's, which goes on and off with its plugin, not by itself.
    pub locked: bool,
}

/// The agents the user has: their folder is in HOME, or a tab runs them.
pub fn agents(dirs: &Dirs, open: &[&str]) -> Vec<&'static Spec> {
    (SPECS.iter())
        .filter(|spec| open.contains(&spec.program) || dirs.home(spec, spec.config).is_dir())
        .collect()
}

/// `spec`'s skills, by name, and whether each is on. ponytail: the project's folders, then
/// HOME's, the first of a name winning, rather than each agent's own precedence.
pub fn list(spec: &Spec, dirs: &Dirs) -> Vec<Skill> {
    let mut found = Vec::new();
    for folder in (spec.project.iter().map(|path| dirs.root.join(path)))
        .chain(spec.home.iter().map(|path| dirs.home(spec, path)))
    {
        scan(&folder, "", &mut found);
    }
    if spec.program == "claude" {
        claude_extras(dirs, &mut found);
    }
    let off = off(spec, dirs);
    for skill in &mut found {
        skill.on = skill.locked || !named(&off, &skill.name);
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

/// Adds a skill to `found`, unless one of that name is there already.
fn add(found: &mut Vec<Skill>, name: String, description: String, locked: bool) {
    if !found.iter().any(|skill| skill.name == name) {
        let on = true;
        found.push(Skill {
            name,
            description,
            on,
            locked,
        });
    }
}

/// Whether `names` holds `name`, or the part after its `plugin:` prefix.
pub fn named(names: &HashSet<String>, name: &str) -> bool {
    names.contains(name) || (name.split_once(':')).is_some_and(|(_, bare)| names.contains(bare))
}

/// Adds each skill folder in `folder` to `found`. A plugin's are called with the `prefix`
/// `plugin:`, and locked. Hidden folders are skipped.
fn scan(folder: &Path, prefix: &str, found: &mut Vec<Skill>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let folder_name = entry.file_name().to_string_lossy().into_owned();
        if folder_name.starts_with('.') {
            continue;
        }
        let Ok(text) = fs::read_to_string(entry.path().join("SKILL.md")) else {
            continue;
        };
        let (name, description) = frontmatter(&text);
        let name = format!("{prefix}{}", name.unwrap_or(folder_name));
        add(found, name, description, !prefix.is_empty());
    }
}

/// A SKILL.md's `name` and `description`, from the YAML between its `---` lines: plain, quoted,
/// or a `>` or `|` block.
pub fn frontmatter(text: &str) -> (Option<String>, String) {
    let mut lines = text.lines();
    if lines.next().map(str::trim_end) != Some("---") {
        return (None, String::new());
    }
    let (mut name, mut description, mut block) = (None, String::new(), false);
    for line in lines.take_while(|line| line.trim_end() != "---") {
        if block && (line.is_empty() || line.starts_with([' ', '\t'])) {
            if !line.trim().is_empty() {
                if !description.is_empty() {
                    description.push(' ');
                }
                description.push_str(line.trim());
            }
            continue;
        }
        block = false;
        if let Some(value) = line.strip_prefix("name:") {
            name = Some(unquote(value)).filter(|name| !name.is_empty());
        } else if let Some(value) = line.strip_prefix("description:") {
            let value = value.trim();
            block = value.starts_with(['>', '|']);
            if !block {
                description = unquote(value);
            }
        }
    }
    (name, description)
}

fn unquote(value: &str) -> String {
    let value = value.trim();
    for quote in ['"', '\''] {
        if let Some(inner) = (value.strip_prefix(quote)).and_then(|v| v.strip_suffix(quote)) {
            return match quote {
                '"' => inner.replace("\\\"", "\""),
                _ => inner.replace("''", "'"),
            };
        }
    }
    value.to_owned()
}

/// Claude Code's other skills: those of the plugins it has turned on, called `plugin:skill`, and
/// the claude.ai skills and plugins it synced for the account signed in last.
fn claude_extras(dirs: &Dirs, found: &mut Vec<Skill>) {
    let settings = [
        dirs.claude.join("settings.json"),
        dirs.root.join(".claude/settings.json"),
        dirs.root.join(".claude/settings.local.json"),
    ];
    let mut enabled = serde_json::Map::new();
    for file in settings {
        let config = read_json(&file).unwrap_or_default();
        if let Some(plugins) = config.get("enabledPlugins").and_then(Value::as_object) {
            enabled.extend(plugins.clone());
        }
    }
    let installed = read_json(&dirs.claude.join("plugins/installed_plugins.json"));
    let installed = installed.unwrap_or_default();
    for (id, installs) in installed["plugins"].as_object().into_iter().flatten() {
        if enabled.get(id) != Some(&Value::Bool(true)) {
            continue;
        }
        let plugin = id.split('@').next().unwrap_or(id);
        for install in installs.as_array().into_iter().flatten() {
            let elsewhere =
                (install["projectPath"].as_str()).is_some_and(|path| dirs.root != Path::new(path));
            if let Some(path) = install["installPath"].as_str()
                && !elsewhere
            {
                scan(
                    &Path::new(path).join("skills"),
                    &format!("{plugin}:"),
                    found,
                );
            }
        }
    }
    let synced = (fs::read_dir(dirs.claude.join("skills/synced"))
        .into_iter()
        .flatten())
    .flatten()
    .map(|entry| entry.path().join("manifest.json"))
    .filter_map(|file| Some((file.metadata().ok()?.modified().ok()?, file)))
    .max();
    let Some((_, manifest)) = synced else {
        return;
    };
    // By their own names. ponytail: Claude Code calls one `anthropic-skills:name` when that name
    // is taken, by a bundled skill too, which isn't on disk to check.
    for skill in (read_json(&manifest).unwrap_or_default())["skills"]
        .as_array()
        .into_iter()
        .flatten()
    {
        if let Some(name) = skill["name"].as_str() {
            let description = skill["description"].as_str().unwrap_or_default();
            add(found, name.to_owned(), description.to_owned(), false);
        }
    }
    // The same account's plugins, in a folder of the same name. `name~g2` is another copy.
    let bucket = manifest
        .parent()
        .and_then(Path::file_name)
        .unwrap_or_default();
    let plugins = fs::read_dir(dirs.claude.join("plugins/synced").join(bucket));
    let mut plugins: Vec<_> = plugins.into_iter().flatten().flatten().collect();
    plugins.sort_by_key(|entry| entry.file_name());
    for entry in plugins {
        let folder = entry.file_name().to_string_lossy().into_owned();
        let plugin = folder.split('~').next().unwrap_or_default();
        if !plugin.starts_with('.') && entry.path().is_dir() {
            scan(&entry.path().join("skills"), &format!("{plugin}:"), found);
        }
    }
}

/// The file `spec`'s switch is in. ponytail: only the user's, so a project's own config that
/// turns a skill off isn't shown; reading it too is how to show that.
fn switch_file(spec: &Spec, dirs: &Dirs) -> Option<PathBuf> {
    Some(match spec.switch {
        Switch::None => return None,
        Switch::Claude => dirs.claude.join("settings.json"),
        Switch::Codex => dirs.home.join(".codex/config.toml"),
        Switch::OpenCode => {
            let dir = dirs.home.join(".config/opencode");
            (["opencode.json", "opencode.jsonc"].map(|name| dir.join(name)))
                .into_iter()
                .find(|file| file.is_file())
                .unwrap_or_else(|| dir.join("opencode.json"))
        }
        Switch::List(file, _) => dirs.home.join(file),
    })
}

/// The skills `spec`'s config turns off.
fn off(spec: &Spec, dirs: &Dirs) -> HashSet<String> {
    let Some(file) = switch_file(spec, dirs) else {
        return HashSet::new();
    };
    if spec.switch == Switch::Codex {
        return codex_off(&fs::read_to_string(file).unwrap_or_default());
    }
    let config = read_json(&file).unwrap_or_default();
    let names = |value: &Value| -> Vec<String> {
        (value.as_array().into_iter().flatten())
            .filter_map(|name| Some(name.as_str()?.to_owned()))
            .collect()
    };
    match spec.switch {
        Switch::Claude => (config["skillOverrides"].as_object().into_iter().flatten())
            .filter(|(_, state)| *state == "off")
            .map(|(name, _)| name.clone())
            .collect(),
        Switch::List(_, path) => names(path.iter().fold(&config, |value, key| &value[*key]))
            .into_iter()
            .collect(),
        Switch::OpenCode => {
            let mut off = HashSet::new();
            // The older shape, which OpenCode still reads.
            for (name, effect) in config["permission"]["skill"]
                .as_object()
                .into_iter()
                .flatten()
            {
                if effect == "deny" {
                    off.insert(name.clone());
                }
            }
            // ponytail: exact names, not the globs a rule may also hold.
            for rule in config["permissions"].as_array().into_iter().flatten() {
                if let ("skill", Some(name)) = (
                    rule["action"].as_str().unwrap_or_default(),
                    rule["resource"].as_str(),
                ) {
                    if rule["effect"] == "deny" {
                        off.insert(name.to_owned());
                    } else {
                        off.remove(name);
                    }
                }
            }
            off
        }
        Switch::None | Switch::Codex => HashSet::new(),
    }
}

/// Turns `name` on or off for every new session of `spec`'s agent, in its own config. A file
/// that doesn't read as JSON, such as one with comments, is left alone and the error says so.
pub fn set(spec: &Spec, dirs: &Dirs, name: &str, on: bool) -> Result<(), String> {
    let file = switch_file(spec, dirs)
        .ok_or_else(|| format!("{} has no switch for one skill", spec.label))?;
    let text = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(format!("Can't read {}: {err}", file.display())),
    };
    let text = if spec.switch == Switch::Codex {
        codex_set(&text, name, on)
    } else {
        let mut config =
            parse_json(&text).map_err(|err| format!("Can't change {}: {err}", file.display()))?;
        set_json(&mut config, spec.switch, name, on)
            .map_err(|err| format!("{}: {err}", file.display()))?;
        // Ends as it did, with a newline or without.
        let end = if text.is_empty() || text.ends_with('\n') {
            "\n"
        } else {
            ""
        };
        serde_json::to_string_pretty(&config).map_err(|err| err.to_string())? + end
    };
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir).map_err(|err| err.to_string())?;
    }
    write_atomic(&file, text.as_bytes())
        .map_err(|err| format!("Can't write {}: {err}", file.display()))
}

/// Changes `config` so `name` is on or off. What's left empty goes, so turning a skill off and
/// on again gives back the file as it was.
fn set_json(config: &mut Value, switch: Switch, name: &str, on: bool) -> Result<(), String> {
    match switch {
        Switch::Claude => {
            let overrides = entry(config, &["skillOverrides"], json!({}))?;
            let map = overrides.as_object_mut().expect("an object");
            if on {
                map.shift_remove(name);
            } else {
                map.insert(name.to_owned(), json!("off"));
            }
            if map.is_empty() {
                remove(config, &["skillOverrides"]);
            }
        }
        Switch::List(_, path) => {
            let list = entry(config, path, json!([]))?
                .as_array_mut()
                .expect("an array");
            list.retain(|known| known != name);
            if !on {
                list.push(json!(name));
            }
            if list.is_empty() {
                remove(config, path);
            }
        }
        Switch::OpenCode => {
            let deny = json!({"action": "skill", "resource": name, "effect": "deny"});
            let rules = entry(config, &["permissions"], json!([]))?
                .as_array_mut()
                .expect("an array");
            rules.retain(|rule| *rule != deny);
            if !on {
                rules.push(deny);
            }
            if rules.is_empty() {
                remove(config, &["permissions"]);
            }
            let old = (config.get_mut("permission"))
                .and_then(|permission| permission.get_mut("skill"))
                .and_then(Value::as_object_mut);
            if on
                && let Some(old) = old
                && old.get(name).is_some_and(|effect| effect == "deny")
            {
                old.shift_remove(name);
            }
        }
        Switch::None | Switch::Codex => {}
    }
    Ok(())
}

/// The value at `path` in `config`, made `empty` if it isn't there. An error if something of
/// another kind is.
fn entry<'a>(config: &'a mut Value, path: &[&str], empty: Value) -> Result<&'a mut Value, String> {
    let mut value = config;
    for (index, key) in path.iter().enumerate() {
        let map = value
            .as_object_mut()
            .ok_or_else(|| format!("{} isn't an object", path[..index].join(".")))?;
        let new = if index + 1 == path.len() {
            empty.clone()
        } else {
            json!({})
        };
        value = map.entry(*key).or_insert(new);
    }
    if std::mem::discriminant(value) != std::mem::discriminant(&empty) {
        return Err(format!("{} isn't what it should be", path.join(".")));
    }
    Ok(value)
}

/// Takes the key at `path` out of `config`.
fn remove(config: &mut Value, path: &[&str]) {
    if let Some((last, parents)) = path.split_last()
        && let Some(map) = (parents.iter())
            .try_fold(config, |value, key| value.get_mut(key))
            .and_then(Value::as_object_mut)
    {
        map.shift_remove(*last);
    }
}

fn read_json(file: &Path) -> Result<Value, String> {
    match fs::read_to_string(file) {
        Ok(text) => parse_json(&text),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(json!({})),
        Err(err) => Err(err.to_string()),
    }
}

fn parse_json(text: &str) -> Result<Value, String> {
    if text.trim().is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_str(text).map_err(|err| format!("{err}. Change it by hand."))
}

/// The skills Codex's `[[skills.config]]` entries leave off. Entries apply in order, the last
/// that names a skill winning. ponytail: a line scanner for the `key = value` lines Codex writes,
/// not a TOML parser.
pub fn codex_off(text: &str) -> HashSet<String> {
    let mut off = HashSet::new();
    let mut entry: Option<(Option<String>, bool)> = None;
    // A last header ends the last entry.
    for line in text.lines().map(str::trim).chain(["["]) {
        if line.starts_with('[') {
            if let Some((Some(name), enabled)) = entry.take() {
                if enabled {
                    off.remove(&name);
                } else {
                    off.insert(name);
                }
            }
            entry = (line == "[[skills.config]]").then_some((None, true));
        } else if let Some((name, enabled)) = &mut entry
            && let Some((key, value)) = line.split_once('=')
        {
            let value = value
                .split(" #")
                .next()
                .unwrap_or_default()
                .trim()
                .trim_matches('"');
            match key.trim() {
                "name" => *name = Some(value.to_owned()),
                // A path entry turns off the skill in that folder.
                "path" => {
                    *name = (Path::new(value).parent().and_then(Path::file_name))
                        .map(|folder| folder.to_string_lossy().into_owned())
                }
                "enabled" => *enabled = value == "true",
                _ => {}
            }
        }
    }
    off
}

/// Codex's config with `name` on or off. It takes back the entry it added the other way, so the
/// file doesn't grow with each switch, and adds one only if the skill isn't that way yet.
pub fn codex_set(text: &str, name: &str, on: bool) -> String {
    let quoted = name.replace('\\', "\\\\").replace('"', "\\\"");
    let added =
        |enabled: bool| format!("\n[[skills.config]]\nname = \"{quoted}\"\nenabled = {enabled}\n");
    let mut text = text.to_owned();
    let before = added(!on);
    if let Some(at) = text.rfind(&before) {
        text.replace_range(at..at + before.len(), "");
    }
    if codex_off(&text).contains(name) == on {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text += &added(on);
    }
    text
}

/// The skills a Claude Code conversation called: the Skill tool's calls, and `/name` typed in
/// it. Reads the whole transcript, which can be hundreds of MB, so not on the UI thread.
pub fn used(transcript: &Path) -> HashSet<String> {
    const MARKS: [(&str, char); 2] = [
        (r#""name":"Skill","input":{"skill":""#, '"'),
        ("<command-name>/", '<'),
    ];
    let mut names = HashSet::new();
    let Ok(file) = fs::File::open(transcript) else {
        return names;
    };
    for line in BufReader::new(file).split(b'\n').map_while(Result::ok) {
        let line = String::from_utf8_lossy(&line);
        for (mark, end) in MARKS {
            for (at, _) in line.match_indices(mark) {
                let name = line[at + mark.len()..]
                    .split(end)
                    .next()
                    .unwrap_or_default();
                if !name.is_empty() {
                    names.insert(name.to_owned());
                }
            }
        }
    }
    names
}

/// The widest a skill row gets, so the popover fits by its button.
const ROW_WIDTH: usize = 68;
const NAME_WIDTH: usize = 30;

/// What a row of the Skills popover is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Row {
    /// A tab that runs a skills agent, by its number.
    Tab { number: u64, active: bool },
    /// An agent's name and how many skills it has.
    Header,
    /// The `skill`th skill of the `agent`th agent.
    Skill { agent: usize, skill: usize },
}

/// The Skills popover: every agent's skills, and what each of its rows is.
#[derive(Default)]
pub struct View {
    pub agents: Vec<(&'static Spec, Vec<Skill>)>,
    pub rows: Vec<Row>,
    /// The skills the active Claude tab's conversation has called.
    pub used: HashSet<String>,
}

impl View {
    /// The rows for `tabs`: the tabs that run a skills agent, then each agent's skills, the
    /// active tab's agent first.
    pub fn rebuild(&mut self, tabs: &[Running]) -> Vec<String> {
        let mut items = Vec::new();
        self.rows.clear();
        for tab in tabs {
            if let Some(spec) = spec_of(tab.kind.name()) {
                items.push(format!("Tab {} · {}", tab.title, spec.label));
                self.rows.push(Row::Tab {
                    number: tab.number,
                    active: tab.active,
                });
            }
        }
        let active = tabs
            .iter()
            .find(|tab| tab.active)
            .map(|tab| tab.kind.name());
        let mut order: Vec<usize> = (0..self.agents.len()).collect();
        order.sort_by_key(|&agent| Some(self.agents[agent].0.program) != active);
        let shown = |spec: &Spec, skill: &Skill| match spec.call {
            "" => skill.name.clone(),
            call => call.replace("{}", &skill.name).trim_end().to_owned(),
        };
        let calls: Vec<String> = (self.agents.iter())
            .flat_map(|(spec, skills)| skills.iter().map(|skill| shown(spec, skill)))
            .collect();
        let width = (calls.iter().map(|call| call.width()).max())
            .unwrap_or(0)
            .min(NAME_WIDTH);
        for agent in order {
            let (spec, skills) = &self.agents[agent];
            let off = skills.iter().filter(|skill| !skill.on).count();
            let count = match skills.len() {
                0 => "no skills".to_owned(),
                1 => "1 skill".to_owned(),
                count => format!("{count} skills"),
            };
            items.push(match off {
                0 => format!("{}: {count}", spec.label),
                off => format!("{}: {count}, {off} off", spec.label),
            });
            self.rows.push(Row::Header);
            for (index, skill) in skills.iter().enumerate() {
                let call = shown(spec, skill);
                let used = spec.program == "claude" && named(&self.used, &skill.name);
                let mut note = if used { "used · " } else { "" }.to_owned();
                // A filter mixes the groups, so rows that would look alike say whose they are.
                if calls.iter().filter(|other| **other == call).count() > 1 {
                    note.insert_str(0, &format!("{} · ", spec.label));
                }
                let row = format!("{call:<width$}  {note}{}", skill.description);
                items.push(cut(&row, ROW_WIDTH));
                self.rows.push(Row::Skill {
                    agent,
                    skill: index,
                });
            }
        }
        items
    }

    /// The ✓ of row `index`: the tab skills go to, and the skills that are on.
    pub fn mark(&self, index: usize) -> Option<bool> {
        match *self.rows.get(index)? {
            Row::Tab { active, .. } => Some(active),
            Row::Skill { agent, skill } => Some(self.agents[agent].1[skill].on),
            Row::Header => None,
        }
    }
}

/// `text` cut to `width` columns, with … where it was cut.
fn cut(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.to_owned();
    }
    let mut out = String::new();
    for c in text.chars() {
        if out.width() + c.to_string().width() >= width {
            break;
        }
        out.push(c);
    }
    out.trim_end().to_owned() + "…"
}

#[cfg(test)]
#[path = "../../tests/unit/skills.rs"]
mod tests;
