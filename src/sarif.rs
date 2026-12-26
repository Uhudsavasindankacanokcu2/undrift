use crate::checks::{Finding, Severity};
use crate::claim::ClaimReport;
use crate::facts::RepoFacts;

pub fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

pub fn render_findings_text(target: &str, files_checked: usize, findings: &[Finding]) -> String {
    let mut out = String::new();
    let high = findings
        .iter()
        .filter(|f| f.severity == Severity::High)
        .count();
    let med = findings
        .iter()
        .filter(|f| f.severity == Severity::Medium)
        .count();
    let low = findings
        .iter()
        .filter(|f| f.severity == Severity::Low)
        .count();
    let status = if findings.is_empty() { "PASS" } else { "DRIFT" };

    out.push_str(&format!(
        "undrift check  [{status}]  ({files_checked} files indexed, {} finding(s))\n  target: {target}\n\n",
        findings.len()
    ));

    if findings.is_empty() {
        out.push_str("no drift detected.\n");
        return out;
    }

    for f in findings {
        out.push_str(&format!(
            "[{:<6}] {:<14} {}:{}\n         {}\n         evidence: {}\n",
            f.severity.as_str().to_ascii_uppercase(),
            f.rule,
            f.file,
            f.line,
            f.message,
            f.evidence
        ));
        if let Some(sug) = &f.suggestion {
            out.push_str(&format!("         hint:     {}\n", sug));
        }
    }
    out.push_str(&format!(
        "\nsummary: {high} high, {med} medium, {low} low\n"
    ));
    out
}

pub fn render_findings_json(target: &str, files_checked: usize, findings: &[Finding]) -> String {
    let mut out = String::from("{\n");
    out.push_str(&format!("  \"target\": \"{}\",\n", json_escape(target)));
    out.push_str(&format!("  \"files_indexed\": {files_checked},\n"));
    out.push_str(&format!("  \"count\": {},\n", findings.len()));
    out.push_str("  \"findings\": [\n");
    for (i, f) in findings.iter().enumerate() {
        let comma = if i + 1 < findings.len() { "," } else { "" };
        let sug = match &f.suggestion {
            Some(s) => format!("\"{}\"", json_escape(s)),
            None => "null".to_string(),
        };
        out.push_str(&format!(
            "    {{\"rule\":\"{}\",\"severity\":\"{}\",\"file\":\"{}\",\"line\":{},\"message\":\"{}\",\"evidence\":\"{}\",\"suggestion\":{}}}{}\n",
            json_escape(&f.rule),
            f.severity.as_str(),
            json_escape(&f.file),
            f.line,
            json_escape(&f.message),
            json_escape(&f.evidence),
            sug,
            comma
        ));
    }
    out.push_str("  ]\n}\n");
    out
}

pub fn render_findings_sarif(version: &str, findings: &[Finding]) -> String {
    let mut out = String::new();
    out.push_str("{\n  \"$schema\": \"https://json.schemastore.org/sarif-2.1.0.json\",\n  \"version\": \"2.1.0\",\n  \"runs\": [{\n");
    out.push_str(&format!(
        "    \"tool\": {{\"driver\": {{\"name\": \"undrift\", \"version\": \"{}\", \"informationUri\": \"https://github.com/Uhudsavasindankacanokcu2/undrift\"}}}},\n",
        json_escape(version)
    ));
    out.push_str("    \"results\": [\n");
    for (i, f) in findings.iter().enumerate() {
        let comma = if i + 1 < findings.len() { "," } else { "" };
        let level = match f.severity {
            Severity::High => "error",
            Severity::Medium => "warning",
            Severity::Low => "note",
        };
        out.push_str(&format!(
            "      {{\"ruleId\":\"{}\",\"level\":\"{}\",\"message\":{{\"text\":\"{}\"}},\"locations\":[{{\"physicalLocation\":{{\"artifactLocation\":{{\"uri\":\"{}\"}},\"region\":{{\"startLine\":{}}}}}}}]}}{}\n",
            json_escape(&f.rule),
            level,
            json_escape(&f.message),
            json_escape(&f.file),
            f.line.max(1),
            comma
        ));
    }
    out.push_str("    ]\n  }]\n}\n");
    out
}

