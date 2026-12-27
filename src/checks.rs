use std::collections::BTreeSet;
use std::path::Path;

use crate::facts::{normalize_route_path, RepoFacts};
use crate::walk::{FileKind, RepoFile, WalkResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Low,
    Medium,
    High,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Low => "low",
            Severity::Medium => "medium",
            Severity::High => "high",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "low" => Some(Severity::Low),
            "medium" => Some(Severity::Medium),
            "high" => Some(Severity::High),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Finding {
    pub rule: String,
    pub severity: Severity,
    pub file: String,
    pub line: usize,
    pub message: String,
    pub evidence: String,
    pub suggestion: Option<String>,
}

pub fn run_checks(walk: &WalkResult, facts: &RepoFacts) -> Vec<Finding> {
    let mut findings = Vec::new();

    for rf in &walk.files {
        if walk.config.matches_ignore(&rf.rel_path) {
            continue;
        }
        match rf.kind {
            FileKind::Doc => {
                check_doc_links_and_paths(rf, facts, &mut findings);
                check_doc_commands(rf, facts, &mut findings);
                check_doc_cli_flags(rf, facts, &mut findings);
                check_skill_frontmatter(rf, &mut findings);
                check_sql_doc_parity(rf, facts, &mut findings);
            }
            FileKind::Workflow => {
                check_doc_commands(rf, facts, &mut findings);
            }
            _ => {}
        }
    }

    check_env_parity(walk, facts, &mut findings);
    check_manifest_versions(facts, &mut findings);
    check_routes(walk, facts, &mut findings);

    // Apply optional .undrift.toml filters and severity overrides
    findings.retain(|f| {
        !walk.config.disable_rules.contains(&f.rule) && !walk.config.matches_ignore(&f.file)
    });
    for f in &mut findings {
        if let Some(&sev) = walk.config.severity_overrides.get(&f.rule) {
            f.severity = sev;
        }
    }

    findings.sort_by(|a, b| {
        b.severity
            .cmp(&a.severity)
            .then_with(|| a.file.cmp(&b.file))
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.rule.cmp(&b.rule))
    });
    findings
}

