use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::walk::{FileKind, RepoFile, WalkResult};

#[derive(Debug, Default, Clone)]
pub struct RepoFacts {
    pub files: BTreeMap<String, usize>, // rel_path -> line_count
    pub dirs: BTreeSet<String>,
    pub npm_scripts: BTreeSet<String>,
    pub has_package_json: bool,
    pub make_targets: BTreeSet<String>,
    pub has_makefile: bool,
    pub cargo_features: BTreeSet<String>,
    pub has_cargo_toml: bool,
    pub cli_binaries: BTreeSet<String>,
    pub cli_flags: BTreeSet<String>,
    pub code_env_vars: BTreeMap<String, String>, // VAR -> first file:line
    pub env_example_vars: BTreeMap<String, usize>, // VAR -> line in .env.example
    pub has_env_example: bool,
    pub dockerfile_env_vars: BTreeSet<String>,
    pub exported_symbols: BTreeSet<String>,
    pub manifest_versions: BTreeMap<String, String>, // rel_path -> version
    pub code_routes: BTreeSet<String>,               // "METHOD /norm/path"
    pub openapi_routes: BTreeMap<String, (String, usize)>, // "METHOD /norm/path" -> (file, line)
    pub sql_tables: BTreeMap<String, BTreeSet<String>>, // table_name -> {columns}
}

pub fn extract_facts(walk: &WalkResult) -> RepoFacts {
    let mut facts = RepoFacts {
        files: walk.all_files.clone(),
        dirs: walk.all_dirs.clone(),
        ..Default::default()
    };

    // Detect Go cmd/<bin>/main.go binary names.
    for path in facts.files.keys() {
        let parts: Vec<&str> = path.split('/').collect();
        if parts.len() == 3 && parts[0] == "cmd" && parts[2] == "main.go" {
            facts.cli_binaries.insert(parts[1].to_string());
        }
    }

    for rf in &walk.files {
        match rf.kind {
            FileKind::Manifest => parse_manifest(rf, &mut facts),
            FileKind::Code => parse_code_facts(rf, &mut facts),
            FileKind::Sql => parse_sql_migration(rf, &mut facts),
            _ => {}
        }
    }

    // Add universal CLI flags always accepted by generated binaries.
    if !facts.cli_flags.is_empty() {
        facts.cli_flags.insert("--help".to_string());
        facts.cli_flags.insert("--version".to_string());
    }
    facts
}

