// Copyright (c) 2026 the Sarita project authors
//
// Derived from QuickJS (quickjs-ng), the function js_default_module_normalize_name in quickjs.c (https://github.com/quickjs-ng/quickjs),
// Copyright (c) 2017-2026 Fabrice Bellard
// Copyright (c) 2017-2024 Charlie Gordon
// Copyright (c) 2023-2026 Ben Noordhuis
// Copyright (c) 2023-2026 Saúl Ibarra Corretgé
// MIT (LICENSES/quickjs.txt).
// Changed: normalize was ported from C to Rust.

//! Module names and module sources for a mock module: `@sarita-arena/sdk` is built in, the entry module's
//! (possibly bundled) source is given, and every other import is read from disk, relative to the importing file as
//! QuickJS's default normaliser resolves it (Swift's behaviour: no sandbox).

use rquickjs::loader::{ImportAttributes, Loader, Resolver};
use rquickjs::module::Declared;
use rquickjs::{Ctx, Exception, Module, Result};

use crate::sdk::{SDK_MODULE, SDK_NAME};

/// QuickJS's default module-name normaliser (`js_default_module_normalize_name`): a name that does not start
/// with `.` is used as it is; otherwise it is joined to the folder of `base`, with leading `./` and `../` taken
/// off as they walk up (stopping at a `.` or `..` component).
pub(crate) fn normalize(base: &str, name: &str) -> String {
    if !name.starts_with('.') {
        return name.to_owned();
    }
    let mut folder = match base.rfind('/') {
        Some(slash) => base.get(..slash).unwrap_or("").to_owned(),
        None => String::new(),
    };
    let mut rest = name;
    loop {
        if let Some(after) = rest.strip_prefix("./") {
            rest = after;
        } else if let Some(after) = rest.strip_prefix("../") {
            if folder.is_empty() {
                break;
            }
            let last = folder.rfind('/').map_or(0, |slash| slash.saturating_add(1));
            let component = folder.get(last..).unwrap_or("");
            if component == "." || component == ".." {
                break;
            }
            folder.truncate(last.saturating_sub(1));
            rest = after;
        } else {
            break;
        }
    }
    if folder.is_empty() {
        rest.to_owned()
    } else {
        format!("{folder}/{rest}")
    }
}

/// The resolver: QuickJS's default normalisation.
pub(crate) struct ModuleResolver;

impl Resolver for ModuleResolver {
    fn resolve<'js>(
        &mut self,
        _ctx: &Ctx<'js>,
        base: &str,
        name: &str,
        _attributes: Option<ImportAttributes<'js>>,
    ) -> Result<String> {
        Ok(normalize(base, name))
    }
}

/// The loader: the SDK, the entry module's source, or a file. A file that cannot be read fails the import with
/// an `Error` naming the module and the reason (as Swift's loader throws it).
pub(crate) struct ModuleLoader {
    pub(crate) entry: String,
    pub(crate) entry_source: String,
}

impl Loader for ModuleLoader {
    fn load<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        name: &str,
        _attributes: Option<ImportAttributes<'js>>,
    ) -> Result<Module<'js, Declared>> {
        let source = if name == SDK_NAME {
            SDK_MODULE.to_owned()
        } else if name == self.entry {
            self.entry_source.clone()
        } else {
            std::fs::read_to_string(name).map_err(|error| {
                let why = foundation_text(name, &error);
                Exception::throw_message(ctx, &format!("cannot load module {name}: {why}"))
            })?
        };
        Module::declare(ctx.clone(), name, source)
    }
}

/// The reason as Swift's `localizedDescription` gives it for the common cases (a missing file, no permission),
/// otherwise the system's text.
fn foundation_text(name: &str, error: &std::io::Error) -> String {
    let file = name.rsplit('/').next().unwrap_or(name);
    match error.kind() {
        std::io::ErrorKind::NotFound => {
            format!("The file “{file}” couldn’t be opened because there is no such file.")
        }
        std::io::ErrorKind::PermissionDenied => format!(
            "The file “{file}” couldn’t be opened because you don’t have permission to view it."
        ),
        _ => error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::normalize;

    #[test]
    fn relative_names_join_the_importing_files_folder_as_quickjs_does() {
        assert_eq!(normalize("/a/b/m.mjs", "./x.mjs"), "/a/b/x.mjs");
        assert_eq!(normalize("/a/b/m.mjs", "../x.mjs"), "/a/x.mjs");
        assert_eq!(normalize("/a/b/m.mjs", "../../../x.mjs"), "../x.mjs");
        assert_eq!(normalize("/a/b/m.mjs", "lib"), "lib");
        assert_eq!(normalize("<arena-entry>", "/abs/m.mjs"), "/abs/m.mjs");
        assert_eq!(normalize("m.mjs", "./x.mjs"), "x.mjs");
    }
}
