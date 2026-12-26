// Copyright (c) 2026 the Sarita project authors

//! `Date` in a module: callable without `new`, virtual time, UTC whatever the host's zone (Swift
//! `ScriptRobustnessTests.virtualUTCDate`).

mod common;

use common::{fixed, module};
use sarita_arena_js::ScriptModule;
use serde_json::Value;

const PROBE: &str = r#"
import { defineMock } from "@sarita-arena/sdk";
class Stamp extends Date {}
export default defineMock({ functions: { Probe: () => {
  const d = new Date(2026, 0, 1, 9, 30);
  const set = new Date(0); set.setHours(5); set.setDate(2);
  return {
    call: Date(), callType: typeof Date(), now: Date.now(), fresh: new Date().getTime(),
    components: d.getTime(), hours: d.getHours(), day: d.getDay(), offset: d.getTimezoneOffset(),
    text: d.toString(), dateText: d.toDateString(), timeText: d.toTimeString(), locale: d.toLocaleString(),
    iso: d.toISOString(), utc: Date.UTC(2026, 0, 1, 9, 30),
    isoLocal: new Date("2026-01-01T09:30").getTime(), isoSpace: Date.parse("2026-01-01 09:30"),
    isoDay: Date.parse("2026-01-01"), zoned: Date.parse("2026-01-01T09:30:00+08:00"),
    other: Date.parse("Jan 1 2026 09:30:00"), otherGMT: Date.parse("Jan 1 2026 09:30:00 GMT"),
    otherDay: Date.parse("Jan 1 2026"), slashes: Date.parse("2026/01/01 09:30"),
    set: set.getTime(), instance: d instanceof Date, sub: new Stamp(7) instanceof Date && new Stamp(7).getTime() === 7,
    copy: new Date(d).getTime(), name: Date.name, length: Date.length, template: `${new Date(0)}`,
    invalid: String(new Date(NaN)), year: new Date(99, 0).getFullYear(), random: Math.random(),
  };
} } });
"#;

#[test]
fn dates_are_virtual_time_in_utc() {
    let mut m = ScriptModule::load(&module(PROBE)).expect("load");
    let text = m
        .call_function("Probe", "[]", 1_000.0, fixed(0.5))
        .expect("call");
    let v: Value = serde_json::from_str(&text).expect("json");
    let at0930: i64 = 1_767_259_800_000;
    let int = |key: &str| v[key].as_i64().unwrap_or(i64::MIN);
    let string = |key: &str| v[key].as_str().unwrap_or("").to_owned();
    assert_eq!(string("call"), "Thu Jan 01 1970 00:00:01 GMT+0000");
    assert_eq!(string("callType"), "string");
    assert_eq!((int("now"), int("fresh")), (1_000, 1_000));
    assert_eq!((int("components"), int("utc")), (at0930, at0930));
    assert_eq!((int("hours"), int("day"), int("offset")), (9, 4, 0));
    assert_eq!(string("text"), "Thu Jan 01 2026 09:30:00 GMT+0000");
    assert_eq!(string("dateText"), "Thu Jan 01 2026");
    assert_eq!(string("timeText"), "09:30:00 GMT+0000");
    assert_eq!(string("locale"), "01/01/2026, 09:30:00 AM");
    assert_eq!(string("iso"), "2026-01-01T09:30:00.000Z");
    assert_eq!((int("isoLocal"), int("isoSpace")), (at0930, at0930));
    assert_eq!(int("isoDay"), 1_767_225_600_000);
    assert_eq!(int("zoned"), at0930 - 8 * 3_600_000);
    assert_eq!((int("other"), int("otherGMT")), (at0930, at0930));
    assert_eq!(int("otherDay"), 1_767_225_600_000);
    assert_eq!(int("slashes"), at0930);
    assert_eq!(int("set"), 104_400_000);
    assert_eq!(
        (v["instance"].as_bool(), v["sub"].as_bool()),
        (Some(true), Some(true))
    );
    assert_eq!(int("copy"), at0930);
    assert_eq!((string("name"), int("length")), ("Date".to_owned(), 7));
    assert_eq!(string("template"), "Thu Jan 01 1970 00:00:00 GMT+0000");
    assert_eq!(string("invalid"), "Invalid Date");
    assert_eq!(int("year"), 1999);
    assert_eq!(v["random"].as_f64(), Some(0.5));
}
