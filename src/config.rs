//! Zero-crate parser for optional root `.undrift.toml` configuration.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use crate::checks::Severity;

#[derive(Debug, Default, Clone)]
pub struct UndriftConfig {
    pub ignore_paths: Vec<String>,
    pub disable_rules: BTreeSet<String>,
    pub severity_overrides: BTreeMap<String, Severity>,
}

impl UndriftConfig {
    pub fn load_from_root(root: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(root.join(".undrift.toml")) else {
            return Self::default();
        };
        Self::parse(&raw)
    }

    pub fn parse(src: &str) -> Self {
        let mut cfg = Self::default();
        let mut section = String::new();

        for raw_line in src.lines() {
            let line = strip_comment(raw_line).trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                section = line
                    .trim_matches(&['[', ']'][..])
                    .trim()
                    .to_ascii_lowercase();
                continue;
            }
            let Some((lhs, rhs)) = line.split_once('=') else {
                continue;
            };
            let key = lhs.trim().trim_matches('"').trim_matches('\'');
            let val = rhs.trim();

            if section.is_empty() {
                match key {
                    "ignore_paths" => {
                        cfg.ignore_paths.extend(parse_str_array(val));
                    }
                    "disable_rules" => {
                        for r in parse_str_array(val) {
                            cfg.disable_rules.insert(r.to_ascii_uppercase());
                        }
                    }
                    _ => {}
                }
            } else if section == "severity" || section == "rules.severity" {
                let sev_str = val.trim_matches('"').trim_matches('\'');
                if let Some(sev) = Severity::parse(sev_str) {
                    cfg.severity_overrides.insert(key.to_ascii_uppercase(), sev);
                }
            }
        }
        cfg
    }

    pub fn matches_ignore(&self, rel: &str) -> bool {
        let norm = rel.replace('\\', "/");
        for pat in &self.ignore_paths {
            let clean = pat.trim().trim_start_matches("./");
            if clean.is_empty() {
                continue;
            }
            if let Some(prefix) = clean.strip_suffix("/**") {
                if norm == prefix || norm.starts_with(&format!("{prefix}/")) {
                    return true;
                }
            } else if let Some(prefix) = clean.strip_suffix("/*") {
                if norm.starts_with(&format!("{prefix}/")) {
                    return true;
                }
            } else if let Some(prefix) = clean.strip_suffix('/') {
                if norm == prefix || norm.starts_with(&format!("{prefix}/")) {
                    return true;
                }
            } else if let Some(suffix) = clean.strip_prefix('*') {
                if norm.ends_with(suffix) {
                    return true;
                }
            } else if let Some(prefix) = clean.strip_suffix('*') {
                if norm.starts_with(prefix) {
                    return true;
                }
            } else if norm == clean {
                return true;
            }
        }
        false
    }
}

fn strip_comment(line: &str) -> &str {
    let mut in_q = false;
    let mut esc = false;
    for (idx, ch) in line.char_indices() {
        if esc {
            esc = false;
            continue;
        }
        if ch == '\\' && in_q {
            esc = true;
            continue;
        }
        if ch == '"' {
            in_q = !in_q;
        } else if ch == '#' && !in_q {
            return &line[..idx];
        }
    }
    line
}

fn parse_str_array(val: &str) -> Vec<String> {
    let inner = val
        .trim()
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(val);
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_q = false;
    let mut esc = false;
    for ch in inner.chars() {
        if esc {
            cur.push(ch);
            esc = false;
            continue;
        }
        if ch == '\\' && in_q {
            esc = true;
            continue;
        }
        if ch == '"' {
            if in_q {
                out.push(cur.clone());
                cur.clear();
            }
            in_q = !in_q;
        } else if in_q {
            cur.push(ch);
        }
    }
    out
}
