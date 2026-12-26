// Copyright (c) 2026 the Sarita project authors

//! Module source: a `.ts`/`.mts`/`.tsx` file bundled with esbuild (the SDK left external), any other file as it
//! is (Swift `ScriptBundler`).

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::error::ScriptError;

/// The module source of `file`.
///
/// # Errors
/// The file cannot be read, no esbuild is found for a TypeScript file, or esbuild fails (its messages included).
pub fn module_source(file: &Path) -> Result<String, ScriptError> {
    let extension = file.extension().and_then(|e| e.to_str()).unwrap_or("");
    if !["ts", "mts", "tsx"].contains(&extension) {
        return std::fs::read_to_string(file).map_err(|error| ScriptError::Load {
            file: file.display().to_string(),
            why: error.to_string(),
        });
    }
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let Some(esbuild) = esbuild_near(file) else {
        return Err(ScriptError::Bundling(format!(
            "{name}: TypeScript needs esbuild (node_modules/.bin/esbuild near the file or the project, or on the PATH: npm install -g esbuild), or give the built .js file"
        )));
    };
    let mut child = Command::new(&esbuild)
        .arg(file)
        .args([
            "--bundle",
            "--format=esm",
            "--platform=neutral",
            "--target=es2020",
            "--external:@sarita-arena/sdk",
            "--log-level=error",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| {
            ScriptError::Bundling(format!("cannot run {}: {error}", esbuild.display()))
        })?;
    // Both pipes are read at once (stderr on a scoped thread): reading one to the end while the child blocks
    // on the other, full, would wait forever.
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    let (source, messages) = std::thread::scope(|scope| {
        let errors = scope.spawn(move || read_all(stderr));
        let source = read_all(stdout);
        (source, errors.join().unwrap_or_default())
    });
    let status = child.wait().map_err(|error| {
        ScriptError::Bundling(format!("cannot wait for {}: {error}", esbuild.display()))
    })?;
    if !status.success() {
        return Err(ScriptError::Bundling(format!(
            "esbuild failed on {name}:\n{}",
            String::from_utf8_lossy(&messages)
        )));
    }
    Ok(String::from_utf8_lossy(&source).into_owned())
}

fn read_all(pipe: Option<impl Read>) -> Vec<u8> {
    let mut bytes = Vec::new();
    if let Some(mut pipe) = pipe {
        // A read error ends the output; esbuild's exit status says whether it succeeded.
        let _ = pipe.read_to_end(&mut bytes);
    }
    bytes
}

/// `node_modules/.bin/esbuild` in the file's folder or above, then in the current directory or above (the
/// project Arena runs in), else `esbuild` on the `PATH`.
pub fn esbuild_near(file: &Path) -> Option<PathBuf> {
    let folder = std::path::absolute(file)
        .ok()
        .and_then(|f| f.parent().map(Path::to_path_buf));
    let starts = [folder, std::env::current_dir().ok()];
    for start in starts.into_iter().flatten() {
        for directory in start.ancestors() {
            let candidate = directory.join("node_modules/.bin/esbuild");
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|folder| folder.join("esbuild"))
        .find(|candidate| is_executable(candidate))
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}
