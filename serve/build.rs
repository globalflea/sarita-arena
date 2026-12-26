// Copyright (c) 2026 the Sarita project authors

//! Embeds the web interface: when `../web/dist/index.html` exists (built by `npm run build` in `web/`), every file of
//! `web/dist` becomes an entry of a generated `include_bytes!` table; otherwise the table holds one placeholder page
//! (`src/ui_placeholder.html`) saying the interface was not built and how to build it. This script never runs npm:
//! building the runner never needs Node.
//!
//! Rebuilds: with a built interface, when anything under `web/dist` changes (a fresh `npm run build` rewrites it);
//! without one, when anything under `web/` changes (so a first build is picked up; a missing path would make Cargo
//! run this script on every build).

use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

fn main() -> Result<(), Box<dyn Error>> {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR")?);
    let web = manifest.join("../web");
    let dist = web.join("dist");
    println!("cargo:rerun-if-changed=build.rs");
    let mut files = Vec::new();
    let built = dist.join("index.html").is_file();
    if built {
        println!("cargo:rerun-if-changed={}", dist.display());
        collect(&dist, &dist, &mut files)?;
        files.sort();
    } else {
        if web.is_dir() {
            println!("cargo:rerun-if-changed={}", web.display());
        }
        files.push((
            "index.html".to_owned(),
            manifest.join("src/ui_placeholder.html"),
        ));
    }
    let mut code = String::new();
    writeln!(
        code,
        "/// Whether the table holds the built interface (`web/dist`) rather than the placeholder page."
    )?;
    writeln!(code, "pub(crate) const BUILT: bool = {built};")?;
    writeln!(
        code,
        "/// The embedded files: path below `/` (with `/` separators), contents."
    )?;
    writeln!(code, "pub(crate) static FILES: &[(&str, &[u8])] = &[")?;
    for (name, path) in &files {
        let absolute = fs::canonicalize(path)?;
        let absolute = absolute.to_str().ok_or("a path of web/dist is not UTF-8")?;
        writeln!(code, "    ({name:?}, include_bytes!({absolute:?})),")?;
    }
    writeln!(code, "];")?;
    let out = PathBuf::from(std::env::var("OUT_DIR")?).join("ui_files.rs");
    fs::write(out, code)?;
    Ok(())
}

/// Every file below `dir`, as (path relative to `base` with `/` separators, path); symlinks are not followed.
fn collect(
    base: &Path,
    dir: &Path,
    files: &mut Vec<(String, PathBuf)>,
) -> Result<(), Box<dyn Error>> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        if kind.is_dir() {
            collect(base, &path, files)?;
        } else if kind.is_file() {
            let relative = path.strip_prefix(base)?;
            let parts: Vec<&str> = relative
                .components()
                .map(|part| {
                    part.as_os_str()
                        .to_str()
                        .ok_or("a file name in web/dist is not UTF-8")
                })
                .collect::<Result<_, _>>()?;
            files.push((parts.join("/"), path));
        }
    }
    Ok(())
}