fn check_doc_links_and_paths(rf: &RepoFile, facts: &RepoFacts, out: &mut Vec<Finding>) {
    let doc_dir = Path::new(&rf.rel_path)
        .parent()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();

    let mut in_fence = false;
    for (idx, line) in rf.content.lines().enumerate() {
        let ln = idx + 1;
        let trim = line.trim();
        if trim.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }

        // 1. Check Markdown links [label](target)
        for target in extract_markdown_links(line) {
            if is_external_or_template(&target) || target.starts_with('#') {
                continue;
            }
            let (raw_path, anchor) = match target.split_once('#') {
                Some((p, a)) => (p, Some(a)),
                None => (target.as_str(), None),
            };
            if raw_path.is_empty() {
                continue;
            }
            let resolved = resolve_relative(&doc_dir, raw_path);
            if let Some(line_cnt) = facts.files.get(&resolved) {
                if let Some(a) = anchor {
                    if let Some(max_l) = parse_line_anchor(a) {
                        if *line_cnt > 0 && max_l > *line_cnt {
                            out.push(Finding {
                                rule: "DRIFT-PATH".to_string(),
                                severity: Severity::High,
                                file: rf.rel_path.clone(),
                                line: ln,
                                message: format!(
                                    "Link anchor #{} exceeds {} line count ({} lines)",
                                    a, resolved, line_cnt
                                ),
                                evidence: target.clone(),
                                suggestion: Some(format!("Update line range to <= L{}", line_cnt)),
                            });
                        }
                    }
                }
            } else if !facts.dirs.contains(resolved.trim_end_matches('/')) {
                let sug = closest_file_match(&resolved, facts);
                out.push(Finding {
                    rule: "DRIFT-PATH".to_string(),
                    severity: Severity::High,
                    file: rf.rel_path.clone(),
                    line: ln,
                    message: format!("Broken relative link target '{}'", resolved),
                    evidence: target.clone(),
                    suggestion: sug.map(|s| format!("Did you mean '{}'?", s)),
                });
            }
        }

        // 2. Check backticked repo-prefixed paths like `src/foo.rs:120` or `internal/auth/jwt.go`
        if !has_negative_existence_context(line) {
            for span in extract_backtick_spans(line) {
                if span.contains(' ') || is_external_or_template(&span) {
                    continue;
                }
                let (path_part, cited_line) = split_path_colon_line(&span);
                if !has_repo_dir_prefix(path_part, facts) {
                    continue;
                }
                let clean = path_part.trim_start_matches("./").trim_end_matches('/');
                if let Some(line_cnt) = facts.files.get(clean) {
                    if let Some(cl) = cited_line {
                        if *line_cnt > 0 && cl > *line_cnt {
                            out.push(Finding {
                                rule: "DRIFT-PATH".to_string(),
                                severity: Severity::High,
                                file: rf.rel_path.clone(),
                                line: ln,
                                message: format!(
                                    "Cited line {}:{} exceeds file length ({} lines)",
                                    clean, cl, line_cnt
                                ),
                                evidence: span.clone(),
                                suggestion: Some(format!("File currently has {} lines", line_cnt)),
                            });
                        }
                    }
                } else if !facts.dirs.contains(clean) {
                    let sug = closest_file_match(clean, facts);
                    out.push(Finding {
                        rule: "DRIFT-PATH".to_string(),
                        severity: Severity::High,
                        file: rf.rel_path.clone(),
                        line: ln,
                        message: format!("Referenced repository path '{}' does not exist", clean),
                        evidence: span.clone(),
                        suggestion: sug.map(|s| format!("Did you mean '{}'?", s)),
                    });
                }
            }
        }
    }
}

fn check_doc_commands(rf: &RepoFile, facts: &RepoFacts, out: &mut Vec<Finding>) {
    let is_workflow = rf.kind == FileKind::Workflow;
    let mut in_shell_fence = false;

    for (idx, line) in rf.content.lines().enumerate() {
        let ln = idx + 1;
        let trim = line.trim();

        if !is_workflow && trim.starts_with("```") {
            if in_shell_fence {
                in_shell_fence = false;
            } else {
                let lang = trim.trim_start_matches("```").trim().to_ascii_lowercase();
                in_shell_fence = matches!(lang.as_str(), "" | "sh" | "bash" | "zsh" | "shell");
            }
            continue;
        }

        let candidates: Vec<String> = if is_workflow || in_shell_fence {
            vec![trim.to_string()]
        } else {
            extract_backtick_spans(line)
        };

        for cmd in candidates {
            let cmd = cmd.trim_start_matches("$ ").trim();
            if cmd.is_empty() || cmd.starts_with('#') {
                continue;
            }

            // npm / pnpm / yarn scripts
            if facts.has_package_json {
                for prefix in ["npm run ", "pnpm run ", "yarn run "] {
                    if let Some(rest) = cmd.strip_prefix(prefix) {
                        if let Some(script) = rest.split_whitespace().next() {
                            if !is_placeholder(script) && !facts.npm_scripts.contains(script) {
                                out.push(Finding {
                                    rule: "DRIFT-CMD".to_string(),
                                    severity: Severity::High,
                                    file: rf.rel_path.clone(),
                                    line: ln,
                                    message: format!(
                                        "Script '{}' referenced in '{}' is not defined in package.json",
                                        script, cmd
                                    ),
                                    evidence: cmd.to_string(),
                                    suggestion: closest_set_match(script, &facts.npm_scripts)
                                        .map(|s| format!("Did you mean '{}'?", s)),
                                });
                            }
                        }
                    }
                }
            }

            // Makefile targets
            if facts.has_makefile {
                if let Some(rest) = cmd.strip_prefix("make ") {
                    if let Some(target) = rest
                        .split_whitespace()
                        .find(|t| !t.starts_with('-') && !t.contains('='))
                    {
                        if !is_placeholder(target) && !facts.make_targets.contains(target) {
                            out.push(Finding {
                                rule: "DRIFT-CMD".to_string(),
                                severity: Severity::High,
                                file: rf.rel_path.clone(),
                                line: ln,
                                message: format!(
                                    "Makefile target '{}' does not exist in Makefile",
                                    target
                                ),
                                evidence: cmd.to_string(),
                                suggestion: closest_set_match(target, &facts.make_targets)
                                    .map(|s| format!("Did you mean '{}'?", s)),
                            });
                        }
                    }
                }
            }

            // Cargo features
            if facts.has_cargo_toml && cmd.starts_with("cargo ") && cmd.contains("--features") {
                let toks: Vec<&str> = cmd.split_whitespace().collect();
                for i in 0..toks.len() {
                    if toks[i] == "--features" && i + 1 < toks.len() {
                        for feat in toks[i + 1].trim_matches(&['"', '\''][..]).split(',') {
                            if !feat.is_empty()
                                && !is_placeholder(feat)
                                && !facts.cargo_features.contains(feat)
                            {
                                out.push(Finding {
                                    rule: "DRIFT-CMD".to_string(),
                                    severity: Severity::High,
                                    file: rf.rel_path.clone(),
                                    line: ln,
                                    message: format!(
                                        "Cargo feature '{}' is not declared in Cargo.toml [features]",
                                        feat
                                    ),
                                    evidence: cmd.to_string(),
                                    suggestion: closest_set_match(feat, &facts.cargo_features)
                                        .map(|s| format!("Did you mean '{}'?", s)),
                                });
                            }
                        }
                    }
                }
            }
        }
    }
}

