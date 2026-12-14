use anyhow::Result;
use std::path::{Path, PathBuf};

pub const DEFAULT_MANIFEST_NAME: &str = "move-manifest.toml";
pub const LEGACY_MANIFEST_NAME: &str = "manifest.toml";

/// Returns Move's default data directory (`~/.move`), creating a consistent
/// cross-platform home on macOS, Linux, and Windows.
pub fn default_move_dir() -> PathBuf {
    dirs::home_dir()
        .map(|h| h.join(".move"))
        .unwrap_or_else(|| PathBuf::from(".move"))
}

/// Default manifest file path: `~/.move/move-manifest.toml`.
pub fn default_manifest_path() -> PathBuf {
    default_move_dir().join(DEFAULT_MANIFEST_NAME)
}

/// Default restore state file path: `~/.move/state.json`.
pub fn default_state_path() -> PathBuf {
    default_move_dir().join("state.json")
}

/// Resolves an output path for `move scan`:
/// - `None` -> `~/.move/move-manifest.toml`
/// - Existing directory or path ending with `/` / `\` -> `<dir>/move-manifest.toml`
/// - File path -> exact file path (converted to absolute if relative)
pub fn resolve_output_manifest_path(input: Option<&Path>) -> Result<PathBuf> {
    let path = match input {
        None => default_manifest_path(),
        Some(p) => {
            let raw = p.to_string_lossy();
            let ends_with_sep = raw.ends_with('/') || raw.ends_with('\\');
            if p.is_dir() || ends_with_sep {
                p.join(DEFAULT_MANIFEST_NAME)
            } else {
                p.to_path_buf()
            }
        }
    };
    absolutize(&path)
}

/// Resolves an input path for `move plan` / `move restore` / `move review` / `move resolve`:
/// - `None` -> `~/.move/move-manifest.toml`
/// - Directory -> checks `<dir>/move-manifest.toml` then `<dir>/manifest.toml`
/// - File path -> exact file path
pub fn resolve_input_manifest_path(input: Option<&Path>) -> Result<PathBuf> {
    let path = match input {
        None => default_manifest_path(),
        Some(p) if p.is_dir() => {
            let primary = p.join(DEFAULT_MANIFEST_NAME);
            if primary.exists() {
                primary
            } else {
                let fallback = p.join(LEGACY_MANIFEST_NAME);
                if fallback.exists() {
                    fallback
                } else {
                    primary
                }
            }
        }
        Some(p) => p.to_path_buf(),
    };
    absolutize(&path)
}

fn absolutize(path: &Path) -> Result<PathBuf> {
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        Ok(std::env::current_dir()?.join(path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_manifest_lives_in_dot_move() {
        let p = default_manifest_path();
        assert!(p.ends_with(Path::new(".move").join(DEFAULT_MANIFEST_NAME)));
    }

    #[test]
    fn resolves_directory_output_to_manifest_inside_dir() {
        let tmp = std::env::temp_dir();
        let resolved = resolve_output_manifest_path(Some(&tmp)).unwrap();
        assert_eq!(resolved, tmp.join(DEFAULT_MANIFEST_NAME));
    }
}