fn parse_manifest(rf: &RepoFile, facts: &mut RepoFacts) {
    let base = Path::new(&rf.rel_path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    match base.as_str() {
        "cargo.toml" if rf.rel_path == "Cargo.toml" => {
            facts.has_cargo_toml = true;
            let mut section = String::new();
            for line in rf.content.lines() {
                let trim = line.trim();
                if trim.starts_with('[') && trim.ends_with(']') {
                    section = trim.trim_matches(&['[', ']'][..]).trim().to_string();
                    continue;
                }
                if trim.is_empty() || trim.starts_with('#') {
                    continue;
                }
                if section == "package" {
                    if let Some(v) = extract_toml_str(trim, "name") {
                        facts.cli_binaries.insert(v);
                    }
                    if let Some(v) = extract_toml_str(trim, "version") {
                        facts.manifest_versions.insert(rf.rel_path.clone(), v);
                    }
                } else if section == "bin" {
                    if let Some(v) = extract_toml_str(trim, "name") {
                        facts.cli_binaries.insert(v);
                    }
                } else if section == "features" {
                    if let Some((k, _)) = trim.split_once('=') {
                        let feat = k.trim().trim_matches('"');
                        if !feat.is_empty() {
                            facts.cargo_features.insert(feat.to_string());
                        }
                    }
                }
            }
        }
        "package.json" if rf.rel_path == "package.json" => {
            facts.has_package_json = true;
            if let Some(ver) = extract_json_top_string(&rf.content, "version") {
                facts.manifest_versions.insert(rf.rel_path.clone(), ver);
            }
            if let Some(block) = extract_json_object_block(&rf.content, "scripts") {
                for key in extract_json_object_keys(&block) {
                    facts.npm_scripts.insert(key);
                }
            }
            if let Some(block) = extract_json_object_block(&rf.content, "bin") {
                for key in extract_json_object_keys(&block) {
                    facts.cli_binaries.insert(key);
                }
            }
        }
        "makefile" | "gnumakefile" if !rf.rel_path.contains('/') => {
            facts.has_makefile = true;
            for line in rf.content.lines() {
                if line.starts_with('\t') || line.starts_with(' ') || line.starts_with('#') {
                    continue;
                }
                if let Some((lhs, rhs)) = line.split_once(':') {
                    if rhs.starts_with('=') {
                        continue;
                    }
                    for tok in lhs.split_whitespace() {
                        if !tok.starts_with('.')
                            && !tok.contains('$')
                            && !tok.contains('%')
                            && !tok.is_empty()
                        {
                            facts.make_targets.insert(tok.to_string());
                        }
                    }
                }
            }
        }
        "plugin.json" | "gemini-extension.json" => {
            if let Some(ver) = extract_json_top_string(&rf.content, "version") {
                facts.manifest_versions.insert(rf.rel_path.clone(), ver);
            }
        }
        "plugin.yaml" => {
            for line in rf.content.lines() {
                let trim = line.trim();
                if let Some(rest) = trim.strip_prefix("version:") {
                    let v = rest.trim().trim_matches(&['"', '\''][..]);
                    if !v.is_empty() {
                        facts
                            .manifest_versions
                            .insert(rf.rel_path.clone(), v.to_string());
                    }
                    break;
                }
            }
        }
        ".env.example" | ".env.sample" if !rf.rel_path.contains('/') => {
            facts.has_env_example = true;
            for (idx, line) in rf.content.lines().enumerate() {
                let trim = line.trim();
                if trim.is_empty() || trim.starts_with('#') {
                    continue;
                }
                let trim = trim.strip_prefix("export ").unwrap_or(trim).trim();
                if let Some((k, _)) = trim.split_once('=') {
                    let key = k.trim();
                    if is_env_var_name(key) {
                        facts.env_example_vars.insert(key.to_string(), idx + 1);
                    }
                }
            }
        }
        "dockerfile" => {
            for line in rf.content.lines() {
                let trim = line.trim();
                if let Some(rest) = trim
                    .strip_prefix("ENV ")
                    .or_else(|| trim.strip_prefix("ARG "))
                {
                    for part in rest.split_whitespace() {
                        let k = part.split('=').next().unwrap_or("");
                        if is_env_var_name(k) {
                            facts.dockerfile_env_vars.insert(k.to_string());
                        }
                    }
                }
            }
        }
        "openapi.yaml" | "openapi.yml" | "swagger.yaml" => {
            parse_openapi_yaml(rf, facts);
        }
        "openapi.json" | "swagger.json" => {
            parse_openapi_json(rf, facts);
        }
        _ => {}
    }
}

fn parse_code_facts(rf: &RepoFile, facts: &mut RepoFacts) {
    let is_test = rf.rel_path.ends_with("_test.go")
        || rf.rel_path.contains(".test.")
        || rf.rel_path.contains(".spec.")
        || rf.rel_path.starts_with("tests/");

    for (idx, line) in rf.content.lines().enumerate() {
        let ln = idx + 1;
        let trim = line.trim();

        // 1. CLI flags defined in source code.
        extract_cli_flags_from_line(line, &mut facts.cli_flags);

        // 2. Environment variables read in production code.
        if !is_test {
            for var in extract_env_vars_from_line(line) {
                if !is_standard_os_env(&var) {
                    facts
                        .code_env_vars
                        .entry(var)
                        .or_insert_with(|| format!("{}:{}", rf.rel_path, ln));
                }
            }
        }

        // 3. Exported symbols for claim verification.
        if let Some(sym) = extract_exported_symbol(trim, &rf.rel_path) {
            facts.exported_symbols.insert(sym);
        }

        // 4. HTTP routes registered in production code.
        if !is_test {
            for route in extract_code_routes_from_line(line) {
                facts.code_routes.insert(route);
            }
        }
    }
}

pub fn normalize_route_path(raw: &str) -> Option<String> {
    let clean = raw.trim().split('?').next().unwrap_or("").trim();
    if !clean.starts_with('/') || clean.len() < 2 || clean.contains(' ') {
        return None;
    }
    let trimmed = clean.trim_end_matches('/');
    let mut parts = Vec::new();
    for seg in trimmed.split('/') {
        if seg.is_empty() {
            continue;
        }
        if seg.starts_with(':')
            || (seg.starts_with('{') && seg.ends_with('}'))
            || (seg.starts_with('<') && seg.ends_with('>'))
            || (seg.starts_with('[') && seg.ends_with(']'))
        {
            parts.push("{}");
        } else {
            parts.push(seg);
        }
    }
    if parts.is_empty() {
        return None;
    }
    Some(format!("/{}", parts.join("/")))
}

fn extract_code_routes_from_line(line: &str) -> Vec<String> {
    let mut out = Vec::new();

    // Go net/http: HandleFunc("/api/users", ...) or Handle("GET /api/users/{id}", ...)
    for needle in ["HandleFunc(", "Handle("] {
        if let Some(pos) = line.find(needle) {
            if let Some(val) = extract_leading_quoted(&line[pos + needle.len()..]) {
                let (method, path) = split_method_path(&val);
                if let Some(norm) = normalize_route_path(path) {
                    out.push(format!("{method} {norm}"));
                }
            }
        }
    }

    // Rust Axum: .route("/api/users", get(...).post(...))
    if let Some(pos) = line.find(".route(") {
        let rest = &line[pos + 7..];
        if let Some(val) = extract_leading_quoted(rest) {
            if let Some(norm) = normalize_route_path(&val) {
                let low = rest.to_ascii_lowercase();
                let mut matched_verb = false;
                for (pat, verb) in [
                    ("get(", "GET"),
                    ("post(", "POST"),
                    ("put(", "PUT"),
                    ("delete(", "DELETE"),
                    ("patch(", "PATCH"),
                ] {
                    if low.contains(pat) {
                        out.push(format!("{verb} {norm}"));
                        matched_verb = true;
                    }
                }
                if !matched_verb {
                    out.push(format!("ANY {norm}"));
                }
            }
        }
    }

    // Method-named calls across Go (Gin/Echo/Chi/Fiber), JS/TS (Express/Fastify/Hono), Python (FastAPI/Flask), Rust Actix (#[get(...)])
    for (needle, verb) in [
        (".GET(", "GET"),
        (".POST(", "POST"),
        (".PUT(", "PUT"),
        (".DELETE(", "DELETE"),
        (".PATCH(", "PATCH"),
        (".get(", "GET"),
        (".post(", "POST"),
        (".put(", "PUT"),
        (".delete(", "DELETE"),
        (".patch(", "PATCH"),
        ("#[get(", "GET"),
        ("#[post(", "POST"),
        ("#[put(", "PUT"),
        ("#[delete(", "DELETE"),
        ("#[patch(", "PATCH"),
    ] {
        if let Some(pos) = line.find(needle) {
            if let Some(val) = extract_leading_quoted(&line[pos + needle.len()..]) {
                if let Some(norm) = normalize_route_path(&val) {
                    out.push(format!("{verb} {norm}"));
                }
            }
        }
    }
    out
}

fn split_method_path(raw: &str) -> (&'static str, &str) {
    let t = raw.trim();
    for (prefix, verb) in [
        ("GET ", "GET"),
        ("POST ", "POST"),
        ("PUT ", "PUT"),
        ("DELETE ", "DELETE"),
        ("PATCH ", "PATCH"),
    ] {
        if let Some(rest) = t.strip_prefix(prefix) {
            return (verb, rest.trim());
        }
    }
    ("ANY", t)
}

fn parse_openapi_yaml(rf: &RepoFile, facts: &mut RepoFacts) {
    let mut in_paths = false;
    let mut cur_path: Option<String> = None;
    for (idx, line) in rf.content.lines().enumerate() {
        let ln = idx + 1;
        let trim = line.trim();
        if trim.is_empty() || trim.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent == 0 {
            in_paths = trim == "paths:";
            cur_path = None;
            continue;
        }
        if !in_paths {
            continue;
        }
        if let Some(raw_p) = trim.strip_suffix(':') {
            let unq = raw_p.trim_matches(&['"', '\''][..]);
            if unq.starts_with('/') {
                cur_path = normalize_route_path(unq);
                continue;
            }
            if let Some(ref p) = cur_path {
                let verb = match unq.to_ascii_lowercase().as_str() {
                    "get" => Some("GET"),
                    "post" => Some("POST"),
                    "put" => Some("PUT"),
                    "delete" => Some("DELETE"),
                    "patch" => Some("PATCH"),
                    _ => None,
                };
                if let Some(v) = verb {
                    facts
                        .openapi_routes
                        .insert(format!("{v} {p}"), (rf.rel_path.clone(), ln));
                }
            }
        }
    }
}

fn parse_openapi_json(rf: &RepoFile, facts: &mut RepoFacts) {
    let mut cur_path: Option<String> = None;
    for (idx, line) in rf.content.lines().enumerate() {
        let ln = idx + 1;
        let trim = line.trim();
        if let Some(rest) = trim.strip_prefix("\"/") {
            if let Some(end) = rest.find('"') {
                let raw = format!("/{}", &rest[..end]);
                cur_path = normalize_route_path(&raw);
                continue;
            }
        }
        if let Some(ref p) = cur_path {
            for (k, verb) in [
                ("\"get\":", "GET"),
                ("\"post\":", "POST"),
                ("\"put\":", "PUT"),
                ("\"delete\":", "DELETE"),
                ("\"patch\":", "PATCH"),
            ] {
                if trim.starts_with(k) {
                    facts
                        .openapi_routes
                        .insert(format!("{verb} {p}"), (rf.rel_path.clone(), ln));
                }
            }
        }
    }
}

fn extract_cli_flags_from_line(line: &str, out: &mut BTreeSet<String>) {
    // Go flag package: flag.String("budget", ...), fs.Bool("fail-on-uncovered", ...)
    for needle in [
        ".String(",
        ".Bool(",
        ".Int(",
        ".Int64(",
        ".Uint(",
        ".Float64(",
        ".Duration(",
        ".StringVar(",
        ".BoolVar(",
        ".IntVar(",
        ".Int64Var(",
        ".UintVar(",
        ".Float64Var(",
        ".DurationVar(",
    ] {
        if let Some(pos) = line.find(needle) {
            let after = &line[pos + needle.len()..];
            if let Some(q1) = after.find('"') {
                let rest = &after[q1 + 1..];
                if let Some(q2) = rest.find('"') {
                    let name = &rest[..q2];
                    if is_flag_token(name) {
                        out.insert(format!("--{name}"));
                    }
                }
            }
        }
    }

    // Rust clap / manual match arms / Python argparse / JS commander: quoted "--some-flag"
    let bytes = line.as_bytes();
    let mut i = 0;
    while i + 4 < bytes.len() {
        let q = bytes[i];
        if (q == b'"' || q == b'\'') && bytes[i + 1] == b'-' && bytes[i + 2] == b'-' {
            let start = i + 3;
            let mut j = start;
            while j < bytes.len() && bytes[j] != q && !bytes[j].is_ascii_whitespace() {
                if bytes[j] == b'=' {
                    break;
                }
                j += 1;
            }
            if j > start {
                let name = &line[start..j];
                if is_flag_token(name) {
                    out.insert(format!("--{name}"));
                }
            }
            i = j;
        }
        i += 1;
    }

    // Rust clap #[arg(long = "foo")]
    if let Some(pos) = line.find("long = \"") {
        let rest = &line[pos + 8..];
        if let Some(end) = rest.find('"') {
            let name = &rest[..end];
            if is_flag_token(name) {
                out.insert(format!("--{name}"));
            }
        }
    }
}

fn is_flag_token(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 40
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        && s.bytes().next().is_some_and(|b| b.is_ascii_alphabetic())
}

fn extract_env_vars_from_line(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    for needle in [
        "os.Getenv(",
        "os.LookupEnv(",
        "env::var(",
        "env::var_os(",
        "option_env!(",
        "os.getenv(",
        "os.environ.get(",
        "os.environ[",
    ] {
        let mut search = line;
        while let Some(pos) = search.find(needle) {
            let after = &search[pos + needle.len()..];
            if let Some(name) = extract_leading_quoted(after) {
                if is_env_var_name(&name) {
                    out.push(name);
                }
            }
            search = after;
        }
    }
    for prefix in ["process.env.", "import.meta.env."] {
        let mut search = line;
        while let Some(pos) = search.find(prefix) {
            let after = &search[pos + prefix.len()..];
            let end = after
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(after.len());
            let name = &after[..end];
            if is_env_var_name(name) {
                out.push(name.to_string());
            }
            search = &after[end..];
        }
    }
    out
}

fn extract_leading_quoted(s: &str) -> Option<String> {
    let trim = s.trim_start();
    let q = trim.chars().next()?;
    if q != '"' && q != '\'' {
        return None;
    }
    let rest = &trim[1..];
    let end = rest.find(q)?;
    Some(rest[..end].to_string())
}

pub fn is_env_var_name(s: &str) -> bool {
    s.len() >= 3
        && s.bytes().next().is_some_and(|b| b.is_ascii_uppercase())
        && s.bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

pub fn is_standard_os_env(name: &str) -> bool {
    matches!(
        name,
        "PATH"
            | "HOME"
            | "USER"
            | "USERNAME"
            | "SHELL"
            | "TERM"
            | "TMPDIR"
            | "TEMP"
            | "TMP"
            | "PWD"
            | "OLDPWD"
            | "LANG"
            | "LC_ALL"
            | "TZ"
            | "CI"
            | "NO_COLOR"
            | "FORCE_COLOR"
            | "RUST_BACKTRACE"
            | "RUST_LOG"
            | "GOPATH"
            | "GOROOT"
            | "GOOS"
            | "GOARCH"
            | "CGO_ENABLED"
            | "NODE_ENV"
            | "APPDATA"
            | "LOCALAPPDATA"
            | "USERPROFILE"
            | "XDG_CONFIG_HOME"
            | "XDG_CACHE_HOME"
            | "XDG_DATA_HOME"
            | "HTTP_PROXY"
            | "HTTPS_PROXY"
            | "NO_PROXY"
            | "SSL_CERT_FILE"
            | "EDITOR"
            | "VISUAL"
            | "PAGER"
            | "RUNNER_OS"
            | "GITHUB_WORKSPACE"
            | "GITHUB_REF_NAME"
            | "GITHUB_TOKEN"
            | "GITHUB_ACTIONS"
    ) || name.starts_with("GITHUB_")
        || name.starts_with("XDG_")
        || name.starts_with("CARGO_")
}

fn extract_exported_symbol(trim: &str, rel_path: &str) -> Option<String> {
    if rel_path.ends_with(".rs") {
        for kw in [
            "pub fn ",
            "pub async fn ",
            "pub struct ",
            "pub enum ",
            "pub trait ",
        ] {
            if let Some(rest) = trim.strip_prefix(kw) {
                return take_ident(rest);
            }
        }
    } else if rel_path.ends_with(".go") {
        if let Some(rest) = trim.strip_prefix("func ") {
            let rest = if rest.starts_with('(') {
                rest.split_once(')')
                    .map(|(_, r)| r.trim_start())
                    .unwrap_or("")
            } else {
                rest
            };
            let ident = take_ident(rest)?;
            if ident.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
                return Some(ident);
            }
        } else if let Some(rest) = trim.strip_prefix("type ") {
            let ident = take_ident(rest)?;
            if ident.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
                return Some(ident);
            }
        }
    } else if rel_path.ends_with(".ts")
        || rel_path.ends_with(".tsx")
        || rel_path.ends_with(".js")
        || rel_path.ends_with(".mjs")
    {
        for kw in [
            "export function ",
            "export async function ",
            "export class ",
            "export interface ",
            "export type ",
            "export const ",
        ] {
            if let Some(rest) = trim.strip_prefix(kw) {
                return take_ident(rest);
            }
        }
    } else if rel_path.ends_with(".py") {
        for kw in ["def ", "async def ", "class "] {
            if let Some(rest) = trim.strip_prefix(kw) {
                let ident = take_ident(rest)?;
                if !ident.starts_with('_') {
                    return Some(ident);
                }
            }
        }
    }
    None
}