fn check_doc_cli_flags(rf: &RepoFile, facts: &RepoFacts, out: &mut Vec<Finding>) {
    if facts.cli_binaries.is_empty() || facts.cli_flags.len() < 3 {
        return;
    }
    let mut in_shell_fence = false;
    for (idx, line) in rf.content.lines().enumerate() {
        let ln = idx + 1;
        let trim = line.trim();
        if trim.starts_with("```") {
            if in_shell_fence {
                in_shell_fence = false;
            } else {
                let lang = trim.trim_start_matches("```").trim().to_ascii_lowercase();
                in_shell_fence = matches!(lang.as_str(), "" | "sh" | "bash" | "zsh" | "shell");
            }
            continue;
        }
        if !in_shell_fence || trim.is_empty() || trim.starts_with('#') {
            continue;
        }

        // Split pipelines/chains so we check commands invoking this repo's binary.
        for seg in trim.split(&['|', ';'][..]) {
            let seg = seg.trim().trim_start_matches("$ ").trim();
            let toks: Vec<&str> = seg.split_whitespace().collect();
            if toks.is_empty() {
                continue;
            }
            let bin = Path::new(toks[0])
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(toks[0]);
            if !facts.cli_binaries.contains(bin) {
                continue;
            }
            for tok in &toks[1..] {
                if !tok.starts_with("--") || *tok == "--" {
                    continue;
                }
                let flag = tok
                    .split('=')
                    .next()
                    .unwrap_or(tok)
                    .trim_end_matches(&[',', '.', ')', ']', '`'][..]);
                if is_placeholder(flag) || facts.cli_flags.contains(flag) {
                    continue;
                }
                out.push(Finding {
                    rule: "DRIFT-FLAG".to_string(),
                    severity: Severity::High,
                    file: rf.rel_path.clone(),
                    line: ln,
                    message: format!(
                        "Documented flag '{}' for '{}' is not defined in source code",
                        flag, bin
                    ),
                    evidence: seg.to_string(),
                    suggestion: closest_set_match(flag, &facts.cli_flags)
                        .map(|s| format!("Did you mean '{}'?", s)),
                });
            }
        }
    }
}

