// Copyright (c) 2026 the Sarita project authors

//! Path confinement: the one folder a server works in, and every request path resolved inside it. A request path is
//! relative, `/`-separated, without `..` (refused even when it would stay inside) and without a leading `/`; it is
//! resolved with symlinks followed and must still be inside the root. Nothing here follows a path out.

use std::io;
use std::path::{Component, Path, PathBuf};

use crate::error::{ApiError, ErrorKind};

/// The folder a server works in, canonicalised at start.
#[derive(Debug, Clone)]
pub(crate) struct Root {
    dir: PathBuf,
}

/// A request path resolved inside the root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Resolved {
    /// The canonical path on disk (symlinks followed; inside the root).
    pub(crate) real: PathBuf,
    /// The path as the interface names it: relative to the root, `/`-separated, empty for the root itself.
    pub(crate) relative: String,
}

impl Root {
    /// The root at `dir`, canonicalised.
    ///
    /// # Errors
    /// `dir` does not exist, cannot be read, or is not a folder.
    pub(crate) fn new(dir: &Path) -> io::Result<Root> {
        let dir = std::fs::canonicalize(dir)?;
        if !dir.is_dir() {
            return Err(io::Error::other("not a folder"));
        }
        Ok(Root { dir })
    }

    /// The canonical folder.
    pub(crate) fn path(&self) -> &Path {
        &self.dir
    }

    /// Resolves `requested` (as given in a request, already percent-decoded) inside the root.
    ///
    /// # Errors
    /// `bad_request` for a NUL byte; `forbidden` for an absolute path, a `..` component or a path that leads outside
    /// once symlinks are followed; `not_found` when nothing is there (a dangling symlink included).
    pub(crate) fn resolve(&self, requested: &str) -> Result<Resolved, ApiError> {
        if requested.contains('\0') {
            return Err(ApiError::new(
                ErrorKind::BadRequest,
                "a path must not contain a NUL character",
            ));
        }
        let mut parts: Vec<&str> = Vec::new();
        for component in Path::new(requested).components() {
            match component {
                Component::Normal(part) => match part.to_str() {
                    Some(part) => parts.push(part),
                    None => {
                        return Err(ApiError::new(ErrorKind::BadRequest, "a path must be UTF-8"));
                    }
                },
                Component::CurDir => {}
                Component::ParentDir => {
                    return Err(forbidden(requested, "'..' is not allowed in a path"));
                }
                Component::RootDir | Component::Prefix(_) => {
                    return Err(forbidden(
                        requested,
                        "paths are relative to the root; absolute paths are not allowed",
                    ));
                }
            }
        }
        let joined = parts
            .iter()
            .fold(self.dir.clone(), |path, part| path.join(part));
        let relative = parts.join("/");
        let real = std::fs::canonicalize(&joined).map_err(|error| match error.kind() {
            io::ErrorKind::PermissionDenied => forbidden(&relative, "permission denied"),
            _ => ApiError::new(
                ErrorKind::NotFound,
                format!("'{relative}' does not exist under the root"),
            ),
        })?;
        if !real.starts_with(&self.dir) {
            return Err(forbidden(&relative, "it leads outside the root"));
        }
        Ok(Resolved { real, relative })
    }

    /// Whether `path` (an entry found while listing a folder inside the root) is still inside the root once symlinks
    /// are followed; a dangling symlink is not.
    pub(crate) fn contains(&self, path: &Path) -> bool {
        std::fs::canonicalize(path).is_ok_and(|real| real.starts_with(&self.dir))
    }
}

