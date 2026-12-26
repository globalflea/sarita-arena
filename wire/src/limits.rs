// Copyright (c) 2026 the Sarita project authors

//! The bounds on a description. A description is untrusted input; none of these limits is near what a real protocol
//! needs, and going past one is an ordinary error.

/// The largest description file, in bytes.
pub const FILE_BYTES: usize = 1024 * 1024;
/// The deepest chain of imports (the file being loaded is level 0).
pub const IMPORT_DEPTH: usize = 32;
/// The most files one description may consist of.
pub const FILES: usize = 256;
/// The most types (structs, messages and chains) in one description.
pub const TYPES: usize = 2000;
/// The most members of one struct, and fields of one chain.
pub const MEMBERS: usize = 1024;
/// The deepest nesting of brackets in an expression, and of arrays in a type.
pub const NESTING: usize = 32;
/// The deepest nesting of structs searched for a length field.
pub const STRUCT_NESTING: usize = 64;
/// The most arms in one `match`.
pub const ARMS: usize = 1024;
/// The largest fixed count: elements of an array, characters of a text, bytes.
pub const FIXED_COUNT: u64 = 1 << 24;
/// The largest fixed size of a type, in bits (512 MiB).
pub const FIXED_BITS: u64 = 1 << 32;
/// The highest slot of an extended presence map (64 bitmap bytes of 7 slots).
pub const EXTENDED_SLOTS: u32 = 448;
/// The most bits of a fixed presence bitmap.
pub const BITMAP_BITS: u32 = 256;
/// The most errors listed; the rest are counted.
pub const ERRORS: usize = 100;
