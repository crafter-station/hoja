use std::env;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

const SKILLS_DIR_ENV: &str = "HOJA_SKILLS_DIR";
const DESCRIPTION_WIDTH: usize = 96;
const MAX_SKILL_FILE_BYTES: u64 = 256 * 1024;
const MAX_SKILL_TOTAL_BYTES: u64 = 2 * 1024 * 1024;

const CORE_SKILL: &str = include_str!("../skill-data/core/SKILL.md");
const CORE_COMMAND_REFERENCE: &str = include_str!("../skill-data/core/references/commands.md");
const ANNOTATE_SKILL: &str = include_str!("../skill-data/annotate/SKILL.md");
const REX_SKILL: &str = include_str!("../skill-data/rex/SKILL.md");
#[allow(dead_code)]
const STUB_SKILL: &str = include_str!("../skills/hoja/SKILL.md");

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillEntry {
    pub name: String,
    pub description: String,
    pub body: String,
    pub full_refs: String,
    pub hidden: bool,
    pub refs_dir: Option<PathBuf>,
}

#[derive(Debug, Default)]
struct Frontmatter {
    name: Option<String>,
    description: Option<String>,
    hidden: bool,
}

fn split_frontmatter(text: &str) -> (Option<&str>, &str) {
    let text = text.trim_start_matches('\u{feff}');
    let Some(rest) = text.strip_prefix("---\n") else {
        return (None, text);
    };
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end_matches(['\r', '\n']).trim() == "---" {
            let frontmatter = &rest[..offset];
            let body = &rest[offset + line.len()..];
            return (Some(frontmatter), body.trim_start_matches('\n'));
        }
        offset += line.len();
    }
    (None, text)
}

fn unquote(value: &str) -> String {
    let trimmed = value.trim();
    for quote in ['"', '\''] {
        if trimmed.len() >= 2 && trimmed.starts_with(quote) && trimmed.ends_with(quote) {
            return trimmed[1..trimmed.len() - 1].to_string();
        }
    }
    trimmed.to_string()
}

fn parse_frontmatter(raw: &str) -> Frontmatter {
    let mut parsed = Frontmatter::default();
    for line in raw.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = unquote(value);
        match key.trim() {
            "name" => parsed.name = Some(value).filter(|v| !v.is_empty()),
            "description" => parsed.description = Some(value).filter(|v| !v.is_empty()),
            "hidden" => parsed.hidden = value.eq_ignore_ascii_case("true"),
            _ => {}
        }
    }
    parsed
}

fn derived_description(body: &str) -> String {
    body.lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'))
        .unwrap_or_default()
        .to_string()
}

fn entry_from_text(fallback_name: &str, text: &str, refs: &str) -> Option<SkillEntry> {
    let (frontmatter, body) = split_frontmatter(text);
    let meta = frontmatter.map(parse_frontmatter).unwrap_or_default();
    let body = body.trim();
    if body.is_empty() {
        return None;
    }
    let name = meta
        .name
        .unwrap_or_else(|| fallback_name.to_string())
        .trim()
        .to_string();
    if name.is_empty() {
        return None;
    }
    let description = meta
        .description
        .unwrap_or_else(|| derived_description(body));
    Some(SkillEntry {
        name,
        description,
        body: format!("{body}\n"),
        full_refs: refs.trim().to_string(),
        hidden: meta.hidden,
        refs_dir: None,
    })
}

fn embedded_skills() -> Vec<SkillEntry> {
    [
        ("core", CORE_SKILL, CORE_COMMAND_REFERENCE),
        ("annotate", ANNOTATE_SKILL, ""),
        ("rex", REX_SKILL, ""),
    ]
    .into_iter()
    .filter_map(|(name, text, refs)| entry_from_text(name, text, refs))
    .collect()
}

fn override_dir() -> Option<PathBuf> {
    let raw = env::var(SKILLS_DIR_ENV).ok()?;
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let path = if let Some(rest) = raw.strip_prefix("~/") {
        match dirs::home_dir() {
            Some(home) => home.join(rest),
            None => PathBuf::from(raw),
        }
    } else {
        PathBuf::from(raw)
    };
    match fs::canonicalize(&path) {
        Ok(canonical) if canonical.is_dir() => Some(canonical),
        _ => None,
    }
}

