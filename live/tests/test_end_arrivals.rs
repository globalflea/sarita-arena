// Copyright (c) 2026 the Sarita project authors

//! What a live run hears while it is being stopped: the output of a service under test as it stops
//! (here a line it prints on SIGTERM, after the run's end) is recorded as a `UUT_LOG` frame at the end time, after
//! the run's own frames. Nothing here depends on timing: the line can only be printed once Arena stops the service.

mod common;

use sarita_arena_live::ReservedPorts;

use common::{environment, failures, millis, plan, run, temp_dir, write};

#[test]
fn a_line_a_service_prints_while_it_is_stopped_is_recorded_at_the_end_time() {
    let dir = temp_dir("end-arrivals");
    let plan = plan(
        &dir,
        r#"scenario "S" { topology { node Svc: "uut"; } rule Go { at 50ms then expect that 1 == 1; } }"#,
    );
    let script = write(
        &dir,
        "svc.sh",
        "trap 'echo stopping; exit 0' TERM\necho started\nwhile true; do sleep 0.05; done\n",
    );
    let env = environment(
        &dir,
        &format!(
            r#"environment "e" {{
    uut Svc {{ protocol: "http"; url: "http://127.0.0.1:1"; start: "/bin/sh {}"; logs: capture; }}
}}"#,
            script.display()
        ),
    );
    let outcome = run(&plan, &env, millis(300), &ReservedPorts::default());
    assert!(outcome.report.is_success, "{:?}", failures(&outcome));
    let last = outcome.frames.last().expect("frames");
    assert_eq!(
        (last.event_type.as_str(), last.payload.as_str()),
        ("UUT_LOG", "stopping"),
        "{:?}",
        outcome.frames
    );
    assert_eq!(last.timestamp, outcome.report.end_time);
    let sequences: Vec<u64> = outcome.frames.iter().map(|f| f.sequence_id).collect();
    let expected: Vec<u64> = (1..=sequences.len() as u64).collect();
    assert_eq!(sequences, expected);
}