fn check_env_parity(walk: &WalkResult, facts: &RepoFacts, out: &mut Vec<Finding>) {
    if !facts.has_env_example {
        return;
    }
    let env_file = if facts.files.contains_key(".env.example") {
        ".env.example"
    } else {
        ".env.sample"
    };

    // 1. Code env vars missing from .env.example
    for (var, loc) in &facts.code_env_vars {
        if !facts.env_example_vars.contains_key(var) && !facts.dockerfile_env_vars.contains(var) {
            out.push(Finding {
                rule: "DRIFT-ENV".to_string(),
                severity: Severity::Medium,
                file: env_file.to_string(),
                line: 1,
                message: format!(
                    "Environment variable '{}' read at {} is missing from {}",
                    var, loc, env_file
                ),
                evidence: format!("{} -> {}", var, loc),
                suggestion: Some(format!("Add {}= to {}", var, env_file)),
            });
        }
    }

    // 2. Stale .env.example keys never referenced anywhere in code/workflows/Dockerfiles
    let mut all_code_text = String::new();
    for rf in &walk.files {
        if rf.kind == FileKind::Code || rf.kind == FileKind::Workflow {
            all_code_text.push_str(&rf.content);
            all_code_text.push('\n');
        }
    }
    for (var, line) in &facts.env_example_vars {
        if !facts.code_env_vars.contains_key(var)
            && !facts.dockerfile_env_vars.contains(var)
            && !all_code_text.contains(var.as_str())
        {
            out.push(Finding {
                rule: "DRIFT-ENV".to_string(),
                severity: Severity::Medium,
                file: env_file.to_string(),
                line: *line,
                message: format!(
                    "Stale environment variable '{}' in {} is not referenced in code or workflows",
                    var, env_file
                ),
                evidence: var.clone(),
                suggestion: Some(format!("Remove unused '{}' or wire it in source", var)),
            });
        }
    }
}

fn check_manifest_versions(facts: &RepoFacts, out: &mut Vec<Finding>) {
    if facts.manifest_versions.len() < 2 {
        return;
    }
    let canonical = facts
        .manifest_versions
        .get("Cargo.toml")
        .or_else(|| facts.manifest_versions.get("package.json"))
        .or_else(|| facts.manifest_versions.get("plugin.json"))
        .cloned();
    let Some(expected) = canonical else {
        return;
    };
    for (path, ver) in &facts.manifest_versions {
        if ver != &expected {
            out.push(Finding {
                rule: "DRIFT-VERSION".to_string(),
                severity: Severity::Medium,
                file: path.clone(),
                line: 1,
                message: format!(
                    "Manifest version '{}' disagrees with canonical version '{}'",
                    ver, expected
                ),
                evidence: format!("{} ({} != {})", path, ver, expected),
                suggestion: Some(format!("Align version to '{}'", expected)),
            });
        }
    }
}

