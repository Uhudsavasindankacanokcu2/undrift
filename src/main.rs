use std::env;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use undrift::checks::{run_checks, Severity};
use undrift::claim::verify_claims;
use undrift::facts::extract_facts;
use undrift::fix::fix_line_anchors;
use undrift::hook::{evaluate_stop_hook, run_pre_commit_hook, run_stop_hook_stdin};
use undrift::mcp::serve;
use undrift::sarif::{
    render_claim_json, render_claim_text, render_facts_json, render_findings_github,
    render_findings_json, render_findings_sarif, render_findings_text,
};
use undrift::walk::walk_repo;

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        print_usage();
        process::exit(1);
    }

    let sub = args[0].as_str();
    let rest = &args[1..];
    let code = match sub {
        "check" => cmd_check(rest),
        "claim" => cmd_claim(rest),
        "hook" => cmd_hook(rest),
        "facts" => cmd_facts(rest),
        "bench" => cmd_bench(rest),
        "mcp" => cmd_mcp(rest),
        "test" => cmd_self_test(),
        "version" | "--version" | "-v" => {
            println!("undrift v{VERSION}");
            0
        }
        "help" | "--help" | "-h" => {
            print_usage();
            0
        }
        other => {
            eprintln!("undrift: unknown command '{other}'\n");
            print_usage();
            1
        }
    };
    process::exit(code);
}

fn print_usage() {
    println!(
        "undrift — deterministic cross-artifact truth & agent-claim verifier

Usage:
  undrift check [dir]        [--format text|json|sarif|github] [--fail-on low|medium|high] [--fix-lines] [--dry-run]
  undrift claim [file|-]     [--dir .] [--json]
  undrift hook <stop|pre-commit> [--dir .]
  undrift facts [dir]        [--json]
  undrift bench [dir]        [--json]
  undrift mcp                [--dir .]
  undrift test
  undrift version"
    );
}

fn cmd_check(args: &[String]) -> i32 {
    let mut dir = ".".to_string();
    let mut format = "text".to_string();
    let mut fail_on: Option<Severity> = None;
    let mut fix_lines = false;
    let mut dry_run = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--format" if i + 1 < args.len() => {
                format = args[i + 1].clone();
                i += 2;
            }
            "--fail-on" if i + 1 < args.len() => {
                match Severity::parse(&args[i + 1]) {
                    Some(s) => fail_on = Some(s),
                    None => {
                        eprintln!("undrift: invalid --fail-on value '{}'", args[i + 1]);
                        return 1;
                    }
                }
                i += 2;
            }
            "--dir" if i + 1 < args.len() => {
                dir = args[i + 1].clone();
                i += 2;
            }
            "--fix-lines" => {
                fix_lines = true;
                i += 1;
            }
            "--dry-run" => {
                dry_run = true;
                i += 1;
            }
            s if !s.starts_with('-') => {
                dir = s.to_string();
                i += 1;
            }
            other => {
                eprintln!("undrift check: unknown flag '{other}'");
                return 1;
            }
        }
    }

    let walk = match walk_repo(Path::new(&dir)) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("undrift: {e}");
            return 1;
        }
    };
    let facts = extract_facts(&walk);

    if fix_lines {
        match fix_line_anchors(Path::new(&dir), &walk, &facts, dry_run) {
            Ok(changes) => {
                if changes.is_empty() {
                    println!("undrift fix-lines: all line anchors are already valid.");
                } else {
                    for c in &changes {
                        println!("{c}");
                    }
                }
                return 0;
            }
            Err(e) => {
                eprintln!("undrift fix-lines: {e}");
                return 1;
            }
        }
    }

    let findings = run_checks(&walk, &facts);

    let out = match format.as_str() {
        "json" => render_findings_json(&dir, facts.files.len(), &findings),
        "sarif" => render_findings_sarif(VERSION, &findings),
        "github" => render_findings_github(&findings),
        _ => render_findings_text(&dir, facts.files.len(), &findings),
    };
    print!("{out}");

    if let Some(threshold) = fail_on {
        if findings.iter().any(|f| f.severity >= threshold) {
            return 1;
        }
    }
    0
}

fn cmd_hook(args: &[String]) -> i32 {
    let mut dir = ".".to_string();
    let mut mode = "stop".to_string();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--dir" if i + 1 < args.len() => {
                dir = args[i + 1].clone();
                i += 2;
            }
            "stop" | "pre-commit" => {
                mode = args[i].clone();
                i += 1;
            }
            other => {
                eprintln!("undrift hook: unknown argument '{other}'");
                return 1;
            }
        }
    }
    if dir == "." {
        if let Ok(p) = env::var("CLAUDE_PROJECT_DIR") {
            if !p.trim().is_empty() {
                dir = p;
            }
        } else if let Ok(p) = env::var("CURSOR_PROJECT_DIR") {
            if !p.trim().is_empty() {
                dir = p;
            }
        }
    }
    match mode.as_str() {
        "pre-commit" => run_pre_commit_hook(&dir),
        _ => run_stop_hook_stdin(&dir),
    }
}

