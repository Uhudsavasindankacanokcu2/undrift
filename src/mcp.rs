use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;

use crate::checks::run_checks;
use crate::claim::verify_claims;
use crate::facts::extract_facts;
use crate::sarif::{json_escape, render_claim_text, render_facts_json, render_findings_text};
use crate::walk::walk_repo;

pub fn serve<R: Read, W: Write>(
    root: &str,
    version: &str,
    reader: R,
    mut writer: W,
) -> Result<(), String> {
    let mut br = BufReader::new(reader);

    while let Some((payload, framed)) = read_message(&mut br)? {
        let trim = payload.trim();
        if trim.is_empty() {
            continue;
        }
        let Some(id_raw) = extract_json_id(trim) else {
            // Notification (no id) -> no response.
            continue;
        };
        let method = extract_json_str_field(trim, "method").unwrap_or_default();
        let response = handle_request(root, version, &id_raw, &method, trim);
        write_message(&mut writer, &response, framed)?;
    }
    Ok(())
}

fn handle_request(
    root: &str,
    version: &str,
    id_raw: &str,
    method: &str,
    full_json: &str,
) -> String {
    match method {
        "initialize" => format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":{id_raw},\"result\":{{\"protocolVersion\":\"2024-11-05\",\"capabilities\":{{\"tools\":{{}}}},\"serverInfo\":{{\"name\":\"undrift\",\"version\":\"{}\"}}}}}}",
            json_escape(version)
        ),
        "ping" => format!("{{\"jsonrpc\":\"2.0\",\"id\":{id_raw},\"result\":{{}}}}"),
        "tools/list" => format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":{id_raw},\"result\":{{\"tools\":[{{\"name\":\"undrift_check\",\"description\":\"Audit docs, AGENTS.md, SKILL.md, .env.example, and manifests against live repository source code.\",\"inputSchema\":{{\"type\":\"object\",\"properties\":{{\"dir\":{{\"type\":\"string\"}}}}}}}},{{\"name\":\"undrift_claim\",\"description\":\"Verify every file path, line number, CLI flag, env var, script, and symbol cited in an AI agent reply or PR summary against disk.\",\"inputSchema\":{{\"type\":\"object\",\"properties\":{{\"text\":{{\"type\":\"string\"}},\"dir\":{{\"type\":\"string\"}}}},\"required\":[\"text\"]}}}},{{\"name\":\"undrift_facts\",\"description\":\"Dump ground-truth repository files, CLI flags, scripts, env vars, and manifest versions.\",\"inputSchema\":{{\"type\":\"object\",\"properties\":{{\"dir\":{{\"type\":\"string\"}}}}}}}}]}}}}",
        ),
        "tools/call" => {
            let tool_name = extract_json_str_field(full_json, "name").unwrap_or_default();
            let dir = extract_json_str_field(full_json, "dir").unwrap_or_else(|| root.to_string());
            let dir_str = if dir.trim().is_empty() { root } else { dir.as_str() };
            let result = match walk_repo(Path::new(dir_str)) {
                Ok(walk) => {
                    let facts = extract_facts(&walk);
                    match tool_name.as_str() {
                        "undrift_check" => {
                            let findings = run_checks(&walk, &facts);
                            Ok(render_findings_text(dir_str, facts.files.len(), &findings))
                        }
                        "undrift_claim" => {
                            let text = extract_json_str_field(full_json, "text").unwrap_or_default();
                            let rep = verify_claims(&text, &facts);
                            Ok(render_claim_text(&rep))
                        }
                        "undrift_facts" => Ok(render_facts_json(&facts)),
                        other => Err(format!("unknown tool: {other}")),
                    }
                }
                Err(e) => Err(e),
            };
            match result {
                Ok(text) => format!(
                    "{{\"jsonrpc\":\"2.0\",\"id\":{id_raw},\"result\":{{\"content\":[{{\"type\":\"text\",\"text\":\"{}\"}}]}}}}" ,
                    json_escape(&text)
                ),
                Err(msg) => format!(
                    "{{\"jsonrpc\":\"2.0\",\"id\":{id_raw},\"error\":{{\"code\":-32602,\"message\":\"{}\"}}}}",
                    json_escape(&msg)
                ),
            }
        }
        other => format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":{id_raw},\"error\":{{\"code\":-32601,\"message\":\"method not found: {}\"}}}}",
            json_escape(other)
        ),
    }
}

fn read_message<R: BufRead>(reader: &mut R) -> Result<Option<(String, bool)>, String> {
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader.read_line(&mut line).map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(None);
        }
        let trim = line.trim();
        if trim.is_empty() {
            continue;
        }
        if trim.starts_with('{') {
            return Ok(Some((trim.to_string(), false)));
        }
        if trim.to_ascii_lowercase().starts_with("content-length:") {
            let val = trim["content-length:".len()..].trim();
            let len: usize = val
                .parse()
                .map_err(|_| format!("invalid Content-Length: {val}"))?;
            if len > 16 * 1024 * 1024 {
                return Err("Content-Length exceeds 16 MiB".to_string());
            }
            loop {
                let mut hdr = String::new();
                let hn = reader.read_line(&mut hdr).map_err(|e| e.to_string())?;
                if hn == 0 || hdr.trim().is_empty() {
                    break;
                }
            }
            let mut buf = vec![0u8; len];
            reader.read_exact(&mut buf).map_err(|e| e.to_string())?;
            return Ok(Some((String::from_utf8_lossy(&buf).to_string(), true)));
        }
    }
}

fn write_message<W: Write>(writer: &mut W, json: &str, framed: bool) -> Result<(), String> {
    if framed {
        write!(writer, "Content-Length: {}\r\n\r\n{}", json.len(), json)
            .map_err(|e| e.to_string())?;
    } else {
        writeln!(writer, "{json}").map_err(|e| e.to_string())?;
    }
    writer.flush().map_err(|e| e.to_string())
}

fn extract_json_id(json: &str) -> Option<String> {
    let pos = json.find("\"id\"")?;
    let rest = json[pos + 4..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    if rest.starts_with("null") {
        return None;
    }
    if let Some(after_q) = rest.strip_prefix('"') {
        let end = after_q.find('"')?;
        return Some(format!("\"{}\"", &after_q[..end]));
    }
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '-'))
        .unwrap_or(rest.len());
    if end == 0 {
        return None;
    }
    Some(rest[..end].to_string())
}

fn extract_json_str_field(json: &str, key: &str) -> Option<String> {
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