fn check_routes(walk: &WalkResult, facts: &RepoFacts, out: &mut Vec<Finding>) {
    if facts.code_routes.is_empty() {
        return;
    }

    let route_exists = |method: &str, norm_path: &str| -> bool {
        facts.code_routes.contains(&format!("{method} {norm_path}"))
            || facts.code_routes.contains(&format!("ANY {norm_path}"))
    };

    // 1. Check OpenAPI / Swagger manifest routes against registered code handlers.
    for (spec_route, (file, ln)) in &facts.openapi_routes {
        if let Some((method, norm_path)) = spec_route.split_once(' ') {
            if !route_exists(method, norm_path) {
                out.push(Finding {
                    rule: "DRIFT-ROUTE".to_string(),
                    severity: Severity::High,
                    file: file.clone(),
                    line: *ln,
                    message: format!(
                        "OpenAPI endpoint '{}' has no matching HTTP handler in source code",
                        spec_route
                    ),
                    evidence: spec_route.clone(),
                    suggestion: closest_set_match(spec_route, &facts.code_routes)
                        .map(|s| format!("Did you mean '{}'?", s)),
                });
            }
        }
    }

    // 2. Check explicit backticked HTTP routes in docs sharing a top-level prefix with code routes.
    if facts.code_routes.len() < 2 {
        return;
    }
    let mut code_prefixes = BTreeSet::new();
    for r in &facts.code_routes {
        if let Some((_, p)) = r.split_once(' ') {
            if let Some(first) = p.trim_start_matches('/').split('/').next() {
                if !first.is_empty() {
                    code_prefixes.insert(first.to_string());
                }
            }
        }
    }

    for rf in &walk.files {
        if rf.kind != FileKind::Doc {
            continue;
        }
        let mut in_fence = false;
        for (idx, line) in rf.content.lines().enumerate() {
            let ln = idx + 1;
            if line.trim().starts_with("```") {
                in_fence = !in_fence;
                continue;
            }
            if in_fence {
                continue;
            }
            for span in extract_backtick_spans(line) {
                let mut parts = span.split_whitespace();
                let (Some(verb), Some(raw_path), None) = (parts.next(), parts.next(), parts.next())
                else {
                    continue;
                };
                if !matches!(verb, "GET" | "POST" | "PUT" | "DELETE" | "PATCH") {
                    continue;
                }
                if is_placeholder(raw_path) || raw_path.contains("...") {
                    continue;
                }
                let Some(norm_path) = normalize_route_path(raw_path) else {
                    continue;
                };
                let first_seg = norm_path
                    .trim_start_matches('/')
                    .split('/')
                    .next()
                    .unwrap_or("");
                if !code_prefixes.contains(first_seg) {
                    continue;
                }
                if !route_exists(verb, &norm_path) {
                    let full = format!("{verb} {norm_path}");
                    out.push(Finding {
                        rule: "DRIFT-ROUTE".to_string(),
                        severity: Severity::High,
                        file: rf.rel_path.clone(),
                        line: ln,
                        message: format!(
                            "Documented route '{}' is not registered in source code",
                            span
                        ),
                        evidence: span.clone(),
                        suggestion: closest_set_match(&full, &facts.code_routes)
                            .map(|s| format!("Did you mean '{}'?", s)),
                    });
                }
            }
        }
    }
}

fn has_negative_existence_context(line: &str) -> bool {
    let low = line.to_ascii_lowercase();
    low.contains("does not ship")
        || low.contains("doesn't ship")
        || low.contains("not placed at")
        || low.contains("does not exist")
        || low.contains("doesn't exist")
        || low.contains("no root ")
        || low.contains("removed ")
        || low.contains("deleted ")
}

fn check_skill_frontmatter(rf: &RepoFile, out: &mut Vec<Finding>) {
    if !rf.rel_path.ends_with("/SKILL.md") && rf.rel_path != "SKILL.md" {
        return;
    }
    let mut lines = rf.content.lines();
    let first = lines.next().unwrap_or("").trim();
    if first != "---" {
        out.push(Finding {
            rule: "DRIFT-SKILL".to_string(),
            severity: Severity::Medium,
            file: rf.rel_path.clone(),
            line: 1,
            message: "SKILL.md is missing opening YAML frontmatter ('---')".to_string(),
            evidence: first.to_string(),
            suggestion: Some("Add YAML frontmatter with 'name' and 'description'".to_string()),
        });
        return;
    }
    let mut has_name = false;
    let mut has_desc = false;
    let mut closed = false;
    for l in lines {
        let t = l.trim();
        if t == "---" {
            closed = true;
            break;
        }
        if t.starts_with("name:") {
            has_name = true;
        }
        if t.starts_with("description:") {
            has_desc = true;
        }
    }
    if !closed || !has_name || !has_desc {
        out.push(Finding {
            rule: "DRIFT-SKILL".to_string(),
            severity: Severity::Medium,
            file: rf.rel_path.clone(),
            line: 1,
            message: "SKILL.md frontmatter requires both 'name:' and 'description:'".to_string(),
            evidence: format!("closed={closed}, name={has_name}, description={has_desc}"),
            suggestion: Some("Complete YAML frontmatter fields".to_string()),
        });
    }
}

