use std::io::{self, Read};
use std::path::Path;

use crate::checks::{run_checks, Severity};
use crate::claim::verify_claims;
use crate::facts::extract_facts;
use crate::sarif::json_escape;
use crate::walk::walk_repo;

/// Evaluates a Claude Code / Codex / Cursor Stop hook JSON payload against disk.
/// Returns Some(block_json) when hallucinated claims are detected, or None to allow.
pub fn evaluate_stop_hook(root: &Path, stdin_json: &str) -> Result<Option<String>, String> {
    if extract_json_bool(stdin_json, "stop_hook_active") == Some(true) {
        // Prevent infinite Stop-hook loops per Claude Code / Codex hook spec.
        return Ok(None);
    }
    let message = extract_json_string(stdin_json, "last_assistant_message")
        .or_else(|| extract_json_string(stdin_json, "assistant_message"))
        .or_else(|| extract_json_string(stdin_json, "response"))
        .or_else(|| extract_json_string(stdin_json, "message"))
        .unwrap_or_default();

    if message.trim().is_empty() {
        return Ok(None);
    }

    let walk = walk_repo(root)?;
    let facts = extract_facts(&walk);
    let rep = verify_claims(&message, &facts);
    if rep.failed == 0 {
        return Ok(None);
    }

    let details: Vec<String> = rep
        .checks
        .iter()
        .filter(|c| !c.verified)
        .take(5)
        .map(|c| format!("[{}] {} ({})", c.kind, c.claim, c.detail))
        .collect();
    let reason = format!(
        "undrift claim caught {} unverified reference(s) in your reply: {}. Verify against disk and correct before finishing.",
        rep.failed,
        details.join("; ")
    );
    Ok(Some(format!(
        "{{\"decision\":\"block\",\"reason\":\"{}\"}}",
        json_escape(&reason)
    )))
}

pub fn run_stop_hook_stdin(dir: &str) -> i32 {
    let mut input = String::new();
    if io::stdin().read_to_string(&mut input).is_err() || input.trim().is_empty() {
        return 0;
    }
    match evaluate_stop_hook(Path::new(dir), &input) {
        Ok(Some(json)) => {
            println!("{json}");
            0
        }
        Ok(None) => 0,
        Err(_) => 0, // Fail open on unreadable workspace so hook never crashes agent session.
    }
}

pub fn run_pre_commit_hook(dir: &str) -> i32 {
    let walk = match walk_repo(Path::new(dir)) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("undrift hook: {e}");
            return 1;
        }
    };
    let facts = extract_facts(&walk);
    let findings = run_checks(&walk, &facts);
    let highs: Vec<_> = findings
        .iter()
        .filter(|f| f.severity >= Severity::High)
        .collect();
    if highs.is_empty() {
        return 0;
    }
    eprintln!(
        "undrift pre-commit: blocked commit due to {} high-severity drift finding(s):",
        highs.len()
    );
    for f in highs {
        eprintln!("  [{}] {}:{} — {}", f.rule, f.file, f.line, f.message);
    }
    1
}

fn extract_json_bool(json: &str, key: &str) -> Option<bool> {
    let needle = format!("\"{key}\"");
    let pos = json.find(&needle)?;
    let rest = json[pos + needle.len()..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    if rest.starts_with("true") {
        Some(true)
    } else if rest.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

fn extract_json_string(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let pos = json.find(&needle)?;
    let rest = json[pos + needle.len()..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let mut out = String::new();
    let mut esc = false;
    for ch in rest.chars() {
        if esc {
            match ch {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                other => out.push(other),
            }
            esc = false;
            continue;
        }
        if ch == '\\' {
            esc = true;
            continue;
        }
        if ch == '"' {
            return Some(out);
        }
        out.push(ch);
    }
    None
}