fn forbidden(path: &str, why: &str) -> ApiError {
    ApiError::new(ErrorKind::Forbidden, format!("'{path}' is refused: {why}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh folder `<tmp>/arena-serve-root-<name>-<pid>` holding `root/` (with `a.txt`, `sub/b.txt`) and
    /// `outside.txt` next to it.
    fn fixture(name: &str) -> (PathBuf, Root) {
        let base =
            std::env::temp_dir().join(format!("arena-serve-root-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("root/sub")).unwrap();
        std::fs::write(base.join("root/a.txt"), "a").unwrap();
        std::fs::write(base.join("root/sub/b.txt"), "b").unwrap();
        std::fs::write(base.join("outside.txt"), "secret").unwrap();
        let root = Root::new(&base.join("root")).unwrap();
        (base, root)
    }

    fn kind(result: Result<Resolved, ApiError>) -> ErrorKind {
        result.unwrap_err().kind
    }

    #[test]
    fn relative_paths_resolve_inside() {
        let (_base, root) = fixture("relative");
        let found = root.resolve("sub/b.txt").unwrap();
        assert_eq!(found.relative, "sub/b.txt");
        assert_eq!(found.real, root.path().join("sub/b.txt"));
        assert_eq!(root.resolve("./sub//b.txt").unwrap().relative, "sub/b.txt");
    }

    #[test]
    fn the_root_itself_is_the_empty_path() {
        let (_base, root) = fixture("itself");
        for path in ["", ".", "./"] {
            let found = root.resolve(path).unwrap();
            assert_eq!(found.relative, "");
            assert_eq!(found.real, root.path());
        }
    }

    #[test]
    fn parent_components_are_refused_even_when_they_stay_inside() {
        let (_base, root) = fixture("parent");
        for path in [
            "..",
            "../outside.txt",
            "sub/../a.txt",
            "sub/../../outside.txt",
            "a/..",
        ] {
            assert_eq!(kind(root.resolve(path)), ErrorKind::Forbidden, "{path}");
        }
    }

    #[test]
    fn absolute_paths_are_refused() {
        let (base, root) = fixture("absolute");
        let inside = root.path().join("a.txt");
        for path in [
            "/etc/passwd",
            "/",
            "//a.txt",
            inside.to_str().unwrap(),
            base.join("outside.txt").to_str().unwrap(),
        ] {
            assert_eq!(kind(root.resolve(path)), ErrorKind::Forbidden, "{path}");
        }
    }

    #[test]
    fn missing_paths_are_not_found() {
        let (_base, root) = fixture("missing");
        assert_eq!(kind(root.resolve("nothing.txt")), ErrorKind::NotFound);
        assert_eq!(
            kind(root.resolve("sub/nothing/deeper")),
            ErrorKind::NotFound
        );
    }

    #[test]
    fn odd_characters_are_names_or_refusals() {
        let (_base, root) = fixture("odd");
        assert_eq!(kind(root.resolve("a.txt\0")), ErrorKind::BadRequest);
        // Backslashes and percent signs are ordinary name characters here (decoding happened before): not found.
        assert_eq!(kind(root.resolve("..\\outside.txt")), ErrorKind::NotFound);
        assert_eq!(
            kind(root.resolve("%2e%2e/outside.txt")),
            ErrorKind::NotFound
        );
        std::fs::write(root.path().join("é ü.txt"), "x").unwrap();
        assert_eq!(root.resolve("é ü.txt").unwrap().relative, "é ü.txt");
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_followed_and_must_stay_inside() {
        use std::os::unix::fs::symlink;
        let (base, root) = fixture("symlinks");
        symlink(root.path().join("sub/b.txt"), root.path().join("in.txt")).unwrap();
        symlink(base.join("outside.txt"), root.path().join("out.txt")).unwrap();
        symlink(&base, root.path().join("up")).unwrap();
        symlink(base.join("gone.txt"), root.path().join("dangling.txt")).unwrap();
        let inside = root.resolve("in.txt").unwrap();
        assert_eq!(inside.relative, "in.txt");
        assert_eq!(inside.real, root.path().join("sub/b.txt"));
        assert!(root.contains(&root.path().join("in.txt")));
        assert_eq!(kind(root.resolve("out.txt")), ErrorKind::Forbidden);
        assert_eq!(kind(root.resolve("up/outside.txt")), ErrorKind::Forbidden);
        assert_eq!(kind(root.resolve("up")), ErrorKind::Forbidden);
        assert!(!root.contains(&root.path().join("out.txt")));
        assert_eq!(kind(root.resolve("dangling.txt")), ErrorKind::NotFound);
        assert!(!root.contains(&root.path().join("dangling.txt")));
    }

    #[test]
    fn a_root_must_be_an_existing_folder() {
        let (base, _root) = fixture("bad-root");
        assert!(Root::new(&base.join("outside.txt")).is_err());
        assert!(Root::new(&base.join("nothing")).is_err());
    }
}