fn read_regular_file(path: &Path, root: &Path, budget: &mut u64) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    let file_type = meta.file_type();
    if file_type.is_symlink() || !file_type.is_file() {
        return None;
    }
    let canonical = fs::canonicalize(path).ok()?;
    if !canonical.starts_with(root) {
        return None;
    }
    let limit = MAX_SKILL_FILE_BYTES.min(*budget);
    if limit == 0 {
        return None;
    }
    let file = fs::File::open(&canonical).ok()?;
    let mut buf = Vec::new();
    file.take(limit + 1).read_to_end(&mut buf).ok()?;
    let len = buf.len() as u64;
    if len > limit {
        return None;
    }
    *budget -= len;
    String::from_utf8(buf).ok()
}

fn reference_files(skill_dir: &Path) -> Vec<PathBuf> {
    let Ok(root) = fs::canonicalize(skill_dir) else {
        return Vec::new();
    };
    let refs = root.join("references");
    let Ok(meta) = fs::symlink_metadata(&refs) else {
        return Vec::new();
    };
    let file_type = meta.file_type();
    if file_type.is_symlink() || !file_type.is_dir() {
        return Vec::new();
    }
    let Ok(entries) = fs::read_dir(&refs) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.extension().map(|ext| ext == "md").unwrap_or(false))
        .collect();
    files.sort();
    files
}

fn read_reference_files(skill_dir: &Path) -> String {
    let Ok(root) = fs::canonicalize(skill_dir) else {
        return String::new();
    };
    let mut budget = MAX_SKILL_TOTAL_BYTES;
    let mut out = String::new();
    for file in reference_files(&root) {
        let Some(text) = read_regular_file(&file, &root, &mut budget) else {
            continue;
        };
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(text.trim());
        out.push('\n');
    }
    out
}

fn full_refs_for(skill: &SkillEntry) -> String {
    if !skill.full_refs.trim().is_empty() {
        return skill.full_refs.clone();
    }
    match &skill.refs_dir {
        Some(dir) => read_reference_files(dir),
        None => String::new(),
    }
}

fn discover_dir_skills(dir: &Path) -> Vec<SkillEntry> {
    let Ok(root) = fs::canonicalize(dir) else {
        return Vec::new();
    };
    if !root.is_dir() {
        return Vec::new();
    }
    let Ok(entries) = fs::read_dir(&root) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = Vec::new();
    for entry in entries.filter_map(|entry| entry.ok()) {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        let file_type = meta.file_type();
        if file_type.is_symlink() || !file_type.is_dir() {
            continue;
        }
        let Ok(canonical) = fs::canonicalize(&path) else {
            continue;
        };
        if !canonical.starts_with(&root) {
            continue;
        }
        dirs.push(canonical);
    }
    dirs.sort();
    let mut budget = MAX_SKILL_TOTAL_BYTES;
    let mut out = Vec::new();
    for skill_dir in dirs {
        let fallback = skill_dir
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("skill")
            .to_string();
        let skill_md = skill_dir.join("SKILL.md");
        let Some(text) = read_regular_file(&skill_md, &root, &mut budget) else {
            continue;
        };
        if let Some(entry) = entry_from_text(&fallback, &text, "") {
            out.push(SkillEntry {
                refs_dir: Some(skill_dir),
                ..entry
            });
        }
    }
    out
}

fn load_skills_with(dir: Option<&Path>) -> Vec<SkillEntry> {
    let mut skills = embedded_skills();
    let Some(dir) = dir else {
        return skills;
    };
    for extra in discover_dir_skills(dir) {
        match skills.iter_mut().find(|skill| skill.name == extra.name) {
            Some(slot) => *slot = extra,
            None => skills.push(extra),
        }
    }
    skills
}

pub fn load_skills() -> Vec<SkillEntry> {
    let dir = override_dir();
    load_skills_with(dir.as_deref())
}

pub fn visible_skills(skills: &[SkillEntry]) -> Vec<&SkillEntry> {
    skills.iter().filter(|skill| !skill.hidden).collect()
}

pub fn resolve_skill<'a>(skills: &'a [SkillEntry], name: &str) -> Option<&'a SkillEntry> {
    let name = name.trim();
    skills
        .iter()
        .find(|skill| skill.name.eq_ignore_ascii_case(name))
}

