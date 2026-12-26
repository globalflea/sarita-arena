// Copyright (c) 2026 the Sarita project authors

//! One adapter that stops reading must not hold up the run's other traffic: each link has its own writer task and
//! queue, so the dispatcher never waits on a link. Here a second adapter's requests keep being answered at once
//! while the first one is stalled and then cut off.

#![cfg(feature = "adapter")]

#[path = "common/adapters.rs"]
mod adapters;
mod common;

use std::collections::BTreeMap;
use std::time::Duration;

use adapters::{program, try_run};
use common::{environment, millis, plan, temp_dir};
use serde_json::Value as Json;

/// For each probe request to `Other` (by exchange), the milliseconds from its `DELIVERED` frame (handed to the
/// transport) to the `DELIVERED` frame of its answer; `None` when it was never answered.
fn probe_delays(frames: &[sarita_arena::trace::Frame]) -> Vec<Option<u64>> {
    let mut sent: BTreeMap<i64, u64> = BTreeMap::new();
    let mut answered: BTreeMap<i64, u64> = BTreeMap::new();
    for frame in frames.iter().filter(|f| f.event_type == "DELIVERED") {
        let json: Json = serde_json::from_str(&frame.payload).unwrap();
        let micros = frame.timestamp.as_micros();
        if frame.source_node == "Other" && json["path"] == "/probe" {
            sent.insert(json["exchange"].as_i64().unwrap(), micros);
        } else if frame.source_node == "Tester" && json["from"] == "Other" {
            answered.insert(json["payload"]["exchange"].as_i64().unwrap(), micros);
        }
    }
    sent.iter()
        .map(|(exchange, at)| {
            answered
                .get(exchange)
                .map(|back| back.saturating_sub(*at) / 1_000)
        })
        .collect()
}

#[test]
fn a_stalled_adapter_does_not_delay_another_adapters_traffic() {
    let dir = temp_dir("adapter-stall");
    // The stalled link is declared not reading once the bytes in flight (the socket's and HTTP/2's buffers) and the
    // gRPC call's queue (`OUT_QUEUE` messages) are full and then `SEND_LIMIT` (5 s) passes without room. With 2 KB
    // bodies the buffers took about 2 s to fill in the Linux container (the run loop sends a few hundred a second
    // there), so the cut-off came at 6.9 s of a 7 s run, or after it. 8 KB bodies fill them in
    // about 1 s, and the run lasts 10 s: the cut-off is expected near 6 s, with 4 s to spare.
    let big = "x".repeat(8000);
    let plan = plan(
        &dir,
        &format!(
            r#"scenario "One stalls" {{
    topology {{ node Tester: "client"; node Line: "uut"; node Other: "uut"; }}
    rule Spam {{ every 1ms when 1 == 1 then emit Tester -> Line: "PUT" path "/spam" payload {{ "text": "{big}" }}; }}
    rule Probe {{ every 50ms when 1 == 1 then emit Tester -> Other: "POST" path "/probe" payload {{ "n": 1 }}; }}
}}"#
        ),
    );
    let env = environment(
        &dir,
        &format!(
            r#"environment "t" {{
    adapter Bad {{ start: "{} --mode stop-reading"; }}
    adapter Good {{ start: "{}"; }}
    uut Line {{ protocol: "Bad"; }}
    uut Other {{ protocol: "Good"; }}
}}"#,
            program("misbehaving-adapter").display(),
            program("echo-adapter").display()
        ),
    );
    let ran = try_run(&plan, &env, millis(10_000));
    let outcome = ran.outcome();
    let delays = probe_delays(&outcome.frames);
    let unanswered = delays.iter().filter(|d| d.is_none()).count();
    let worst = delays.iter().flatten().max().copied().unwrap_or(0);
    eprintln!(
        "MEASURED probes={} unanswered={unanswered} worst_delay_ms={worst}",
        delays.len()
    );
    let cut_at = outcome
        .frames
        .iter()
        .find(|f| {
            f.event_type == "LIVE_ERROR"
                && f.payload
                    .contains("adapter Bad: the adapter stopped reading")
        })
        .map(|f| f.timestamp.as_micros() / 1_000);
    let spam = outcome
        .frames
        .iter()
        .filter(|f| f.event_type == "DELIVERED" && f.source_node == "Line")
        .count();
    let errors: Vec<&str> = outcome
        .frames
        .iter()
        .filter(|f| f.event_type == "LIVE_ERROR")
        .map(|f| f.payload.as_str())
        .collect();
    eprintln!("MEASURED cut_off_at_ms={cut_at:?} spam_delivered={spam} errors={errors:?}");
    let cut_off = cut_at.is_some();
    assert!(
        cut_off,
        "the stalled adapter was cut off (LIVE_ERRORs: {errors:?}, spam delivered: {spam})"
    );
    // The last probes may still be in flight when the run ends.
    assert!(
        unanswered <= 2,
        "{unanswered} probes unanswered: {delays:?}"
    );
    assert!(worst < 500, "a probe waited {worst} ms: {delays:?}");
    assert!(ran.took < Duration::from_secs(20), "{:?}", ran.took);
    ran.left_nothing();
}
