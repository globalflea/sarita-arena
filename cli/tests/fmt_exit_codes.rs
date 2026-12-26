// Copyright (c) 2026 the Sarita project authors

//! `fmt`'s exit codes, so that a script can tell whether `--write` wrote: 0 printed or written; 1
//! the file is not a scenario that can be formatted (a syntax error, an environment or suite file) or `--write`
//! refused it (comments), and the file is unchanged; 2 the file cannot be read or written, and it is unchanged.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn fmt(args: &[&str]) -> (i32, String) {
    let output: Output = Command::new(env!("CARGO_BIN_EXE_sarita-arena-runner"))
        .arg("fmt")
        .args(args)
        .output()
        .expect("start the tool");
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    (output.status.code().unwrap_or(-1), text)
}

fn scratch(name: &str) -> PathBuf {
    let folder =
        std::env::temp_dir().join(format!("arena-fmt-codes-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("scratch folder");
    folder
}

fn write(folder: &Path, name: &str, contents: &str) -> String {
    let path = folder.join(name);
    std::fs::write(&path, contents).expect("write");
    path.display().to_string()
}

const MESSY: &str = "scenario \"S\" {topology{node A:\"a\";}}";

#[test]
fn a_scenario_is_printed_or_written_with_exit_code_0() {
    let dir = scratch("ok");
    let file = write(&dir, "s.arena", MESSY);
    let (printed, text) = fmt(&[&file]);
    assert_eq!(printed, 0);
    assert_eq!(fmt(&[&file, "--write"]).0, 0);
    assert_eq!(
        format!("{}\n", std::fs::read_to_string(&file).unwrap()),
        text
    );
}

#[test]
fn input_that_cannot_be_formatted_in_place_is_exit_code_1_and_the_file_is_unchanged() {
    let dir = scratch("refused");
    let cases = [
        (
            "comments.arena",
            "// keep me\nscenario \"S\" { topology { node A: \"a\"; } }\n",
            "Refusing to format",
        ),
        (
            "syntax.arena",
            "scenario \"S\" { topology {",
            "Formatting Error",
        ),
        (
            "env.arena",
            "environment \"e\" { uut A { protocol: \"http\"; url: \"http://x\"; } }",
            "Formatting Error",
        ),
        ("suite.arena", "suite \"s\" { }", "Formatting Error"),
    ];
    for (name, contents, says) in cases {
        let file = write(&dir, name, contents);
        for write_flag in [None, Some("--write"), Some("-w")] {
            let mut args = vec![file.as_str()];
            args.extend(write_flag);
            let (code, text) = fmt(&args);
            // A file with comments is printed without them (exit 0); only rewriting it is refused.
            let expected = if name == "comments.arena" && write_flag.is_none() {
                0
            } else {
                1
            };
            assert_eq!(code, expected, "{name} {write_flag:?}: {text}");
            if expected == 1 {
                assert!(text.contains(says), "{name}: {text}");
            }
            assert_eq!(std::fs::read_to_string(&file).unwrap(), contents, "{name}");
        }
    }
}

#[test]
fn documentation_comments_are_written_back_and_comments_that_would_be_lost_are_named_with_their_place()
 {
    let dir = scratch("documentation");
    let kept = "/** Why. */\nscenario \"S\" { topology {\n/// The panel.\nnode A: \"a\"; } }\n";
    let file = write(&dir, "kept.arena", kept);
    assert_eq!(fmt(&[&file, "--write"]).0, 0);
    let formatted = std::fs::read_to_string(&file).unwrap();
    assert_eq!(
        formatted,
        "/// Why.\nscenario \"S\" {\n    topology {\n        /// The panel.\n        node A: \"a\";\n    }\n\n}\n"
    );
    assert_eq!(fmt(&[&file, "--write"]).0, 0);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), formatted);

    let ordinary = format!("{kept}# late\n");
    let unattached = format!("{kept}/// late\n// later\n");
    for (name, contents, says) in [
        (
            "ordinary.arena",
            ordinary,
            "it contains comments (first at ordinary.arena:5:1)",
        ),
        (
            "unattached.arena",
            unattached,
            "it contains a documentation comment that is not directly before a declaration (first at unattached.arena:5:1)",
        ),
    ] {
        let file = write(&dir, name, &contents);
        let (code, text) = fmt(&[&file, "--write"]);
        assert_eq!(code, 1, "{text}");
        assert!(text.contains(says), "{text}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), contents);
        assert_eq!(fmt(&[&file]).0, 0);
    }
}

// Unix only: file modes (to sort for the Windows test job).
#[cfg(unix)]
#[test]
fn a_file_that_cannot_be_read_or_written_is_exit_code_2_and_unchanged() {
    let dir = scratch("io");
    let missing = dir.join("none.arena").display().to_string();
    for args in [vec![missing.as_str()], vec![missing.as_str(), "--write"]] {
        let (code, text) = fmt(&args);
        assert_eq!(code, 2, "{text}");
        assert!(text.contains("File not found"), "{text}");
    }
    let binary = dir.join("binary.arena");
    std::fs::write(&binary, [0xff, 0xfe, 0x00]).unwrap();
    assert_eq!(fmt(&[&binary.display().to_string()]).0, 2);

    // A read-only file is not replaced (the write renames a new file over it, which its mode would not stop).
    let read_only = write(&dir, "read-only.arena", MESSY);
    set_mode(Path::new(&read_only), 0o444);
    let (code, text) = fmt(&[&read_only, "--write"]);
    assert_eq!(code, 2, "{text}");
    assert!(text.contains("the file is read-only"), "{text}");
    assert_eq!(std::fs::read_to_string(&read_only).unwrap(), MESSY);
    assert!(
        std::fs::metadata(&read_only)
            .unwrap()
            .permissions()
            .readonly()
    );
    set_mode(Path::new(&read_only), 0o644);

    let locked = dir.join("locked");
    std::fs::create_dir_all(&locked).unwrap();
    let file = write(&locked, "s.arena", MESSY);
    set_mode(&locked, 0o555);
    // As root (a Linux container), a read-only folder is still writable: nothing to check there.
    if std::fs::write(locked.join("probe"), "").is_ok() {
        set_mode(&locked, 0o755);
        eprintln!("skipped: a read-only folder is writable for this user");
        return;
    }
    let (code, text) = fmt(&[&file, "--write"]);
    set_mode(&locked, 0o755);
    assert_eq!(code, 2, "{text}");
    assert!(text.contains("Formatting Error"), "{text}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), MESSY);
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}