fn cmd_claim(args: &[String]) -> i32 {
    let mut dir = ".".to_string();
    let mut as_json = false;
    let mut input_path: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--dir" if i + 1 < args.len() => {
                dir = args[i + 1].clone();
                i += 2;
            }
            "--json" => {
                as_json = true;
                i += 1;
            }
            s if s == "-" || !s.starts_with('-') => {
                input_path = Some(s.to_string());
                i += 1;
            }
            other => {
                eprintln!("undrift claim: unknown flag '{other}'");
                return 1;
            }
        }
    }

    let text = match input_path.as_deref() {
        None | Some("-") => {
            let mut buf = String::new();
            if let Err(e) = io::stdin().read_to_string(&mut buf) {
                eprintln!("undrift claim: stdin read error: {e}");
                return 1;
            }
            buf
        }
        Some(p) => match fs::read_to_string(p) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("undrift claim: cannot read {p}: {e}");
                return 1;
            }
        },
    };

    let walk = match walk_repo(Path::new(&dir)) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("undrift: {e}");
            return 1;
        }
    };
    let facts = extract_facts(&walk);
    let rep = verify_claims(&text, &facts);

    if as_json {
        print!("{}", render_claim_json(&rep));
    } else {
        print!("{}", render_claim_text(&rep));
    }
    if rep.failed > 0 {
        1
    } else {
        0
    }
}

fn cmd_facts(args: &[String]) -> i32 {
    let mut dir = ".".to_string();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--dir" if i + 1 < args.len() => {
                dir = args[i + 1].clone();
                i += 2;
            }
            "--json" => {
                i += 1;
            }
            s if !s.starts_with('-') => {
                dir = s.to_string();
                i += 1;
            }
            other => {
                eprintln!("undrift facts: unknown flag '{other}'");
                return 1;
            }
        }
    }
    let walk = match walk_repo(Path::new(&dir)) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("undrift: {e}");
            return 1;
        }
    };
    let facts = extract_facts(&walk);
    print!("{}", render_facts_json(&facts));
    0
}

fn cmd_bench(args: &[String]) -> i32 {
    let mut dir = ".".to_string();
    let mut as_json = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--dir" if i + 1 < args.len() => {
                dir = args[i + 1].clone();
                i += 2;
            }
            "--json" => {
                as_json = true;
                i += 1;
            }
            s if !s.starts_with('-') => {
                dir = s.to_string();
                i += 1;
            }
            other => {
                eprintln!("undrift bench: unknown flag '{other}'");
                return 1;
            }
        }
    }

    let t0 = Instant::now();
    let walk = match walk_repo(Path::new(&dir)) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("undrift: {e}");
            return 1;
        }
    };
    let facts = extract_facts(&walk);
    let findings = run_checks(&walk, &facts);
    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;

    if as_json {
        println!(
            "{{\"target\":\"{}\",\"files\":{},\"flags\":{},\"symbols\":{},\"findings\":{},\"elapsed_ms\":{:.2}}}",
            dir,
            facts.files.len(),
            facts.cli_flags.len(),
            facts.exported_symbols.len(),
            findings.len(),
            elapsed_ms
        );
    } else {
        println!(
            "undrift bench  {} · {} files · {} flags · {} symbols · {} drift finding(s) · {:.2} ms",
            dir,
            facts.files.len(),
            facts.cli_flags.len(),
            facts.exported_symbols.len(),
            findings.len(),
            elapsed_ms
        );
    }
    0
}

fn cmd_mcp(args: &[String]) -> i32 {
    let mut dir = ".".to_string();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--dir" && i + 1 < args.len() {
            dir = args[i + 1].clone();
            i += 2;
        } else {
            i += 1;
        }
    }
    let stdin = io::stdin();
    let stdout = io::stdout();
    if let Err(e) = serve(&dir, VERSION, stdin.lock(), stdout.lock()) {
        eprintln!("undrift mcp: {e}");
        return 1;
    }
    0
}

