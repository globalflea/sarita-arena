# Copyright (c) 2026 the Sarita project authors
# Sourced by Tools/ci.sh and tests/expected/*.sh, which run in the workspace folder. A copy of the workspace may lack
# parts of it (the published copy has no User Guide, for one). The rule, also in tests/common/needs.rs for the Rust tests:
# what needs a part that is not there (its file or folder does not exist) is skipped by name, and with ARENA_CI_STRICT=1
# it fails instead. No variable can ask for a skip.

# missing_part PART…: prints the first of the parts that is not in this copy; exit code 1 when all are there.
missing_part() {
  local part
  for part in "$@"; do
    [ -e "$part" ] || { echo "$part"; return 0; }
  done
  return 1
}