pub fn extract_markdown_links(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b']' && i + 1 < bytes.len() && bytes[i + 1] == b'(' {
            let start = i + 2;
            let mut depth = 1usize;
            let mut j = start;
            while j < bytes.len() && depth > 0 {
                match bytes[j] {
                    b'(' => depth += 1,
                    b')' => depth -= 1,
                    _ => {}
                }
                if depth > 0 {
                    j += 1;
                }
            }
            if depth == 0 && j > start {
                let raw = line[start..j].trim();
                let target = raw.split_whitespace().next().unwrap_or("");
                if !target.is_empty() {
                    out.push(target.trim_matches(&['<', '>'][..]).to_string());
                }
            }
            i = j + 1;
            continue;
        }
        i += 1;
    }
    out
}

pub fn extract_backtick_spans(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut parts = line.split('`');
    let _ = parts.next();
    while let Some(span) = parts.next() {
        if !span.is_empty() {
            out.push(span.to_string());
        }
        let _ = parts.next();
    }
    out
}

pub fn split_path_colon_line(s: &str) -> (&str, Option<usize>) {
    if let Some((left, right)) = s.rsplit_once(':') {
        let num_part = right.trim_start_matches('L');
        let first_num = num_part.split('-').next().unwrap_or("");
        if !first_num.is_empty() && first_num.bytes().all(|b| b.is_ascii_digit()) {
            if let Ok(n) = first_num.parse::<usize>() {
                return (left, Some(n));
            }
        }
    }
    (s, None)
}

fn parse_line_anchor(anchor: &str) -> Option<usize> {
    let a = anchor.trim();
    if !a.starts_with('L') {
        return None;
    }
    let mut max_n = 0usize;
    for part in a.split('-') {
        let digits = part.trim_start_matches('L');
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let n: usize = digits.parse().ok()?;
        if n > max_n {
            max_n = n;
        }
    }
    if max_n > 0 {
        Some(max_n)
    } else {
        None
    }
}

