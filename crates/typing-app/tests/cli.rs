use std::process::Command;
fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_typing"))
        .args(args)
        .output()
        .unwrap()
}
#[test]
fn help_and_headless_exact_metrics() {
    let help = run(&["--help"]);
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("replay"));
    let out = run(&[
        "--no-final-space",
        "scenario",
        "--text",
        "cat",
        "--interval-us",
        "1000000",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["metrics"]["correct"], 3);
    assert_eq!(value["metrics"]["attempts"], 3);
    assert_eq!(value["metrics"]["elapsed_us"], 2000000);
    assert_eq!(value["metrics"]["wpm"], 18.0);
}
#[test]
fn replay_roundtrip_and_timed_tick() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("replay.json");
    let p = p.to_str().unwrap();
    let out = run(&["--record", p, "scenario", "--text", "hello world"]);
    assert!(out.status.success());
    let replay = run(&["replay", p]);
    assert!(replay.status.success());
    let a: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let b: serde_json::Value = serde_json::from_slice(&replay.stdout).unwrap();
    assert_eq!(a, b);
    let timed = run(&[
        "scenario",
        "--text",
        "hello world",
        "--input",
        "h",
        "--timed",
        "1",
    ]);
    assert!(timed.status.success());
    let v: serde_json::Value = serde_json::from_slice(&timed.stdout).unwrap();
    assert_eq!(v["metrics"]["elapsed_us"], 1000000);
    assert!(v["completed"].as_bool().unwrap());
}
#[test]
fn offline_doctor_and_export_import() {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("profiles");
    let dir = data.to_str().unwrap();
    let out = run(&["--data-dir", dir, "doctor"]);
    assert!(out.status.success());
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["offline"], true);
    let p = d.path().join("export.json");
    let p = p.to_str().unwrap();
    assert!(run(&["--data-dir", dir, "export", p]).status.success());
    assert!(run(&["--data-dir", dir, "import", p]).status.success());
}

#[test]
fn late_scenario_input_is_ignored_without_non_monotonic_tick() {
    let out = run(&[
        "scenario",
        "--text",
        "hello world test",
        "--interval-us",
        "500000",
        "--timed",
        "1",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["metrics"]["attempts"], 2);
    assert_eq!(v["metrics"]["elapsed_us"], 1000000);
}
