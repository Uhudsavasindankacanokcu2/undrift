use std::fs;
use std::path::Path;

use crate::checks::{
    extract_backtick_spans, extract_markdown_links, is_external_or_template, split_path_colon_line,
};
use crate::facts::RepoFacts;
use crate::walk::{FileKind, WalkResult};

pub fn fix_line_anchors(
    root: &Path,
    walk: &WalkResult,
    facts: &RepoFacts,
    dry_run: bool,
) -> Result<Vec<String>, String> {
    let mut changes = Vec::new();
    let abs_root = root
        .canonicalize()
        .map_err(|e| format!("cannot resolve {}: {e}", root.display()))?;

    for rf in &walk.files {
        if rf.kind != FileKind::Doc {
            continue;
        }
        let doc_dir = Path::new(&rf.rel_path)
            .parent()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();

        let mut in_fence = false;
        let mut modified = false;
        let mut new_lines: Vec<String> = Vec::with_capacity(rf.line_count);

        for (idx, line) in rf.content.lines().enumerate() {
            let ln = idx + 1;
            let trim = line.trim();
            if trim.starts_with("```") {
                in_fence = !in_fence;
                new_lines.push(line.to_string());
                continue;
            }
            if in_fence {
                new_lines.push(line.to_string());
                continue;
            }

            let mut updated = line.to_string();

            // 1. Repair Markdown links [label](target#Lstart[-Lend])
            for target in extract_markdown_links(&updated) {
                if is_external_or_template(&target) {
                    continue;
                }
                let Some((raw_path, anchor)) = target.split_once('#') else {
                    continue;
                };
                if !anchor.starts_with('L') {
                    continue;
                }
                let resolved = resolve_rel(&doc_dir, raw_path);
                let Some(&max_lines) = facts.files.get(&resolved) else {
                    continue;
                };
                if max_lines == 0 {
                    continue;
                }
                let Some((start_l, end_opt)) = parse_l_range(anchor) else {
                    continue;
                };

                let label = extract_link_label_for(&updated, &target);
                let sym_line = label
                    .as_deref()
                    .and_then(|l| find_symbol_line(&abs_root.join(&resolved), l));

                let mut new_anchor: Option<String> = None;
                if let Some(sl) = sym_line {
                    if sl != start_l {
                        if let Some(el) = end_opt {
                            let span = el.saturating_sub(start_l);
                            let new_end = (sl + span).min(max_lines);
                            new_anchor = Some(format!("L{sl}-L{new_end}"));
                        } else {
                            new_anchor = Some(format!("L{sl}"));
                        }
                    }
                } else if start_l > max_lines || end_opt.is_some_and(|e| e > max_lines) {
                    let ns = start_l.min(max_lines);
                    if let Some(el) = end_opt {
                        let ne = el.min(max_lines).max(ns);
                        new_anchor = Some(format!("L{ns}-L{ne}"));
                    } else {
                        new_anchor = Some(format!("L{ns}"));
                    }
                }

                if let Some(na) = new_anchor {
                    let new_target = format!("{raw_path}#{na}");
                    if new_target != target {
                        updated = updated.replacen(&target, &new_target, 1);
                        modified = true;
                        let verb = if dry_run { "would update" } else { "updated" };
                        changes.push(format!(
                            "{verb} {}:{}  {} -> {}",
                            rf.rel_path, ln, target, new_target
                        ));
                    }
                }
            }

            // 2. Clamp overflowed backticked `path:line` spans
            for span in extract_backtick_spans(&updated) {
                if span.contains(' ') || is_external_or_template(&span) {
                    continue;
                }
                let (path_part, cited_opt) = split_path_colon_line(&span);
                let Some(cited) = cited_opt else {
                    continue;
                };
                let clean = path_part.trim_start_matches("./");
                if let Some(&max_lines) = facts.files.get(clean) {
                    if max_lines > 0 && cited > max_lines {
                        let repl = format!("{path_part}:{max_lines}");
                        updated = updated.replacen(&span, &repl, 1);
                        modified = true;
                        let verb = if dry_run { "would update" } else { "updated" };
                        changes.push(format!(
                            "{verb} {}:{}  {} -> {}",
                            rf.rel_path, ln, span, repl
                        ));
                    }
                }
            }

            new_lines.push(updated);
        }

        if modified && !dry_run {
            let mut out = new_lines.join("\n");
            if rf.content.ends_with('\n') {
                out.push('\n');
            }
            fs::write(&rf.abs_path, out)
                .map_err(|e| format!("failed to write {}: {e}", rf.rel_path))?;
        }
    }

    Ok(changes)
}

fn resolve_rel(doc_dir: &str, raw: &str) -> String {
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

fn parse_l_range(anchor: &str) -> Option<(usize, Option<usize>)> {
    if let Some((a, b)) = anchor.split_once('-') {
        let s: usize = a.trim_start_matches('L').parse().ok()?;
        let e: usize = b.trim_start_matches('L').parse().ok()?;
        Some((s, Some(e)))
    } else {
        let s: usize = anchor.trim_start_matches('L').parse().ok()?;
        Some((s, None))
    }
}

fn extract_link_label_for(line: &str, target: &str) -> Option<String> {
    let needle = format!("]({target})");
    let pos = line.find(&needle)?;
    let before = &line[..pos];
    let open = before.rfind('[')?;
    let raw = before[open + 1..]
        .trim()
        .trim_matches('`')
        .trim_end_matches("()");
    if raw.is_empty() || raw.contains(' ') {
        return None;
    }
    Some(raw.to_string())
}

fn find_symbol_line(path: &Path, sym: &str) -> Option<usize> {
    let text = fs::read_to_string(path).ok()?;
    for (idx, line) in text.lines().enumerate() {
        let trim = line.trim();
        for kw in [
            "fn ",
            "func ",
            "def ",
            "class ",
            "struct ",
            "enum ",
            "trait ",
            "interface ",
            "type ",
            "function ",
        ] {
            if let Some(pos) = trim.find(kw) {
                let after = &trim[pos + kw.len()..];
                let ident: String = after
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                if ident == sym {
                    return Some(idx + 1);
                }
            }
        }
    }
    None
}
