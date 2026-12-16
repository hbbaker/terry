//! Where terry keeps its files, and path helpers that match what the Python gate did.

use std::env;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

/// The checkout this binary was built from. `lint/`, the fallback ESLint, lives there.
pub fn checkout_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The home folder. On Windows it is `USERPROFILE`, where Claude Code keeps `.claude`, and `HOME`
/// only when that is not set: Git Bash sets a `HOME` of its own, which may differ.
pub fn home_dir() -> PathBuf {
    let names: &[&str] = if cfg!(windows) {
        &["USERPROFILE", "HOME"]
    } else {
        &["HOME"]
    };
    names
        .iter()
        .find_map(|name| env::var_os(name).filter(|value| !value.is_empty()))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

pub fn claude_dir() -> PathBuf {
    home_dir().join(".claude")
}

/// Saved patches, call manifests, approvals and lint-fix marks.
pub fn diffs_dir() -> PathBuf {
    claude_dir().join("diffs")
}

pub fn claude_settings_path() -> PathBuf {
    claude_dir().join("settings.json")
}

pub fn claude_settings_local_path() -> PathBuf {
    claude_dir().join("settings.local.json")
}

/// terry's own config: `$XDG_CONFIG_HOME/terry/config.json`, else `~/.config/terry/config.json`.
pub fn config_path() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".config"))
        .join("terry")
        .join("config.json")
}

/// `arg` as a shell command names it from `base`: `~` expanded, then resolved.
pub fn resolve_arg(base: &Path, arg: &str) -> PathBuf {
    let expanded = if arg == "~" {
        home_dir()
    } else if let Some(rest) = arg.strip_prefix("~/") {
        home_dir().join(rest)
    } else {
        PathBuf::from(arg)
    };
    resolve(&base.join(expanded))
}

/// `path` made absolute with `.` and `..` folded, and links resolved in the part that exists,
/// as Python's non-strict `Path.resolve()` does. The part that does not exist is kept.
pub fn resolve(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        env::current_dir().unwrap_or_default().join(path)
    };
    let folded = fold_dots(&absolute);
    let mut existing = folded.clone();
    let mut missing = Vec::new();
    loop {
        if let Ok(real) = existing.canonicalize() {
            return missing
                .iter()
                .rev()
                .fold(real, |path, part| path.join(part));
        }
        match (existing.file_name(), existing.parent()) {
            (Some(name), Some(parent)) => {
                missing.push(name.to_os_string());
                existing = parent.to_path_buf();
            }
            _ => return folded,
        }
    }
}

fn fold_dots(path: &Path) -> PathBuf {
    let mut folded = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                folded.pop();
            }
            other => folded.push(other),
        }
    }
    folded
}

/// True when `path` is `dir` or inside it. Both should be resolved.
pub fn is_within(path: &Path, dir: &Path) -> bool {
    path.starts_with(dir)
}

/// The first executable file named `name` in a `PATH` folder. On Windows, a `name` with no
/// extension also matches `name` with each extension in `PATHEXT`, as `git` matches `git.exe`.
pub fn find_on_path(name: &str) -> Option<PathBuf> {
    let search = env::var_os("PATH")?;
    let names = executable_names(name);
    env::split_paths(&search)
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .find(|candidate| is_executable(candidate))
}

/// The file names a shell runs for the command `name`.
#[cfg(unix)]
fn executable_names(name: &str) -> Vec<String> {
    vec![name.to_owned()]
}

#[cfg(windows)]
fn executable_names(name: &str) -> Vec<String> {
    if Path::new(name).extension().is_some() {
        return vec![name.to_owned()];
    }
    windows_extensions()
        .iter()
        .map(|extension| format!("{name}{extension}"))
        .collect()
}

/// The extensions Windows runs a file by, from `PATHEXT`, in lower case: `.exe`, `.cmd` and so on.
#[cfg(windows)]
fn windows_extensions() -> Vec<String> {
    env::var("PATHEXT")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".to_owned())
        .split(';')
        .filter(|extension| !extension.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

#[cfg(unix)]
pub fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

/// Windows has no execute bit: a file runs when its extension is in `PATHEXT`.
#[cfg(windows)]
pub fn is_executable(path: &Path) -> bool {
    let runs = path.extension().is_some_and(|extension| {
        let extension = format!(".{}", extension.to_string_lossy().to_ascii_lowercase());
        windows_extensions().contains(&extension)
    });
    runs && fs::metadata(path).is_ok_and(|meta| meta.is_file())
}

/// Deletes the files in `dir` with this extension that were last changed before `max_age`
/// ago. Errors are ignored: pruning is housekeeping, never a reason to fail a review.
pub fn remove_older_than(dir: &Path, extension: &str, max_age: Duration) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let path = entry.path();
        let is_stale = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .is_ok_and(|changed| now.duration_since(changed).unwrap_or_default() > max_age);
        if path.extension().is_some_and(|ext| ext == extension) && is_stale {
            let _ = fs::remove_file(path);
        }
    }
}
