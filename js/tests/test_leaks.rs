// Copyright (c) 2026 the Sarita project authors

//! Every engine is freed, also when a load fails part-way (Swift leaked runtimes there until 2026-11-12). The only
//! test of this binary, so no other test makes or frees engines meanwhile.

mod common;

use common::{scratch, write};
use sarita_arena_js::{ScriptModule, live_engines};

#[test]
fn modules_that_fail_to_load_free_their_engines() {
    let dir = scratch();
    let cases = [
        write(&dir, "syntax.mjs", "export default {"),
        write(
            &dir,
            "import.mjs",
            r#"import x from "./nowhere.mjs"; export default x;"#,
        ),
        write(&dir, "throws.mjs", r#"throw new Error("at load");"#),
        write(
            &dir,
            "describe.mjs",
            r#"export default { get kind() { throw new Error("no describe"); } };"#,
        ),
        write(&dir, "spins.mjs", "for (;;) {}"),
        write(&dir, "nul.mjs", "export default \"a\u{0}b\";"),
    ];
    let before = live_engines();
    for file in &cases {
        for _ in 0..200 {
            assert!(ScriptModule::load(file).is_err(), "{}", file.display());
        }
        assert_eq!(live_engines(), before, "{}", file.display());
    }
    let good = write(
        &dir,
        "good.mjs",
        r#"import { defineMock } from "@sarita-arena/sdk"; export default defineMock({ functions: { F: () => 1 } });"#,
    );
    let module = ScriptModule::load(&good).expect("load");
    assert_eq!(module.exports().functions, ["F"]);
    assert_eq!(live_engines(), before + 1);
    drop(module);
    assert_eq!(live_engines(), before);
}
