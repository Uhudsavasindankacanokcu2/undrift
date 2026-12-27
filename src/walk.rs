use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::config::UndriftConfig;

const MAX_FILE_BYTES: u64 = 1024 * 1024; // 1 MiB

#[derive(Debug, Clone)]
pub struct RepoFile {
    pub rel_path: String,
    pub abs_path: PathBuf,
    pub content: String,
    pub line_count: usize,
    pub kind: FileKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Doc,
    Code,
    Manifest,
    Workflow,
    Sql,
    Other,
}

#[derive(Debug, Default)]
pub struct WalkResult {
    pub files: Vec<RepoFile>,
    pub all_files: BTreeMap<String, usize>, // rel_path -> line_count
    pub all_dirs: BTreeSet<String>,
    pub config: UndriftConfig,
}

fn is_skip_dir(name: &str) -> bool {
    matches!(
        name,
        ".git"
            | "node_modules"
            | "target"
            | "vendor"
            | "dist"
            | "build"
            | ".next"
            | ".nuxt"
            | "__pycache__"
            | ".venv"
            | "venv"
            | ".cache"
            | "coverage"
            | ".idea"
            | ".terraform"
    )
}

pub fn classify_file(rel: &str) -> FileKind {
    let lower = rel.to_ascii_lowercase();
    let base = Path::new(rel)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    if lower.starts_with(".github/workflows/")
        && (lower.ends_with(".yml") || lower.ends_with(".yaml"))
    {
        return FileKind::Workflow;
    }
    if matches!(
        base.as_str(),
        "cargo.toml"
            | "package.json"
            | "makefile"
            | "gnumakefile"
            | "go.mod"
            | "plugin.json"
            | "marketplace.json"
            | "gemini-extension.json"
            | "plugin.yaml"
            | ".env.example"
            | ".env.sample"
            | "dockerfile"
            | "docker-compose.yml"
            | "docker-compose.yaml"
            | "openapi.yaml"
            | "openapi.yml"
            | "openapi.json"
            | "swagger.yaml"
            | "swagger.json"
    ) {
        return FileKind::Manifest;
    }
    if lower.ends_with(".sql")
        && (lower.starts_with("migrations/")
            || lower.starts_with("db/")
            || lower.starts_with("sql/")
            || lower.starts_with("schema/")
            || lower.contains("/migrations/")
            || base == "schema.sql")
    {
        return FileKind::Sql;
    }
    if lower.ends_with(".md")
        || lower.ends_with(".mdc")
        || lower.starts_with(".clinerules/")
        || lower.starts_with(".windsurf/rules/")
    {
        return FileKind::Doc;
    }
    if lower.ends_with(".rs")
        || lower.ends_with(".go")
        || lower.ends_with(".ts")
        || lower.ends_with(".tsx")
        || lower.ends_with(".js")
        || lower.ends_with(".jsx")
        || lower.ends_with(".mjs")
        || lower.ends_with(".cjs")
        || lower.ends_with(".py")
        || lower.ends_with(".sh")
        || lower.ends_with(".c")
        || lower.ends_with(".h")
        || lower.ends_with(".cc")
        || lower.ends_with(".cpp")
        || lower.ends_with(".hpp")
    {
        return FileKind::Code;
    }
    FileKind::Other
}

fn load_gitignore(root: &Path) -> Vec<String> {
    let Ok(raw) = fs::read_to_string(root.join(".gitignore")) else {
        return Vec::new();
    };
    raw.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with('!'))
        .map(ToString::to_string)
        .collect()
}

fn is_ignored(rel: &str, is_dir: bool, pats: &[String]) -> bool {
    let base = Path::new(rel)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(rel);
    for p in pats {
        let dir_only = p.ends_with('/');
        let clean = p.trim_end_matches('/');
        let anchored = clean.starts_with('/');
        let pat = clean.trim_start_matches('/');
        if dir_only {
            if (is_dir && (rel == pat || base == pat))
                || (!is_dir && (rel.starts_with(&format!("{pat}/"))))
            {
                return true;
            }
            continue;
        }
        if anchored || pat.contains('/') {
            if simple_glob_match(pat, rel) {
                return true;
            }
        } else if simple_glob_match(pat, base) {
            return true;
        }
    }
    false
}

fn simple_glob_match(pat: &str, text: &str) -> bool {
    if pat == text {
        return true;
    }
    if let Some(suffix) = pat.strip_prefix('*') {
        return text.ends_with(suffix);
    }
    if let Some(prefix) = pat.strip_suffix('*') {
        return text.starts_with(prefix);
    }
    false
}

pub fn walk_repo(root: &Path) -> Result<WalkResult, String> {
    let abs_root = root
        .canonicalize()
        .map_err(|e| format!("cannot resolve {}: {e}", root.display()))?;
    let pats = load_gitignore(&abs_root);
    let config = UndriftConfig::load_from_root(&abs_root);
    let mut result = WalkResult {
        config,
        ..Default::default()
    };
    walk_dir(&abs_root, &abs_root, &pats, &mut result)?;
    result.files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    Ok(result)
}

fn walk_dir(root: &Path, dir: &Path, pats: &[String], out: &mut WalkResult) -> Result<(), String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Ok(());
    };
    let mut sorted: Vec<fs::DirEntry> = entries.flatten().collect();
    sorted.sort_by_key(|e| e.file_name());

    for entry in sorted {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let Ok(rel_os) = path.strip_prefix(root) else {
            continue;
        };
        let rel = rel_os.to_string_lossy().replace('\\', "/");
        let name = entry.file_name().to_string_lossy().to_string();

        if meta.is_dir() {
            if is_skip_dir(&name) || is_ignored(&rel, true, pats) {
                continue;
            }
            out.all_dirs.insert(rel.clone());
            walk_dir(root, &path, pats, out)?;
            continue;
        }
        if is_ignored(&rel, false, pats) {
            continue;
        }

        let kind = classify_file(&rel);
        if meta.len() > MAX_FILE_BYTES {
            out.all_files.insert(rel, 0);
            continue;
        }

        let Ok(bytes) = fs::read(&path) else {
            out.all_files.insert(rel, 0);
            continue;
        };
        if bytes.contains(&0) {
            out.all_files.insert(rel, 0);
            continue;
        }

        let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
        let line_count = if text.is_empty() {
            0
        } else {
            text.lines().count()
        };
        out.all_files.insert(rel.clone(), line_count);

        if kind != FileKind::Other {
            out.files.push(RepoFile {
                rel_path: rel,
                abs_path: path,
                content: text,
                line_count,
                kind,
            });
        }
    }
    Ok(())
}