fn cmd_self_test() -> i32 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir: PathBuf = env::temp_dir().join(format!("undrift-selftest-{nanos}"));
    let write = |rel: &str, body: &str| {
        let full = dir.join(rel);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(full, body).unwrap();
    };

    write(
        "Cargo.toml",
        "[package]\nname = \"app\"\nversion = \"1.2.0\"\n\n[features]\nmetrics = []\n",
    );
    write("plugin.json", "{\"name\":\"app\",\"version\":\"1.0.0\"}\n");
    write(
        "package.json",
        "{\"name\":\"app\",\"version\":\"1.2.0\",\"scripts\":{\"test\":\"vitest\"}}\n",
    );
    write("Makefile", "build:\n\tcargo build\n");
    write(".env.example", "STALE_VAR=1\n");
    write(
        "src/lib.rs",
        "use std::env;\npub fn VerifyToken() -> bool {\n    let _ = env::var(\"APP_SIGNING_KEY\");\n    let _ = [\"--dir\", \"--json\", \"--fail-on\"];\n    app.route(\"/api/v1/health\", get(health));\n    app.route(\"/api/v1/tokens\", post(create));\n    true\n}\n",
    );
    write(
        "openapi.yaml",
        "openapi: 3.0.0\npaths:\n  /api/v1/ghost:\n    get:\n      summary: missing\n",
    );
    write("skills/demo/SKILL.md", "# missing frontmatter\n");
    write(
        "migrations/001_users.sql",
        "CREATE TABLE users (id INT PRIMARY KEY, email TEXT, old_col TEXT);\nALTER TABLE users DROP COLUMN old_col;\n",
    );
    write(
        "docs/ignored/stale.md",
        "[ignored](src/ignored_missing.rs)\n",
    );
    write(
        ".undrift.toml",
        "ignore_paths = [\"docs/ignored/*\"]\n\n[severity]\n\"DRIFT-SQL\" = \"high\"\n",
    );
    write(
        "README.md",
        "[dead](src/missing.rs)\n[VerifyToken](src/lib.rs#L500)\nColumns: `users.email`, `users.old_col`\n```sh\nnpm run nope\nmake nope\ncargo build --features nope\napp --ghost-flag\n```\n",
    );

    let walk = walk_repo(&dir).unwrap();
    let facts = extract_facts(&walk);
    let findings = run_checks(&walk, &facts);

    let mut passed = 0usize;
    for rule in [
        "DRIFT-PATH",
        "DRIFT-CMD",
        "DRIFT-FLAG",
        "DRIFT-ENV",
        "DRIFT-VERSION",
        "DRIFT-SKILL",
        "DRIFT-ROUTE",
        "DRIFT-SQL",
    ] {
        if findings.iter().any(|f| f.rule == rule) {
            passed += 1;
        }
    }
    if !findings.iter().any(|f| f.file == "docs/ignored/stale.md")
        && findings
            .iter()
            .any(|f| f.rule == "DRIFT-SQL" && f.severity == Severity::High)
    {
        passed += 1;
    }

    let ok_claim = verify_claims(
        "Verified `src/lib.rs:2`, `VerifyToken()`, `APP_SIGNING_KEY`, `app --json`, `make build`.",
        &facts,
    );
    if ok_claim.failed == 0 && ok_claim.verified >= 4 {
        passed += 1;
    }

    let bad_claim = verify_claims(
        "Edited `src/ghost.rs:9`, `GhostFn()`, `GHOST_ENV`, `app --fake`, `npm run fake`.",
        &facts,
    );
    if bad_claim.failed >= 4 {
        passed += 1;
    }

    let sarif = render_findings_sarif(VERSION, &findings);
    if sarif.contains("\"version\": \"2.1.0\"") {
        passed += 1;
    }

    let req = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}\n";
    let mut mcp_out = Vec::new();
    if serve(dir.to_str().unwrap(), VERSION, req.as_bytes(), &mut mcp_out).is_ok()
        && String::from_utf8_lossy(&mcp_out).contains("undrift_claim")
    {
        passed += 1;
    }

    let fixed = fix_line_anchors(&dir, &walk, &facts, false).unwrap_or_default();
    if fixed.len() == 1
        && fs::read_to_string(dir.join("README.md"))
            .unwrap_or_default()
            .contains("src/lib.rs#L2")
    {
        passed += 1;
    }

    let stop_payload =
        "{\"stop_hook_active\":false,\"last_assistant_message\":\"Updated `src/ghost.rs:9`.\"}";
    let loop_payload =
        "{\"stop_hook_active\":true,\"last_assistant_message\":\"Updated `src/ghost.rs:9`.\"}";
    if evaluate_stop_hook(&dir, stop_payload)
        .ok()
        .flatten()
        .is_some_and(|s| s.contains("\"decision\":\"block\""))
        && evaluate_stop_hook(&dir, loop_payload)
            .ok()
            .flatten()
            .is_none()
    {
        passed += 1;
    }

    let _ = fs::remove_dir_all(&dir);
    if passed == 15 {
        println!("undrift test: PASS (15/15 checks: 8 drift rules incl. DRIFT-ROUTE & DRIFT-SQL, .undrift.toml config, --fix-lines, Stop hook, claim verify/reject, SARIF 2.1.0, MCP stdio)");
        0
    } else {
        eprintln!("undrift test: FAIL ({passed}/15 checks passed)");
        1
    }
}