fn resolve_relative(doc_dir: &str, raw: &str) -> String {
    let combined = if raw.starts_with('/') {
        raw.trim_start_matches('/').to_string()
    } else if doc_dir.is_empty() || doc_dir == "." {
        raw.to_string()
    } else {
        format!("{doc_dir}/{raw}")
    };
    let mut parts: Vec<&str> = Vec::new();
    for seg in combined.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

fn has_repo_dir_prefix(path: &str, facts: &RepoFacts) -> bool {
    let clean = path.trim_start_matches("./");
    let Some((first, rest)) = clean.split_once('/') else {
        return false;
    };
    if rest.is_empty() {
        return false;
    }
    // Only check paths whose top-level directory exists in this repo and carry a real file extension.
    if !facts.dirs.contains(first) {
        return false;
    }
    let last = clean.rsplit('/').next().unwrap_or("");
    let Some((stem, ext)) = last.rsplit_once('.') else {
        return false;
    };
    !stem.is_empty()
        && !ext.is_empty()
        && ext.len() <= 6
        && ext
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

pub fn is_external_or_template(s: &str) -> bool {
    let l = s.to_ascii_lowercase();
    l.starts_with("http://")
        || l.starts_with("https://")
        || l.starts_with("mailto:")
        || l.starts_with("file://")
        || l.starts_with("data:")
        || l.starts_with('/')
        || l.starts_with("~/")
        || s.contains('<')
        || s.contains('>')
        || s.contains('{')
        || s.contains('}')
        || s.contains('*')
        || s.contains("...")
        || l.contains("path/to/")
        || l.contains("example/")
        || l.contains("your-")
}

fn is_placeholder(s: &str) -> bool {
    s.contains('<')
        || s.contains('>')
        || s.contains('{')
        || s.contains('}')
        || s.contains('$')
        || s.contains('*')
        || s.contains('[')
        || s.contains(']')
        || s == "..."
}

pub fn closest_file_match(target: &str, facts: &RepoFacts) -> Option<String> {
    let target_base = Path::new(target)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(target);
    let mut best: Option<(usize, String)> = None;
    for path in facts.files.keys() {
        let base = Path::new(path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(path);
        let d = if base == target_base {
            1
        } else {
            levenshtein(target, path)
        };
        if d <= 5 && best.as_ref().is_none_or(|(bd, _)| d < *bd) {
            best = Some((d, path.clone()));
        }
    }
    best.map(|(_, p)| p)
}

pub fn closest_set_match(target: &str, set: &BTreeSet<String>) -> Option<String> {
    let mut best: Option<(usize, String)> = None;
    for item in set {
        let d = levenshtein(target, item);
        if d <= 4 && best.as_ref().is_none_or(|(bd, _)| d < *bd) {
            best = Some((d, item.clone()));
        }
    }
    best.map(|(_, s)| s)
}

pub fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut curr = vec![0usize; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        curr[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b.len()]
}

fn check_sql_doc_parity(rf: &RepoFile, facts: &RepoFacts, out: &mut Vec<Finding>) {
    if facts.sql_tables.is_empty() {
        return;
    }
    let mut in_fence = false;
    for (idx, line) in rf.content.lines().enumerate() {
        let ln = idx + 1;
        if line.trim().starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        for span in extract_inline_backticks(line) {
            let tok = span.trim();
            if tok.contains(' ') || tok.contains('/') || tok.contains(':') || tok.contains('(') {
                continue;
            }
            let Some((tbl_raw, col_raw)) = tok.split_once('.') else {
                continue;
            };
            if col_raw.contains('.') || tbl_raw.is_empty() || col_raw.is_empty() {
                continue;
            }
            let tbl = tbl_raw.to_ascii_lowercase();
            let col = col_raw.to_ascii_lowercase();
            if is_common_file_ext(&col) {
                continue;
            }
            if !col
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
            {
                continue;
            }
            if let Some(cols) = facts.sql_tables.get(&tbl) {
                if !cols.contains(&col) {
                    let sugg = closest_set_match(&col, cols).map(|m| format!("{tbl}.{m}"));
                    out.push(Finding {
                        rule: "DRIFT-SQL".to_string(),
                        severity: Severity::Medium,
                        file: rf.rel_path.clone(),
                        line: ln,
                        message: format!(
                            "Documented SQL column '{tbl}.{col}' does not exist in migrations for table '{tbl}'"
                        ),
                        evidence: tok.to_string(),
                        suggestion: sugg,
                    });
                }
            }
        }
    }
}

fn extract_inline_backticks(line: &str) -> Vec<&str> {
    let mut spans = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let start = i + 1;
            if let Some(end_rel) = line[start..].find('`') {
                spans.push(&line[start..start + end_rel]);
                i = start + end_rel + 1;
                continue;
            }
            break;
        }
        i += 1;
    }
    spans
}

fn is_common_file_ext(ext: &str) -> bool {
    matches!(
        ext,
        "sql"
            | "md"
            | "rs"
            | "go"
            | "ts"
            | "tsx"
            | "js"
            | "jsx"
            | "py"
            | "json"
            | "toml"
            | "yml"
            | "yaml"
            | "html"
            | "css"
            | "sh"
            | "rb"
            | "lock"
            | "txt"
            | "csv"
            | "pdf"
            | "docx"
            | "png"
            | "svg"
    )
}
