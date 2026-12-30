//! What `scripts/check-smoke.sh` lets through, on made-up bench output.
#![cfg(unix)]

use serde_json::json;
use std::path::Path;
use std::process::Command;

const ENGLISH: &str = "Nobody knows.\n\nThe ink has faded.\n";
const JAPANESE: &str = "誰も知らない。\n\nインクは褪せた。\n";

/// Judge a run of two texts answered as `answers`; the complaints if refused.
fn check(answers: &str, failed: usize, backend: &str, task: Option<&str>) -> Result<(), String> {
    let out = tempfile::tempdir().unwrap();
    let summary = [
        json!({"mode": "engine", "engine": {"backend": backend}}),
        json!({"mode": "engine", "run": 1, "texts": 2, "failed": failed}),
        json!({"mode": "engine", "run": "all-in-one", "texts": 2, "failed": 0}),
    ]
    .map(|record| record.to_string())
    .join("\n");
    std::fs::write(out.path().join("summary.jsonl"), summary).unwrap();
    for name in ["engine-run1.txt", "engine-all-in-one.txt"] {
        std::fs::write(out.path().join(name), answers).unwrap();
    }
    let output = Command::new("sh")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/check-smoke.sh"))
        .arg(out.path())
        .arg("2")
        .args(task)
        .output()
        .unwrap();
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8(output.stderr).unwrap())
    }
}

#[test]
fn a_translation_must_be_japanese() {
    assert_eq!(check(JAPANESE, 0, "cpu", None), Ok(()));
    assert_eq!(check(JAPANESE, 0, "cpu", Some("translate")), Ok(()));
    let refused = check(ENGLISH, 0, "cpu", None).unwrap_err();
    assert!(refused.contains("holds no Japanese"), "{refused}");
}

#[test]
fn a_chat_may_answer_in_any_language() {
    assert_eq!(check(ENGLISH, 0, "cpu", Some("chat")), Ok(()));
}

#[test]
fn a_chat_with_an_empty_or_failed_answer_is_refused() {
    let empty = check("Nobody knows.\n\n\n", 0, "cpu", Some("chat")).unwrap_err();
    assert!(empty.contains("holds 1 answers, not 2"), "{empty}");
    let failed = "Nobody knows.\n\n<error: no answer>\n";
    let failed = check(failed, 0, "cpu", Some("chat")).unwrap_err();
    assert!(failed.contains("holds an error"), "{failed}");
}

#[test]
fn a_chat_is_held_to_the_cpu_and_to_no_failures() {
    let failures = check(ENGLISH, 1, "cpu", Some("chat")).unwrap_err();
    assert!(failures.contains("had 1 failures"), "{failures}");
    let gpu = check(ENGLISH, 0, "metal", Some("chat")).unwrap_err();
    assert!(gpu.contains("not the CPU"), "{gpu}");
}

#[test]
fn an_unknown_task_is_refused() {
    let refused = check(JAPANESE, 0, "cpu", Some("sing")).unwrap_err();
    assert!(refused.contains("unknown task"), "{refused}");
}
