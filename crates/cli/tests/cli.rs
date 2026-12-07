//! Runs the built `chunkray` binary.

use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_chunkray"))
        .args(args)
        .output()
        .expect("run chunkray")
}

fn assert_fails_silently(args: &[&str]) {
    let out = run(args);
    assert_eq!(out.status.code(), Some(1), "args {args:?}");
    assert!(out.stdout.is_empty(), "args {args:?}");
    assert!(!out.stderr.is_empty(), "args {args:?}");
}

#[test]
fn info_demo() {
    let out = run(&["info", "synthetic:demo"]);
    assert_eq!(out.status.code(), Some(0));
    let expected = "\
world  synthetic:demo
overworld  16 chunks  x -2..=1  z -2..=1  y -64..320
nether  4 chunks  x 0..=1  z 0..=1  y 0..128
end  1 chunk  x 0..=0  z 0..=0  y 0..256
total  21 chunks
";
    assert_eq!(String::from_utf8(out.stdout).unwrap(), expected);
}

#[test]
fn help_exits_zero() {
    for arg in ["help", "--help", "-h"] {
        let out = run(&[arg]);
        assert_eq!(out.status.code(), Some(0), "arg {arg}");
        assert_eq!(
            String::from_utf8(out.stdout).unwrap(),
            "usage: chunkray info <world>\n  <world>  synthetic:demo\n"
        );
    }
}

#[test]
fn bad_invocations_exit_one() {
    assert_fails_silently(&[]);
    assert_fails_silently(&["info"]);
    assert_fails_silently(&["info", "nope"]);
    assert_fails_silently(&["frobnicate"]);
    assert_fails_silently(&["info", "synthetic:demo", "extra"]);
}

#[test]
fn folder_without_level_dat_is_rejected() {
    let dir = std::env::temp_dir().join(format!("chunkray-cli-empty-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let spec = dir.to_str().unwrap().to_string();
    let out = run(&["info", &spec]);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(
        err.contains(&format!(
            "'{spec}' is not a world folder (no level.dat and db/)"
        )),
        "stderr: {err}"
    );
}

#[test]
fn info_bedrock_world() {
    let Some(data) = std::env::var_os("CHUNKRAY_DATA") else {
        eprintln!("CHUNKRAY_DATA is not set; skipping");
        return;
    };
    let world = std::path::Path::new(&data).join("test-blocks");
    let out = run(&["info", world.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0));
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.lines().any(|l| l.starts_with("total  ")), "{text}");
}