pub fn render_findings_github(findings: &[Finding]) -> String {
    let mut out = String::new();
    for f in findings {
        let level = match f.severity {
            Severity::High => "error",
            Severity::Medium | Severity::Low => "warning",
        };
        let msg = f.message.replace('\n', " ");
        out.push_str(&format!(
            "::{level} file={},line={},title={}::{msg}\n",
            f.file,
            f.line.max(1),
            f.rule
        ));
    }
    out
}

pub fn render_claim_text(rep: &ClaimReport) -> String {
    let status = if rep.failed == 0 {
        "VERIFIED"
    } else {
        "HALLUCINATION_DETECTED"
    };
    let mut out = format!(
        "undrift claim  [{status}]  ({}/{} claims backed by workspace)\n\n",
        rep.verified, rep.total
    );
    if rep.checks.is_empty() {
        out.push_str("no concrete path, line, flag, env, script, or symbol claims found.\n");
        return out;
    }
    for c in &rep.checks {
        let mark = if c.verified { "OK  " } else { "FAIL" };
        out.push_str(&format!(
            "  [{mark}] {:<11} {:<32} {}\n",
            c.kind, c.claim, c.detail
        ));
    }
    out
}

pub fn render_claim_json(rep: &ClaimReport) -> String {
    let mut out = String::from("{\n");
    out.push_str(&format!("  \"total\": {},\n", rep.total));
    out.push_str(&format!("  \"verified\": {},\n", rep.verified));
    out.push_str(&format!("  \"failed\": {},\n", rep.failed));
    out.push_str("  \"checks\": [\n");
    for (i, c) in rep.checks.iter().enumerate() {
        let comma = if i + 1 < rep.checks.len() { "," } else { "" };
        out.push_str(&format!(
            "    {{\"kind\":\"{}\",\"claim\":\"{}\",\"verified\":{},\"detail\":\"{}\"}}{}\n",
            json_escape(&c.kind),
            json_escape(&c.claim),
            c.verified,
            json_escape(&c.detail),
            comma
        ));
    }
    out.push_str("  ]\n}\n");
    out
}

pub fn render_facts_json(facts: &RepoFacts) -> String {
    let bins: Vec<String> = facts
        .cli_binaries
        .iter()
        .map(|s| format!("\"{}\"", json_escape(s)))
        .collect();
    let flags: Vec<String> = facts
        .cli_flags
        .iter()
        .map(|s| format!("\"{}\"", json_escape(s)))
        .collect();
    let scripts: Vec<String> = facts
        .npm_scripts
        .iter()
        .map(|s| format!("\"{}\"", json_escape(s)))
        .collect();
    let targets: Vec<String> = facts
        .make_targets
        .iter()
        .map(|s| format!("\"{}\"", json_escape(s)))
        .collect();
    let envs: Vec<String> = facts
        .code_env_vars
        .keys()
        .map(|s| format!("\"{}\"", json_escape(s)))
        .collect();
    let versions: Vec<String> = facts
        .manifest_versions
        .iter()
        .map(|(k, v)| format!("\"{}\":\"{}\"", json_escape(k), json_escape(v)))
        .collect();

    format!(
        "{{\n  \"files_count\": {},\n  \"cli_binaries\": [{}],\n  \"cli_flags\": [{}],\n  \"npm_scripts\": [{}],\n  \"make_targets\": [{}],\n  \"code_env_vars\": [{}],\n  \"exported_symbols_count\": {},\n  \"manifest_versions\": {{{}}}\n}}\n",
        facts.files.len(),
        bins.join(", "),
        flags.join(", "),
        scripts.join(", "),
        targets.join(", "),
        envs.join(", "),
        facts.exported_symbols.len(),
        versions.join(", ")
    )
}
