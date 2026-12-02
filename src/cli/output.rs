//! Output-path safety: before anything is written, check that no output is
//! one of the inputs and that no two outputs are the same file.
//!
//! Paths are compared after resolving every symbolic link (dangling ones
//! included) and `..` component, existing files also by device and inode (so
//! hard links count as the same file), and, in a directory on a
//! case-insensitive file system, without regard to case.

use std::ffi::OsString;
use std::io;
use std::path::{Component, Path, PathBuf};

use super::error::CliError;

/// Device and inode of an existing file (Unix); other platforms compare
/// resolved paths only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct FileIdentity(u64, u64);

#[cfg(unix)]
fn identity_of(meta: &std::fs::Metadata) -> Option<FileIdentity> {
    use std::os::unix::fs::MetadataExt as _;
    Some(FileIdentity(meta.dev(), meta.ino()))
}

#[cfg(not(unix))]
fn identity_of(_meta: &std::fs::Metadata) -> Option<FileIdentity> {
    None
}

/// The identity of the file stdin reads from, when it is a regular file
/// (`mathema convert -o a.tex < a.tex`).
#[cfg(unix)]
pub(super) fn stdin_identity() -> Option<FileIdentity> {
    use std::os::fd::AsFd as _;
    let fd = io::stdin().as_fd().try_clone_to_owned().ok()?;
    let meta = std::fs::File::from(fd).metadata().ok()?;
    meta.is_file().then(|| identity_of(&meta)).flatten()
}

#[cfg(not(unix))]
pub(super) fn stdin_identity() -> Option<FileIdentity> {
    None
}

/// Resolve `path` to an absolute path with every symbolic link followed,
/// including a dangling last one, and `.`/`..` applied to the resolved
/// prefix. Unlike `canonicalize`, the path need not exist.
pub(super) fn resolve_path(path: &Path) -> io::Result<PathBuf> {
    let mut links = 0;
    resolve_into(PathBuf::new(), &std::path::absolute(path)?, &mut links)
}

fn resolve_into(mut out: PathBuf, path: &Path, links: &mut u32) -> io::Result<PathBuf> {
    for component in path.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => out.push(component.as_os_str()),
            Component::CurDir => {},
            Component::ParentDir => {
                out.pop();
            },
            Component::Normal(name) => {
                out.push(name);
                let is_link =
                    std::fs::symlink_metadata(&out).is_ok_and(|meta| meta.file_type().is_symlink());
                if is_link {
                    *links += 1;
                    if *links > 40 {
                        return Err(io::Error::other(format!(
                            "{}: too many levels of symbolic links",
                            out.display()
                        )));
                    }
                    let target = std::fs::read_link(&out)?;
                    out.pop();
                    out = resolve_into(out, &target, links)?;
                }
            },
        }
    }
    Ok(out)
}

/// One file the run reads or writes, in comparable form.
struct Place {
    /// The resolved path, case-folded when its directory ignores case.
    key: PathBuf,
    identity: Option<FileIdentity>,
}

impl Place {
    fn of(path: &Path) -> Result<(Self, Option<std::fs::Metadata>), CliError> {
        let resolved =
            resolve_path(path).map_err(|e| CliError::Io(format!("{}: {e}", path.display())))?;
        let meta = std::fs::metadata(&resolved).ok();
        let folds_case = resolved.parent().is_some_and(ignores_case);
        let key = if folds_case {
            PathBuf::from(resolved.to_string_lossy().to_lowercase())
        } else {
            resolved
        };
        let identity = meta.as_ref().and_then(identity_of);
        Ok((Self { key, identity }, meta))
    }

    fn is(&self, other: &Place) -> bool {
        self.key == other.key || (self.identity.is_some() && self.identity == other.identity)
    }
}

/// Whether names in `dir` (or, if it does not exist yet, in its nearest
/// existing ancestor) are compared without regard to case: probe an existing
/// name with its case swapped.
fn ignores_case(dir: &Path) -> bool {
    let mut probe = Some(dir);
    while let Some(path) = probe {
        if let Ok(meta) = std::fs::metadata(path)
            && let Some(name) = path.file_name()
            && let Some(swapped) = swap_case(name)
        {
            return match std::fs::metadata(path.with_file_name(swapped)) {
                Ok(other) => match (identity_of(&meta), identity_of(&other)) {
                    (Some(a), Some(b)) => a == b,
                    _ => true,
                },
                Err(_) => false,
            };
        }
        probe = path.parent();
    }
    cfg!(any(target_os = "macos", windows))
}

