pub mod checks;
pub mod claim;
pub mod config;
pub mod facts;
pub mod fix;
pub mod hook;
pub mod mcp;
pub mod sarif;
pub mod walk;

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::checks::run_checks;
    use crate::claim::verify_claims;
    use crate::facts::extract_facts;
    use crate::fix::fix_line_anchors;
    use crate::hook::evaluate_stop_hook;
    use crate::mcp::serve;
    use crate::sarif::{render_findings_github, render_findings_sarif};
    use crate::walk::walk_repo;

    fn temp_workspace(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("undrift-test-{tag}-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_rel(root: &Path, rel: &str, body: &str) {
        let full = root.join(rel);
        if let Some(p) = full.parent() {
            fs::create_dir_all(p).unwrap();
        }
        fs::write(full, body).unwrap();
    }

    #[test]
    fn detects_all_six_drift_rules() {
        let dir = temp_workspace("six-rules");
        write_rel(
            &dir,
            "Cargo.toml",
            "[package]\nname = \"demo\"\nversion = \"2.0.0\"\nedition = \"2021\"\n\n[features]\nfast = []\n",
        );
        write_rel(
            &dir,
            "plugin.json",
            "{\n  \"name\": \"demo\",\n  \"version\": \"1.0.0\"\n}\n",
        );
        write_rel(
            &dir,
            "package.json",
            "{\n  \"name\": \"demo\",\n  \"version\": \"2.0.0\",\n  \"scripts\": {\n    \"build\": \"tsc\"\n  }\n}\n",
        );
        write_rel(&dir, "Makefile", "test:\n\tcargo test\n");
        write_rel(&dir, ".env.example", "OLD_DEAD_KEY=1\n");
        write_rel(
            &dir,
            "src/main.rs",
            "use std::env;\npub fn run_demo() {\n    let _ = env::var(\"API_SECRET_KEY\");\n    let flags = [\"--format\", \"--dir\", \"--fail-on\"];\n    let _ = flags;\n}\n",
        );
        write_rel(
            &dir,
            "skills/bad/SKILL.md",
            "# Missing frontmatter\nNo YAML here.\n",
        );
        write_rel(
            &dir,
            "README.md",
            "# Demo\nSee [missing](src/nope.rs) and `src/main.rs:999`.\n\n```sh\nnpm run test-e2e\nmake deploy-prod\ncargo build --features ghost\ndemo --bogus-flag\n```\n",
        );

        let walk = walk_repo(&dir).unwrap();
        let facts = extract_facts(&walk);
        let findings = run_checks(&walk, &facts);

        let rules: Vec<&str> = findings.iter().map(|f| f.rule.as_str()).collect();
        for expected in [
            "DRIFT-PATH",
            "DRIFT-CMD",
            "DRIFT-FLAG",
            "DRIFT-ENV",
            "DRIFT-VERSION",
            "DRIFT-SKILL",
        ] {
            assert!(
                rules.contains(&expected),
                "missing expected rule {expected}; got {findings:?}"
            );
        }

        let sarif = render_findings_sarif("1.0.0", &findings);
        assert!(sarif.contains("\"version\": \"2.1.0\""));
        assert!(sarif.contains("DRIFT-FLAG"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn claim_verifier_distinguishes_truth_and_hallucination() {
        let dir = temp_workspace("claims");
        write_rel(
            &dir,
            "Cargo.toml",
            "[package]\nname = \"svc\"\nversion = \"1.0.0\"\n",
        );
        write_rel(
            &dir,
            "src/auth.rs",
            "use std::env;\npub fn VerifySession() -> bool {\n    let _ = env::var(\"SESSION_SALT\");\n    let _ = [\"--port\", \"--strict\", \"--json\"];\n    true\n}\n",
        );
        write_rel(&dir, "Makefile", "check:\n\tcargo test\n");

        let walk = walk_repo(&dir).unwrap();
        let facts = extract_facts(&walk);

        let good_reply = "Updated `src/auth.rs:2` (`VerifySession()`), read `SESSION_SALT`, added `svc --strict`, run `make check`.";
        let ok_rep = verify_claims(good_reply, &facts);
        assert_eq!(ok_rep.failed, 0, "unexpected failures: {:?}", ok_rep.checks);
        assert!(ok_rep.verified >= 4);

        let bad_reply = "Updated `src/ghost.rs:42` (`FakeFn()`), read `PHANTOM_TOKEN`, run `svc --nonexistent` and `make nope`.";
        let bad_rep = verify_claims(bad_reply, &facts);
        assert!(
            bad_rep.failed >= 4,
            "expected >=4 failed claims: {:?}",
            bad_rep.checks
        );

        // Verify MCP round-trip.
        let req = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"undrift_claim\",\"arguments\":{\"text\":\"Checked `src/auth.rs:2`\"}}}\n";
        let mut out = Vec::new();
        serve(dir.to_str().unwrap(), "1.0.0", req.as_bytes(), &mut out).unwrap();
        let out_str = String::from_utf8(out).unwrap();
        assert!(
            out_str.contains("VERIFIED"),
            "unexpected MCP reply: {out_str}"
        );

        let stop_bad = r#"{"stop_hook_active":false,"last_assistant_message":"Edited `src/ghost.rs:9` and added `svc --fake`."}"#;
        let blocked = evaluate_stop_hook(&dir, stop_bad).unwrap();
        assert!(
            blocked
                .as_deref()
                .is_some_and(|s| s.contains("\"decision\":\"block\"")),
            "expected stop hook block: {blocked:?}"
        );
        let loop_guard =
            r#"{"stop_hook_active":true,"last_assistant_message":"Edited `src/ghost.rs:9`."}"#;
        assert!(evaluate_stop_hook(&dir, loop_guard).unwrap().is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn route_drift_and_fix_lines_work_end_to_end() {
        let dir = temp_workspace("route-and-fix");
        write_rel(
            &dir,
            "src/server.rs",
            "pub fn routes() {\n    app.route(\"/api/v1/users/{id}\", get(get_user));\n    app.route(\"/api/v1/health\", get(health));\n}\n\npub fn get_user() {}\n",
        );
        write_rel(
            &dir,
            "openapi.yaml",
            "openapi: 3.0.0\npaths:\n  /api/v1/users/{id}:\n    get:\n      summary: ok\n  /api/v1/deleted:\n    post:\n      summary: ghost\n",
        );
        write_rel(
            &dir,
            "README.md",
            "See [get_user](src/server.rs#L99) and `POST /api/v1/ghost`.\n",
        );

        let walk = walk_repo(&dir).unwrap();
        let facts = extract_facts(&walk);
        let findings = run_checks(&walk, &facts);
        assert_eq!(
            findings.iter().filter(|f| f.rule == "DRIFT-ROUTE").count(),
            2,
            "expected 2 DRIFT-ROUTE findings: {findings:?}"
        );
        let gh = render_findings_github(&findings);
        assert!(gh.contains("::error file=openapi.yaml"));

        let fixed = fix_line_anchors(&dir, &walk, &facts, false).unwrap();
        assert_eq!(fixed.len(), 1, "expected 1 fixed anchor: {fixed:?}");
        let new_readme = fs::read_to_string(dir.join("README.md")).unwrap();
        assert!(
            new_readme.contains("src/server.rs#L6"),
            "expected shifted anchor updated to #L6: {new_readme}"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn config_and_sql_drift_work_end_to_end() {
        let dir = temp_workspace("sql-and-config");
        write_rel(
            &dir,
            "migrations/001_init.sql",
            "CREATE TABLE users (\n  id BIGINT PRIMARY KEY,\n  email TEXT NOT NULL,\n  legacy_token TEXT\n);\n",
        );
        write_rel(
            &dir,
            "migrations/002_drop_legacy.sql",
            "ALTER TABLE users DROP COLUMN legacy_token;\nALTER TABLE users ADD COLUMN role TEXT NOT NULL;\n",
        );
        write_rel(
            &dir,
            "docs/schema.md",
            "Users store `users.email`, `users.role`, and stale `users.legacy_token`.\n",
        );
        write_rel(&dir, "docs/archive/old.md", "Broken [old](src/gone.rs)\n");
        write_rel(
            &dir,
            ".undrift.toml",
            "ignore_paths = [\"docs/archive/*\"]\ndisable_rules = [\"DRIFT-ENV\"]\n\n[severity]\n\"DRIFT-SQL\" = \"high\"\n",
        );

        let walk = walk_repo(&dir).unwrap();
        let facts = extract_facts(&walk);
        let findings = run_checks(&walk, &facts);

        let sql_f: Vec<_> = findings.iter().filter(|f| f.rule == "DRIFT-SQL").collect();
        assert_eq!(sql_f.len(), 1, "expected 1 DRIFT-SQL finding: {findings:?}");
        assert_eq!(sql_f[0].severity, crate::checks::Severity::High);
        assert!(
            !findings.iter().any(|f| f.file == "docs/archive/old.md"),
            "ignored archive doc must not report findings"
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
