//! What kalipso-cli says before it takes over the terminal.

use std::process::{Command, Stdio};

use crate::support::Sandbox;

fn run(args: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_kalipso-cli"))
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    (
        out.status.code().unwrap(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn a_missing_folder_or_a_file_gets_the_usage() {
    let sandbox = Sandbox::new("usage");
    let file = sandbox.project.join("file.txt");
    std::fs::write(&file, "x").unwrap();
    for arg in ["/no/such/folder", file.to_str().unwrap()] {
        let (code, stderr) = run(&[arg]);
        assert_eq!(code, 2, "{arg}");
        assert_eq!(stderr, "usage: kalipso-cli [directory]\n", "{arg}");
    }
}

#[test]
fn it_refuses_to_run_without_a_terminal() {
    let sandbox = Sandbox::new("no-tty");
    let (code, stderr) = run(&[sandbox.project.to_str().unwrap()]);
    assert_eq!(code, 2);
    assert_eq!(stderr, "kalipso-cli must run in a terminal\n");
}
