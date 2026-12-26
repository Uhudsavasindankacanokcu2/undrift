pub mod checks;
pub mod claim;
pub mod facts;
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
    use crate::mcp::serve;
    use crate::sarif::render_findings_sarif;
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

        let _ = fs::remove_dir_all(&dir);
    }
}
