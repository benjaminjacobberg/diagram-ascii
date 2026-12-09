//! CLI integration tests: exit codes, stdin, flags.

use assert_cmd::cmd::Command;
use predicates::prelude::*;

fn cmd() -> Command {
    Command::cargo_bin("diagram-ascii").unwrap()
}

const FLOW: &str = "flowchart TD\nA --> B\n";

#[test]
fn stdin_renders() {
    cmd()
        .write_stdin(FLOW)
        .assert()
        .success()
        .stdout(predicate::str::contains("A"));
}

#[test]
fn file_arg_renders() {
    let tmp = std::env::temp_dir().join("diagram-ascii-test-flow.mmd");
    std::fs::write(&tmp, FLOW).unwrap();
    cmd()
        .arg(&tmp)
        .assert()
        .success()
        .stdout(predicate::str::contains("B"));
    let _ = std::fs::remove_file(&tmp);
}

#[test]
fn parse_error_exit_code_1() {
    cmd()
        .write_stdin("flowchart TD\nA -->\n")
        .assert()
        .failure()
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains("error:"))
        .stderr(predicate::str::contains("line 2"));
}

#[test]
fn unknown_format_exit_code_2() {
    cmd()
        .write_stdin("@startuml\nA -> B\n@enduml\n")
        .assert()
        .failure()
        .stderr(predicate::str::contains("unrecognized diagram format"));
}

#[test]
fn ascii_flag() {
    cmd()
        .write_stdin(FLOW)
        .arg("--ascii")
        .assert()
        .success()
        .stdout(predicate::str::contains("+-+"));
}

#[test]
fn direction_override() {
    let out = cmd()
        .write_stdin(FLOW)
        .arg("--direction")
        .arg("LR")
        .output()
        .unwrap();
    let s = String::from_utf8_lossy(&out.stdout);
    // LR: boxes side by side on one row (edge anchors puncture the box
    // sides, so assert on the box tops sharing a row instead).
    assert!(s.contains("┌─┐  ┌─┐"), "expected LR layout:\n{s}");
}

#[test]
fn direction_on_sequence_warns() {
    cmd()
        .write_stdin("sequenceDiagram\nA->>B: hi\n")
        .arg("--direction")
        .arg("LR")
        .assert()
        .success()
        .stderr(predicate::str::contains("direction"));
}

#[test]
fn wrap_flag() {
    let out = cmd()
        .write_stdin("flowchart TD\nA[some rather long label here] --> B\n")
        .arg("--wrap")
        .arg("10")
        .output()
        .unwrap();
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("some"), "wrap should keep words:\n{s}");
    assert!(
        s.lines().any(|l| l.contains("rather")),
        "expected wrapped lines:\n{s}"
    );
}

#[test]
fn lenient_downgrades_errors() {
    cmd()
        .write_stdin("flowchart TD\nA ?? garbage\nA --> B\n")
        .arg("--lenient")
        .assert()
        .success()
        .stderr(predicate::str::contains("warning:"));
}

#[test]
fn version_and_help() {
    cmd()
        .arg("--version")
        .assert()
        .success()
        .stdout(predicate::str::contains("diagram-ascii"));
    cmd().arg("--help").assert().success().stdout(predicate::str::contains("Usage:"));
}

#[test]
fn output_flag_writes_file() {
    let tmp = std::env::temp_dir().join("diagram-ascii-test-out.txt");
    let _ = std::fs::remove_file(&tmp);
    cmd()
        .write_stdin(FLOW)
        .arg("--output")
        .arg(&tmp)
        .assert()
        .success()
        .stdout(predicate::str::is_empty());
    let s = std::fs::read_to_string(&tmp).unwrap();
    assert!(s.contains('A'));
    let _ = std::fs::remove_file(&tmp);
}
