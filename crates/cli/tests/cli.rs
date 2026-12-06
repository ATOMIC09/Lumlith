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