fn take_ident(s: &str) -> Option<String> {
    let end = s
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(s.len());
    if end == 0 {
        return None;
    }
    Some(s[..end].to_string())
}

fn extract_toml_str(line: &str, key: &str) -> Option<String> {
    let (lhs, rhs) = line.split_once('=')?;
    if lhs.trim() != key {
        return None;
    }
    let val = rhs.trim();
    if let Some(rest) = val.strip_prefix('"') {
        let end = rest.find('"')?;
        return Some(rest[..end].to_string());
    }
    None
}

pub fn extract_json_top_string(content: &str, key: &str) -> Option<String> {
    let bytes = content.as_bytes();
    let mut depth = 0i32;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => {
                depth += 1;
                i += 1;
            }
            b'}' => {
                depth -= 1;
                i += 1;
            }
            b'"' => {
                let start = i + 1;
                i = start;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    if bytes[i] == b'"' {
                        break;
                    }
                    i += 1;
                }
                let tok = &content[start..i.min(bytes.len())];
                i = (i + 1).min(bytes.len());
                if depth == 1 && tok == key {
                    let rest = content[i..].trim_start();
                    if let Some(after_colon) = rest.strip_prefix(':') {
                        let val = after_colon.trim_start();
                        if let Some(after_q) = val.strip_prefix('"') {
                            if let Some(end) = after_q.find('"') {
                                return Some(after_q[..end].to_string());
                            }
                        }
                    }
                }
            }
            _ => i += 1,
        }
    }
    None
}

