use std::env;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use undrift::checks::{run_checks, Severity};
use undrift::claim::verify_claims;
use undrift::facts::extract_facts;
use undrift::mcp::serve;
use undrift::sarif::{
    render_claim_json, render_claim_text, render_facts_json, render_findings_json,
    render_findings_sarif, render_findings_text,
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
  undrift check [dir]        [--format text|json|sarif] [--fail-on low|medium|high]
  undrift claim [file|-]     [--dir .] [--json]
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
    let findings = run_checks(&walk, &facts);

    let out = match format.as_str() {
        "json" => render_findings_json(&dir, facts.files.len(), &findings),
        "sarif" => render_findings_sarif(VERSION, &findings),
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
        "use std::env;\npub fn VerifyToken() -> bool {\n    let _ = env::var(\"APP_SIGNING_KEY\");\n    let _ = [\"--dir\", \"--json\", \"--fail-on\"];\n    true\n}\n",
    );
    write("skills/demo/SKILL.md", "# missing frontmatter\n");
    write(
        "README.md",
        "[dead](src/missing.rs)\n`src/lib.rs:500`\n```sh\nnpm run nope\nmake nope\ncargo build --features nope\napp --ghost-flag\n```\n",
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
    ] {
        if findings.iter().any(|f| f.rule == rule) {
            passed += 1;
        }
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

    let _ = fs::remove_dir_all(&dir);
    if passed == 10 {
        println!("undrift test: PASS (10/10 checks: 6 drift rules, claim verify/reject, SARIF 2.1.0, MCP stdio)");
        0
    } else {
        eprintln!("undrift test: FAIL ({passed}/10 checks passed)");
        1
    }
}