fn swap_case(name: &std::ffi::OsStr) -> Option<OsString> {
    let name = name.to_str()?;
    let swapped: String = name
        .chars()
        .map(|ch| {
            if ch.is_lowercase() {
                ch.to_uppercase().next().unwrap_or(ch)
            } else {
                ch.to_lowercase().next().unwrap_or(ch)
            }
        })
        .collect();
    (swapped != name).then(|| swapped.into())
}

/// Where the inputs of a run come from: files, and the file stdin reads
/// from when it is one.
pub(super) struct Sources<'a> {
    pub(super) files: Vec<&'a Path>,
    pub(super) stdin: Option<FileIdentity>,
}

/// Check every planned output before anything is written: none is a
/// directory or lies under a file, none is an input (the same path, a link
/// to it, or a hard link), and no two are the same file.
pub(super) fn check_outputs(
    sources: &Sources<'_>,
    owners: &[&Path],
    targets: &[PathBuf],
) -> Result<(), CliError> {
    let inputs = sources
        .files
        .iter()
        .map(|path| Place::of(path).map(|(place, _)| (place, *path)))
        .collect::<Result<Vec<_>, _>>()?;
    let mut planned: Vec<(Place, &Path)> = Vec::with_capacity(targets.len());
    for (index, target) in targets.iter().enumerate() {
        let owner = owners.get(index).copied();
        let (place, meta) = Place::of(target)?;
        if meta.as_ref().is_some_and(std::fs::Metadata::is_dir) {
            return Err(CliError::OutputConflict(format!(
                "the output {} is a directory",
                target.display()
            )));
        }
        if let Some(blocker) = file_in_the_way(&place.key) {
            return Err(CliError::OutputConflict(format!(
                "cannot write {}: {} is not a directory",
                target.display(),
                blocker.display()
            )));
        }
        if let Some((input_place, input)) = inputs.iter().find(|(input, _)| input.is(&place)) {
            let own_input = match owner {
                Some(owner) => Place::of(owner)?.0.is(input_place),
                None => true,
            };
            return Err(CliError::OutputConflict(if own_input {
                format!("refusing to overwrite the input {}", input.display())
            } else {
                format!(
                    "the output of {} would overwrite the input {}",
                    owner.map_or_else(String::new, |o| o.display().to_string()),
                    input.display()
                )
            }));
        }
        if let (Some(stdin), Some(identity)) = (sources.stdin, place.identity)
            && stdin == identity
        {
            return Err(CliError::OutputConflict(format!(
                "refusing to overwrite {}, which stdin reads from",
                target.display()
            )));
        }
        if let Some((_, first)) = planned.iter().find(|(other, _)| other.is(&place)) {
            return Err(CliError::OutputConflict(format!(
                "{} and {} would both be written to {}",
                first.display(),
                owner.map_or_else(|| target.display().to_string(), |o| o.display().to_string()),
                target.display()
            )));
        }
        planned.push((place, owner.unwrap_or(target)));
    }
    Ok(())
}

/// The nearest existing ancestor of `path` when it is not a directory.
fn file_in_the_way(path: &Path) -> Option<PathBuf> {
    let mut ancestor = path.parent();
    while let Some(dir) = ancestor {
        match std::fs::metadata(dir) {
            Ok(meta) if meta.is_dir() => return None,
            Ok(_) => return Some(dir.to_owned()),
            Err(_) => ancestor = dir.parent(),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_applies_dot_dot_to_missing_directories() {
        let dir = tempfile::tempdir().unwrap();
        let resolved = resolve_path(&dir.path().join("new/../a.tex")).unwrap();
        assert_eq!(resolved, resolve_path(&dir.path().join("a.tex")).unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn resolve_follows_dangling_links() {
        let dir = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink("b.mml", dir.path().join("a.mml")).unwrap();
        assert_eq!(
            resolve_path(&dir.path().join("a.mml")).unwrap(),
            resolve_path(&dir.path().join("b.mml")).unwrap()
        );
    }

    #[test]
    fn swap_case_needs_a_letter() {
        assert_eq!(swap_case("aB".as_ref()), Some("Ab".into()));
        assert_eq!(swap_case("1-2".as_ref()), None);
    }
}