fn extract_json_object_block(content: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let pos = content.find(&needle)?;
    let rest = &content[pos + needle.len()..];
    let brace = rest.find('{')?;
    let mut depth = 0i32;
    let mut in_str = false;
    let mut esc = false;
    for (idx, ch) in rest[brace..].char_indices() {
        if esc {
            esc = false;
            continue;
        }
        if in_str {
            if ch == '\\' {
                esc = true;
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        match ch {
            '"' => in_str = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(rest[brace..brace + idx + 1].to_string());
                }
            }
            _ => {}
        }
    }
    None
}

fn extract_json_object_keys(block: &str) -> Vec<String> {
    let mut keys = Vec::new();
    for line in block.lines() {
        let trim = line.trim();
        if let Some(rest) = trim.strip_prefix('"') {
            if let Some(end) = rest.find('"') {
                let after = rest[end + 1..].trim_start();
                if after.starts_with(':') {
                    keys.push(rest[..end].to_string());
                }
            }
        }
    }
    keys
}

fn clean_sql_ident(raw: &str) -> String {
    let t = raw
        .trim()
        .trim_end_matches(&[';', ',', '('][..])
        .trim_matches(&['"', '`', '[', ']'][..]);
    // Strip optional schema prefix like public.users -> users
    let base = t.rsplit('.').next().unwrap_or(t);
    base.trim_matches(&['"', '`', '[', ']'][..])
        .to_ascii_lowercase()
}

