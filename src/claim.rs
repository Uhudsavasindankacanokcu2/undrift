use std::collections::BTreeSet;
use std::path::Path;

use crate::checks::{
    closest_file_match, closest_set_match, extract_backtick_spans, is_external_or_template,
    split_path_colon_line,
};
use crate::facts::{is_env_var_name, is_standard_os_env, RepoFacts};

#[derive(Debug, Clone)]
pub struct ClaimCheck {
    pub kind: String,
    pub claim: String,
    pub verified: bool,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct ClaimReport {
    pub total: usize,
    pub verified: usize,
    pub failed: usize,
    pub checks: Vec<ClaimCheck>,
}

pub fn verify_claims(text: &str, facts: &RepoFacts) -> ClaimReport {
    let mut checks = Vec::new();
    let mut seen = BTreeSet::new();

    for line in text.lines() {
        for span in extract_backtick_spans(line) {
            let trimmed = span.trim();
            if trimmed.is_empty() || is_external_or_template(trimmed) {
                continue;
            }

            // 1. Command claims inside backticks: npm run X / make Y / <bin> --flag
            if trimmed.contains(' ') {
                verify_command_span(trimmed, facts, &mut seen, &mut checks);
                continue;
            }

            // 2. CLI flag claim: --some-flag
            if trimmed.starts_with("--") && trimmed.len() > 3 && facts.cli_flags.len() >= 3 {
                let flag = trimmed.split('=').next().unwrap_or(trimmed);
                let key = format!("flag:{flag}");
                if seen.insert(key) {
                    if facts.cli_flags.contains(flag) {
                        checks.push(ClaimCheck {
                            kind: "cli-flag".to_string(),
                            claim: flag.to_string(),
                            verified: true,
                            detail: "flag defined in repository CLI source".to_string(),
                        });
                    } else {
                        let sug = closest_set_match(flag, &facts.cli_flags)
                            .map(|s| format!(" (did you mean '{s}'?)"))
                            .unwrap_or_default();
                        checks.push(ClaimCheck {
                            kind: "cli-flag".to_string(),
                            claim: flag.to_string(),
                            verified: false,
                            detail: format!("flag not found in repository source{sug}"),
                        });
                    }
                }
                continue;
            }

            // 3. Repository path or path:line claim
            let (path_part, line_opt) = split_path_colon_line(trimmed);
            if looks_like_repo_path(path_part, facts) {
                let clean = path_part.trim_start_matches("./").trim_end_matches('/');
                let key = format!("path:{trimmed}");
                if seen.insert(key) {
                    if let Some(lines) = facts.files.get(clean) {
                        if let Some(cl) = line_opt {
                            if *lines > 0 && cl > *lines {
                                checks.push(ClaimCheck {
                                    kind: "file-line".to_string(),
                                    claim: trimmed.to_string(),
                                    verified: false,
                                    detail: format!(
                                        "line {cl} exceeds {clean} length ({lines} lines)"
                                    ),
                                });
                            } else {
                                checks.push(ClaimCheck {
                                    kind: "file-line".to_string(),
                                    claim: trimmed.to_string(),
                                    verified: true,
                                    detail: format!("exists ({lines} lines)"),
                                });
                            }
                        } else {
                            checks.push(ClaimCheck {
                                kind: "file".to_string(),
                                claim: clean.to_string(),
                                verified: true,
                                detail: format!("exists ({lines} lines)"),
                            });
                        }
                    } else if facts.dirs.contains(clean) {
                        checks.push(ClaimCheck {
                            kind: "dir".to_string(),
                            claim: clean.to_string(),
                            verified: true,
                            detail: "directory exists".to_string(),
                        });
                    } else {
                        let sug = closest_file_match(clean, facts)
                            .map(|s| format!(" (did you mean '{s}'?)"))
                            .unwrap_or_default();
                        checks.push(ClaimCheck {
                            kind: "file".to_string(),
                            claim: trimmed.to_string(),
                            verified: false,
                            detail: format!("path not found in repository{sug}"),
                        });
                    }
                }
                continue;
            }

            // 4. Environment variable claim (UPPER_SNAKE_CASE with underscore)
            if trimmed.contains('_') && is_env_var_name(trimmed) && !is_standard_os_env(trimmed) {
                if !facts.code_env_vars.is_empty() || facts.has_env_example {
                    let key = format!("env:{trimmed}");
                    if seen.insert(key) {
                        if let Some(loc) = facts.code_env_vars.get(trimmed) {
                            checks.push(ClaimCheck {
                                kind: "env-var".to_string(),
                                claim: trimmed.to_string(),
                                verified: true,
                                detail: format!("read in code at {loc}"),
                            });
                        } else if facts.env_example_vars.contains_key(trimmed) {
                            checks.push(ClaimCheck {
                                kind: "env-var".to_string(),
                                claim: trimmed.to_string(),
                                verified: true,
                                detail: "declared in .env.example".to_string(),
                            });
                        } else {
                            checks.push(ClaimCheck {
                                kind: "env-var".to_string(),
                                claim: trimmed.to_string(),
                                verified: false,
                                detail: "env var not found in code or .env.example".to_string(),
                            });
                        }
                    }
                }
                continue;
            }

            // 5. Function-call symbol claim like `BuildSlice()` or `verify_claims()`
            if let Some(sym) = trimmed.strip_suffix("()") {
                if !sym.is_empty()
                    && sym.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    && !facts.exported_symbols.is_empty()
                {
                    let key = format!("sym:{sym}");
                    if seen.insert(key) {
                        if facts.exported_symbols.contains(sym) {
                            checks.push(ClaimCheck {
                                kind: "symbol".to_string(),
                                claim: trimmed.to_string(),
                                verified: true,
                                detail: "exported symbol exists in source".to_string(),
                            });
                        } else {
                            let sug = closest_set_match(sym, &facts.exported_symbols)
                                .map(|s| format!(" (did you mean '{s}'?)"))
                                .unwrap_or_default();
                            checks.push(ClaimCheck {
                                kind: "symbol".to_string(),
                                claim: trimmed.to_string(),
                                verified: false,
                                detail: format!("exported symbol not found in source{sug}"),
                            });
                        }
                    }
                }
            }
        }
    }

    let verified = checks.iter().filter(|c| c.verified).count();
    let failed = checks.len() - verified;
    ClaimReport {
        total: checks.len(),
        verified,
        failed,
        checks,
    }
}

fn verify_command_span(
    cmd: &str,
    facts: &RepoFacts,
    seen: &mut BTreeSet<String>,
    checks: &mut Vec<ClaimCheck>,
) {
    let cmd = cmd.trim_start_matches("$ ").trim();
    if facts.has_package_json {
        for prefix in ["npm run ", "pnpm run ", "yarn run "] {
            if let Some(rest) = cmd.strip_prefix(prefix) {
                if let Some(script) = rest.split_whitespace().next() {
                    let key = format!("npm:{script}");
                    if seen.insert(key) {
                        let ok = facts.npm_scripts.contains(script);
                        checks.push(ClaimCheck {
                            kind: "npm-script".to_string(),
                            claim: cmd.to_string(),
                            verified: ok,
                            detail: if ok {
                                "defined in package.json scripts".to_string()
                            } else {
                                format!("script '{script}' missing from package.json")
                            },
                        });
                    }
                }
            }
        }
    }
    if facts.has_makefile {
        if let Some(rest) = cmd.strip_prefix("make ") {
            if let Some(target) = rest
                .split_whitespace()
                .find(|t| !t.starts_with('-') && !t.contains('='))
            {
                let key = format!("make:{target}");
                if seen.insert(key) {
                    let ok = facts.make_targets.contains(target);
                    checks.push(ClaimCheck {
                        kind: "make-target".to_string(),
                        claim: cmd.to_string(),
                        verified: ok,
                        detail: if ok {
                            "defined in Makefile".to_string()
                        } else {
                            format!("target '{target}' missing from Makefile")
                        },
                    });
                }
            }
        }
    }
    let toks: Vec<&str> = cmd.split_whitespace().collect();
    if toks.len() >= 2 && facts.cli_flags.len() >= 3 {
        let bin = Path::new(toks[0])
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(toks[0]);
        if facts.cli_binaries.contains(bin) {
            for tok in &toks[1..] {
                if tok.starts_with("--") && *tok != "--" {
                    let flag = tok.split('=').next().unwrap_or(tok);
                    let key = format!("flag:{flag}");
                    if seen.insert(key) {
                        let ok = facts.cli_flags.contains(flag);
                        checks.push(ClaimCheck {
                            kind: "cli-flag".to_string(),
                            claim: format!("{bin} {flag}"),
                            verified: ok,
                            detail: if ok {
                                "flag defined in repository CLI source".to_string()
                            } else {
                                format!("flag '{flag}' not defined for '{bin}'")
                            },
                        });
                    }
                }
            }
        }
    }
}

fn looks_like_repo_path(s: &str, facts: &RepoFacts) -> bool {
    let clean = s.trim_start_matches("./");
    if facts.files.contains_key(clean) || facts.dirs.contains(clean) {
        return true;
    }
    if let Some((first, rest)) = clean.split_once('/') {
        if !rest.is_empty()
            && (facts.dirs.contains(first)
                || matches!(
                    first,
                    "src"
                        | "cmd"
                        | "internal"
                        | "pkg"
                        | "lib"
                        | "app"
                        | "tests"
                        | "scripts"
                        | "skills"
                        | "docs"
                ))
        {
            let last = clean.rsplit('/').next().unwrap_or("");
            return last.contains('.');
        }
    }
    false
}