fn available_names(skills: &[SkillEntry]) -> String {
    if skills.is_empty() {
        return "none".to_string();
    }
    skills
        .iter()
        .map(|skill| skill.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

fn truncate(text: &str, limit: usize) -> String {
    let mut out: String = text.chars().take(limit).collect();
    if text.chars().count() > limit {
        out.push_str("...");
    }
    out
}

pub fn render_list_table(skills: &[SkillEntry]) -> String {
    let visible = visible_skills(skills);
    let name_width = visible
        .iter()
        .map(|skill| skill.name.chars().count())
        .max()
        .unwrap_or(0)
        .max("name".len());
    let mut out = format!("{:<name_width$}  {}\n", "name", "description");
    for skill in &visible {
        let description = truncate(&skill.description, DESCRIPTION_WIDTH);
        out.push_str(&format!("{:<name_width$}  {description}\n", skill.name));
    }
    out.push('\n');
    out.push_str("load one with `hoja skills get <name>`, add `--full` for the full reference.\n");
    out
}

pub fn render_skill(skill: &SkillEntry, full: bool) -> String {
    let mut out = skill.body.clone();
    if !out.ends_with('\n') {
        out.push('\n');
    }
    if full {
        let refs = full_refs_for(skill);
        if !refs.trim().is_empty() {
            out.push('\n');
            out.push_str(refs.trim_end());
            out.push('\n');
        }
    }
    out
}

fn skill_json(skill: &SkillEntry, full: bool) -> serde_json::Value {
    let mut map = serde_json::Map::new();
    map.insert("name".into(), skill.name.clone().into());
    map.insert("description".into(), skill.description.clone().into());
    map.insert("hidden".into(), skill.hidden.into());
    map.insert("body".into(), skill.body.clone().into());
    if full {
        let refs = full_refs_for(skill);
        if !refs.trim().is_empty() {
            map.insert("references".into(), refs.into());
        }
    }
    serde_json::Value::Object(map)
}

pub fn list_json(skills: &[SkillEntry]) -> serde_json::Value {
    serde_json::Value::Array(
        visible_skills(skills)
            .iter()
            .map(|skill| {
                serde_json::json!({
                    "name": skill.name,
                    "description": skill.description,
                })
            })
            .collect(),
    )
}

pub fn run_list(json: bool) -> Result<()> {
    let skills = load_skills();
    if json {
        println!("{}", serde_json::to_string_pretty(&list_json(&skills))?);
    } else {
        print!("{}", render_list_table(&skills));
    }
    Ok(())
}

pub fn run_get(name: Option<&str>, full: bool, all: bool, json: bool) -> Result<()> {
    let skills = load_skills();

    if all {
        let visible = visible_skills(&skills);
        if visible.is_empty() {
            bail!("no skills are installed");
        }
        if json {
            let payload: Vec<serde_json::Value> = visible
                .iter()
                .map(|skill| skill_json(skill, full))
                .collect();
            println!("{}", serde_json::to_string_pretty(&payload)?);
        } else {
            for (index, skill) in visible.iter().enumerate() {
                if index > 0 {
                    println!();
                }
                print!("{}", render_skill(skill, full));
            }
        }
        return Ok(());
    }

    let Some(requested) = name.map(str::trim).filter(|value| !value.is_empty()) else {
        bail!(
            "missing skill name. available: {}\nrun `hoja skills list` to see installed skills.",
            available_names(&skills)
        );
    };

    let Some(skill) = resolve_skill(&skills, requested) else {
        bail!(
            "unknown skill `{requested}`. available: {}",
            available_names(&skills)
        );
    };

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&skill_json(skill, full))?
        );
    } else {
        print!("{}", render_skill(skill, full));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    fn temp_skills_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let dir = env::temp_dir().join(format!(
            "hoja-skills-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("temp skills dir");
        dir
    }

    fn write_skill(dir: &Path, name: &str, content: &str) {
        let skill_dir = dir.join(name);
        fs::create_dir_all(&skill_dir).expect("skill dir");
        fs::write(skill_dir.join("SKILL.md"), content).expect("skill file");
    }

    #[test]
    fn embedded_skills_include_core_annotate_rex_with_valid_frontmatter() {
        let skills = embedded_skills();
        let names: Vec<&str> = skills.iter().map(|skill| skill.name.as_str()).collect();
        assert_eq!(names, ["core", "annotate", "rex"]);

        for skill in &skills {
            assert!(
                !skill.description.trim().is_empty(),
                "{} is missing a description",
                skill.name
            );
            assert!(
                !skill.body.trim().is_empty(),
                "{} is missing a body",
                skill.name
            );
            assert!(
                !skill.body.trim_start().starts_with("---"),
                "{} body still carries frontmatter",
                skill.name
            );
            assert!(
                skill.body.starts_with("# "),
                "{} body should start with a heading",
                skill.name
            );
            assert!(!skill.hidden, "{} should be visible", skill.name);
        }

        for raw in [CORE_SKILL, ANNOTATE_SKILL, REX_SKILL] {
            let (frontmatter, _) = split_frontmatter(raw);
            let frontmatter = frontmatter.expect("frontmatter block");
            let parsed = parse_frontmatter(frontmatter);
            assert!(parsed.name.is_some(), "missing name in frontmatter");
            assert!(
                parsed.description.is_some(),
                "missing description in frontmatter"
            );
        }

        let (frontmatter, _) = split_frontmatter(STUB_SKILL);
        let parsed = parse_frontmatter(frontmatter.expect("stub frontmatter"));
        assert_eq!(parsed.name.as_deref(), Some("hoja"));
        assert!(parsed.description.is_some(), "missing description in stub");
        assert!(!parsed.hidden, "dual-surface hoja skill should be discoverable");
    }

    #[test]
    fn core_full_includes_command_reference() {
        let skills = embedded_skills();
        let core = resolve_skill(&skills, "core").expect("core skill");
        assert!(core.full_refs.contains("hoja annot add"));
        assert!(core.full_refs.contains("hoja ctl status"));
        assert!(core.full_refs.contains("no match"));
        assert!(core.full_refs.contains("ambiguous"));

        let brief = render_skill(core, false);
        let full = render_skill(core, true);
        assert!(brief.starts_with("# hoja core"));
        assert!(!brief.contains("hoja annot rm"));
        assert!(full.starts_with(&brief));
        assert!(full.contains("## Exit codes"));
        assert!(full.len() > brief.len());
    }

    #[test]
    fn hidden_skills_omitted_from_list_but_fetchable_by_name() {
        let dir = temp_skills_dir("hidden");
        write_skill(
            &dir,
            "secret",
            "---\nname: secret\ndescription: Internal notes\nhidden: true\n---\n\n# secret\n\nOnly by name.\n",
        );

        let skills = load_skills_with(Some(&dir));
        let hidden = resolve_skill(&skills, "secret").expect("hidden skill resolves by name");
        assert!(hidden.hidden);
        assert!(render_skill(hidden, false).contains("Only by name."));

        assert!(
            visible_skills(&skills)
                .iter()
                .all(|skill| skill.name != "secret")
        );
        let table = render_list_table(&skills);
        assert!(!table.contains("secret"));
        assert!(table.contains("core"));

        let listed = list_json(&skills);
        let listed = listed.as_array().expect("array");
        assert!(listed.iter().all(|entry| entry["name"] != "secret"));
        assert!(listed.iter().any(|entry| entry["name"] == "core"));

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn hoja_skills_dir_override_loads_custom_skill() {
        let dir = temp_skills_dir("override");
        write_skill(
            &dir,
            "lab",
            "---\nname: lab\ndescription: Local lab playbook\n---\n\n# lab\n\nLocal body.\n",
        );
        fs::create_dir_all(dir.join("lab").join("references")).expect("references dir");
        fs::write(
            dir.join("lab").join("references").join("notes.md"),
            "# extra notes\n\nLocal reference body.\n",
        )
        .expect("reference file");

        let skills = load_skills_with(Some(&dir));
        let lab = resolve_skill(&skills, "lab").expect("custom skill loaded");
        assert_eq!(lab.description, "Local lab playbook");
        assert!(lab.body.contains("Local body."));
        assert!(!lab.hidden);
        assert!(
            lab.full_refs.is_empty(),
            "references must load lazily, not during discovery"
        );
        assert!(!render_skill(lab, false).contains("Local reference body."));
        assert!(render_skill(lab, true).contains("Local reference body."));
        assert_eq!(
            resolve_skill(&skills, "core").map(|skill| skill.name.as_str()),
            Some("core")
        );

        write_skill(
            &dir,
            "core",
            "---\nname: core\ndescription: Overridden core\n---\n\n# core\n\nOverridden body.\n",
        );
        let overridden = load_skills_with(Some(&dir));
        let core = resolve_skill(&overridden, "core").expect("core still resolves");
        assert_eq!(core.description, "Overridden core");
        assert!(core.body.contains("Overridden body."));
        assert_eq!(
            overridden
                .iter()
                .filter(|skill| skill.name == "core")
                .count(),
            1
        );
        assert!(resolve_skill(&overridden, "rex").is_some());

        let missing = load_skills_with(Some(Path::new("/nonexistent-hoja-skills-dir")));
        assert_eq!(missing.len(), 3);

        fs::remove_dir_all(&dir).ok();
    }

    #[cfg(unix)]
    #[test]
    fn hoja_skills_dir_rejects_symlinks_outside_root() {
        let dir = temp_skills_dir("symlink");
        let outside = temp_skills_dir("symlink-outside");
        write_skill(
            &dir,
            "good",
            "---\nname: good\ndescription: Safe skill\n---\n\n# good\n\nSafe body.\n",
        );
        write_skill(
            &outside,
            "escape",
            "---\nname: escape\ndescription: Escaped skill\n---\n\n# escape\n\nsecret payload\n",
        );
        std::os::unix::fs::symlink(outside.join("escape"), dir.join("escape"))
            .expect("skill dir symlink");
        fs::create_dir_all(dir.join("linked")).expect("linked dir");
        std::os::unix::fs::symlink(
            outside.join("escape").join("SKILL.md"),
            dir.join("linked").join("SKILL.md"),
        )
        .expect("skill md symlink");
        fs::create_dir_all(dir.join("good").join("references")).expect("references dir");
        fs::write(
            dir.join("good").join("references").join("own.md"),
            "# own\n\nlocal reference\n",
        )
        .expect("own reference");
        std::os::unix::fs::symlink(
            outside.join("escape").join("SKILL.md"),
            dir.join("good").join("references").join("leak.md"),
        )
        .expect("reference symlink");

        let skills = load_skills_with(Some(&dir));
        assert!(
            resolve_skill(&skills, "escape").is_none(),
            "symlinked skill dir outside root must be ignored"
        );
        assert!(
            resolve_skill(&skills, "linked").is_none(),
            "symlinked SKILL.md must be ignored"
        );
        let good = resolve_skill(&skills, "good").expect("good skill loads");
        assert!(good.body.contains("Safe body."));
        let full = render_skill(good, true);
        assert!(full.contains("local reference"), "{full:?}");
        assert!(
            !full.contains("secret payload"),
            "symlinked reference leaked outside root: {full:?}"
        );
        assert_eq!(
            resolve_skill(&skills, "core").map(|skill| skill.name.as_str()),
            Some("core")
        );

        fs::remove_dir_all(&dir).ok();
        fs::remove_dir_all(&outside).ok();
    }

    #[cfg(unix)]
    #[test]
    fn oversized_skill_files_are_skipped() {
        let dir = temp_skills_dir("oversized");
        write_skill(
            &dir,
            "tiny",
            "---\nname: tiny\ndescription: Small\n---\n\n# tiny\n\nSmall body.\n",
        );
        let huge = format!(
            "---\nname: huge\ndescription: Huge\n---\n\n# huge\n\n{}",
            "x".repeat(MAX_SKILL_FILE_BYTES as usize + 16)
        );
        write_skill(&dir, "huge", &huge);
        fs::create_dir_all(dir.join("tiny").join("references")).expect("references dir");
        fs::write(
            dir.join("tiny").join("references").join("big.md"),
            "y".repeat(MAX_SKILL_FILE_BYTES as usize + 16),
        )
        .expect("big reference");

        let skills = load_skills_with(Some(&dir));
        assert!(
            resolve_skill(&skills, "huge").is_none(),
            "oversized SKILL.md must be skipped"
        );
        let tiny = resolve_skill(&skills, "tiny").expect("tiny skill");
        assert!(tiny.body.contains("Small body."));
        assert!(
            !render_skill(tiny, true).contains("yyyy"),
            "oversized reference must be skipped"
        );

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn embedded_skills_have_no_em_dashes() {
        for (label, raw) in [
            ("core", CORE_SKILL),
            ("core/references/commands", CORE_COMMAND_REFERENCE),
            ("annotate", ANNOTATE_SKILL),
            ("rex", REX_SKILL),
            ("stub", STUB_SKILL),
        ] {
            assert!(
                !raw.contains('\u{2014}'),
                "{label} contains an em dash (U+2014)"
            );
            assert!(
                !raw.contains('\u{2013}'),
                "{label} contains an en dash (U+2013)"
            );
        }
    }
}