fn parse_sql_migration(rf: &RepoFile, facts: &mut RepoFacts) {
    // Strip -- single-line SQL comments and split by statements (';')
    let mut cleaned = String::with_capacity(rf.content.len());
    for line in rf.content.lines() {
        let code = match line.find("--") {
            Some(idx) => &line[..idx],
            None => line,
        };
        cleaned.push_str(code);
        cleaned.push('\n');
    }

    for stmt_raw in cleaned.split(';') {
        let stmt = stmt_raw.trim();
        if stmt.is_empty() {
            continue;
        }
        let upper = stmt.to_ascii_uppercase();

        if upper.starts_with("CREATE TABLE") {
            if let Some(open) = stmt.find('(') {
                let header = stmt[..open].trim();
                let words: Vec<&str> = header.split_whitespace().collect();
                if let Some(tbl_raw) = words.last() {
                    let tbl = clean_sql_ident(tbl_raw);
                    if !tbl.is_empty() {
                        let cols = facts.sql_tables.entry(tbl).or_default();
                        if let Some(close) = stmt.rfind(')') {
                            if close > open {
                                for col_def in split_top_level_commas(&stmt[open + 1..close]) {
                                    let d = col_def.trim();
                                    let du = d.to_ascii_uppercase();
                                    if d.is_empty()
                                        || du.starts_with("PRIMARY KEY")
                                        || du.starts_with("FOREIGN KEY")
                                        || du.starts_with("CONSTRAINT ")
                                        || du.starts_with("UNIQUE")
                                        || du.starts_with("CHECK")
                                        || du.starts_with("INDEX ")
                                        || du.starts_with("KEY ")
                                    {
                                        continue;
                                    }
                                    if let Some(first) = d.split_whitespace().next() {
                                        let col = clean_sql_ident(first);
                                        if !col.is_empty() {
                                            cols.insert(col);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        } else if upper.starts_with("DROP TABLE") {
            let words: Vec<&str> = stmt.split_whitespace().collect();
            if let Some(tbl_raw) = words
                .iter()
                .rev()
                .find(|w| !matches!(w.to_ascii_uppercase().as_str(), "CASCADE" | "RESTRICT"))
            {
                let tbl = clean_sql_ident(tbl_raw);
                facts.sql_tables.remove(&tbl);
            }
        } else if upper.starts_with("ALTER TABLE") {
            let words: Vec<&str> = stmt.split_whitespace().collect();
            if words.len() >= 5 {
                let mut idx = 2usize;
                if words.get(idx).is_some_and(|w| w.eq_ignore_ascii_case("IF"))
                    && words
                        .get(idx + 1)
                        .is_some_and(|w| w.eq_ignore_ascii_case("EXISTS"))
                {
                    idx += 2;
                }
                if words
                    .get(idx)
                    .is_some_and(|w| w.eq_ignore_ascii_case("ONLY"))
                {
                    idx += 1;
                }
                let Some(tbl_raw) = words.get(idx) else {
                    continue;
                };
                let tbl = clean_sql_ident(tbl_raw);
                let action_start = idx + 1;
                let rest_words = &words[action_start..];
                if rest_words.len() >= 2 {
                    let act = rest_words[0].to_ascii_uppercase();
                    if act == "ADD" {
                        let mut cidx = 1;
                        if rest_words
                            .get(cidx)
                            .is_some_and(|w| w.eq_ignore_ascii_case("COLUMN"))
                        {
                            cidx += 1;
                        }
                        if rest_words
                            .get(cidx)
                            .is_some_and(|w| w.eq_ignore_ascii_case("IF"))
                            && rest_words
                                .get(cidx + 1)
                                .is_some_and(|w| w.eq_ignore_ascii_case("NOT"))
                            && rest_words
                                .get(cidx + 2)
                                .is_some_and(|w| w.eq_ignore_ascii_case("EXISTS"))
                        {
                            cidx += 3;
                        }
                        if let Some(col_raw) = rest_words.get(cidx) {
                            let cu = col_raw.to_ascii_uppercase();
                            if !matches!(
                                cu.as_str(),
                                "CONSTRAINT" | "PRIMARY" | "FOREIGN" | "UNIQUE" | "CHECK" | "INDEX"
                            ) {
                                let col = clean_sql_ident(col_raw);
                                if !col.is_empty() {
                                    facts.sql_tables.entry(tbl).or_default().insert(col);
                                }
                            }
                        }
                    } else if act == "DROP" {
                        let mut cidx = 1;
                        if rest_words
                            .get(cidx)
                            .is_some_and(|w| w.eq_ignore_ascii_case("COLUMN"))
                        {
                            cidx += 1;
                        }
                        if rest_words
                            .get(cidx)
                            .is_some_and(|w| w.eq_ignore_ascii_case("IF"))
                            && rest_words
                                .get(cidx + 1)
                                .is_some_and(|w| w.eq_ignore_ascii_case("EXISTS"))
                        {
                            cidx += 2;
                        }
                        if let Some(col_raw) = rest_words.get(cidx) {
                            let col = clean_sql_ident(col_raw);
                            if let Some(cols) = facts.sql_tables.get_mut(&tbl) {
                                cols.remove(&col);
                            }
                        }
                    } else if act == "RENAME"
                        && rest_words
                            .get(1)
                            .is_some_and(|w| w.eq_ignore_ascii_case("COLUMN"))
                        && rest_words.len() >= 5
                        && rest_words[3].eq_ignore_ascii_case("TO")
                    {
                        let old_c = clean_sql_ident(rest_words[2]);
                        let new_c = clean_sql_ident(rest_words[4]);
                        if let Some(cols) = facts.sql_tables.get_mut(&tbl) {
                            cols.remove(&old_c);
                            if !new_c.is_empty() {
                                cols.insert(new_c);
                            }
                        }
                    }
                }
            }
        }
    }
}

fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (i, ch) in s.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < s.len() {
        parts.push(&s[start..]);
    }
    parts
}
