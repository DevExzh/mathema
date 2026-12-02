//! Output safety: plan every output before anything is written, then stage
//! each output in a temporary file beside its destination and move them all
//! into place only when every conversion has succeeded.
//!
//! The plan refuses an output that is one of the inputs or the file stdin is
//! redirected from, two outputs that are the same file, an output that is a
//! directory, read-only, not a regular file (except the single explicit
//! output of a one-input run), too long a name, or the would-be parent
//! directory of another output. Paths are compared after resolving every
//! symbolic link (dangling ones included) and `..` component; existing files
//! also by identity (device and inode, or the Windows file index), so hard
//! links count as the same file; and, in a directory that a probe finds
//! case- or normalization-insensitive, without regard to case or Unicode
//! normalization.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Component, Path, PathBuf};

use same_file::Handle;
use unicode_normalization::UnicodeNormalization as _;

use super::error::CliError;

/// The longest file name, in bytes, most file systems accept.
const NAME_MAX: usize = 255;

/// The identity of the file stdin reads from, when it is a regular file
/// (`mathema convert -o a.tex < a.tex`).
pub(super) fn stdin_identity() -> Option<Handle> {
    let handle = Handle::stdin().ok()?;
    handle
        .as_file()
        .metadata()
        .is_ok_and(|meta| meta.is_file())
        .then_some(handle)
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
                    fs::symlink_metadata(&out).is_ok_and(|meta| meta.file_type().is_symlink());
                if is_link {
                    *links += 1;
                    if *links > 40 {
                        return Err(io::Error::other(format!(
                            "{}: too many levels of symbolic links",
                            out.display()
                        )));
                    }
                    let target = fs::read_link(&out)?;
                    out.pop();
                    out = resolve_into(out, &target, links)?;
                }
            },
        }
    }
    Ok(out)
}

/// How a directory compares names, found by probing it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Folding {
    case: bool,
    normalization: bool,
}

/// Probe the nearest existing directory at or above `dir`: create a file
/// there and look it up under its case-swapped and NFD spellings. A directory
/// that cannot be probed (read-only, say) gets the platform's usual rules.
fn probe_folding(dir: &Path) -> Folding {
    let Some(existing) = dir.ancestors().find(|d| d.is_dir()) else {
        return Folding::default();
    };
    let stem = format!(".mathema-probe-{}-", std::process::id());
    let name = format!("{stem}a\u{e9}.tmp");
    let path = existing.join(&name);
    let Ok(file) = File::options().write(true).create_new(true).open(&path) else {
        return Folding {
            case: cfg!(any(target_os = "macos", windows)),
            normalization: cfg!(target_os = "macos"),
        };
    };
    drop(file);
    let same = |other: String| {
        let other = existing.join(other);
        match (Handle::from_path(&path), Handle::from_path(&other)) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        }
    };
    let folding = Folding {
        case: same(name.to_uppercase()),
        normalization: same(name.nfd().collect()),
    };
    let _ = fs::remove_file(&path);
    folding
}

/// One file the run reads or writes, in comparable form.
struct Place {
    /// The resolved path.
    resolved: PathBuf,
    /// The resolved path, folded the way its directory compares names.
    key: String,
    /// The identity of the file, when it exists and is a regular file.
    handle: Option<Handle>,
}

impl Place {
    fn of(
        path: &Path,
        probes: &mut HashMap<PathBuf, Folding>,
    ) -> Result<(Self, Option<fs::Metadata>), CliError> {
        // The kernel's own lookup decides what the file is: a link such as
        // `/dev/stdout` may resolve to a pipe with no path of its own.
        let meta = fs::metadata(path).ok();
        let resolved = match &meta {
            Some(meta) if meta.is_file() => fs::canonicalize(path).ok(),
            _ => None,
        };
        let resolved = match resolved {
            Some(resolved) => resolved,
            None => {
                resolve_path(path).map_err(|e| CliError::Io(format!("{}: {e}", path.display())))?
            },
        };
        let parent = resolved.parent().unwrap_or(Path::new("")).to_owned();
        let folding = *probes
            .entry(parent)
            .or_insert_with_key(|parent| probe_folding(parent));
        let mut key = resolved.to_string_lossy().into_owned();
        if folding.normalization {
            key = key.nfc().collect();
        }
        if folding.case {
            key = key.to_lowercase();
        }
        // Only a regular file is opened: opening a FIFO would block.
        let handle = meta
            .as_ref()
            .filter(|meta| meta.is_file())
            .and_then(|_| Handle::from_path(&resolved).ok());
        Ok((
            Self {
                resolved,
                key,
                handle,
            },
            meta,
        ))
    }

    fn is(&self, other: &Place) -> bool {
        self.key == other.key
            || matches!((&self.handle, &other.handle), (Some(a), Some(b)) if a == b)
    }

    /// Whether `self` is a directory above `other`.
    fn contains(&self, other: &Place) -> bool {
        other.key.len() > self.key.len()
            && other.key.starts_with(&self.key)
            && other.key[self.key.len()..].starts_with(std::path::is_separator)
    }
}

/// Where the inputs of a run come from: files, and the file stdin reads
/// from when it is one.
pub(super) struct Sources<'a> {
    pub(super) files: Vec<&'a Path>,
    pub(super) stdin: Option<Handle>,
}

/// One planned output.
struct Output {
    /// The path as the user or the plan named it, for messages.
    shown: PathBuf,
    /// Where it is written: the resolved path, symbolic links followed.
    resolved: PathBuf,
    /// An existing FIFO, device or socket: written in place, not staged.
    special: bool,
    /// The staged temporary file, once written.
    staged: Option<PathBuf>,
}

/// Every output of a run, checked, then staged and committed together.
pub(super) struct Plan {
    outputs: Vec<Output>,
    /// An output directory this run created, removed again on failure if
    /// it is still empty.
    created_dir: Option<PathBuf>,
    committed: bool,
}

impl Plan {
    /// Check every planned output before anything is written; see the
    /// module documentation. `owners[i]` is the input that `targets[i]` is
    /// written from (empty for a single run); `single` allows the one output
    /// to be an existing FIFO, device or socket.
    pub(super) fn new(
        sources: &Sources<'_>,
        owners: &[&Path],
        targets: &[PathBuf],
        single: bool,
    ) -> Result<Self, CliError> {
        let conflict = |message: String| Err(CliError::OutputConflict(message));
        let mut probes = HashMap::new();
        let inputs = sources
            .files
            .iter()
            .map(|path| Place::of(path, &mut probes).map(|(place, _)| (place, *path)))
            .collect::<Result<Vec<_>, _>>()?;
        let mut planned: Vec<(Place, &Path)> = Vec::with_capacity(targets.len());
        let mut outputs = Vec::with_capacity(targets.len());
        for (index, target) in targets.iter().enumerate() {
            let owner = owners.get(index).copied();
            let shown_owner = || owner.unwrap_or(target).display().to_string();
            let (place, meta) = Place::of(target, &mut probes)?;
            let mut special = false;
            if let Some(meta) = &meta {
                if meta.is_dir() {
                    return conflict(format!("the output {} is a directory", target.display()));
                }
                if meta.is_file() {
                    if meta.permissions().readonly() {
                        return conflict(format!("the output {} is read-only", target.display()));
                    }
                } else if single {
                    special = true;
                } else {
                    return conflict(format!(
                        "the output {} is not a regular file",
                        target.display()
                    ));
                }
            }
            if place
                .resolved
                .file_name()
                .is_some_and(|name| name.len() > NAME_MAX)
            {
                return conflict(format!(
                    "the output file name {} is longer than {NAME_MAX} bytes",
                    target.display()
                ));
            }
            if let Some(blocker) = file_in_the_way(&place.resolved) {
                return conflict(format!(
                    "cannot write {}: {} is not a directory",
                    target.display(),
                    blocker.display()
                ));
            }
            if let Some((input_place, input)) = inputs.iter().find(|(input, _)| input.is(&place)) {
                let own_input = match owner {
                    Some(owner) => Place::of(owner, &mut probes)?.0.is(input_place),
                    None => true,
                };
                return conflict(if own_input {
                    format!("refusing to overwrite the input {}", input.display())
                } else {
                    format!(
                        "the output of {} would overwrite the input {}",
                        shown_owner(),
                        input.display()
                    )
                });
            }
            if let (Some(stdin), Some(handle)) = (&sources.stdin, &place.handle)
                && stdin == handle
            {
                return conflict(format!(
                    "refusing to overwrite {}, which stdin reads from",
                    target.display()
                ));
            }
            for (other, first) in &planned {
                if other.is(&place) {
                    return conflict(format!(
                        "{} and {} would both be written to {}",
                        first.display(),
                        shown_owner(),
                        target.display()
                    ));
                }
                if other.contains(&place) || place.contains(other) {
                    return conflict(format!(
                        "the outputs of {} and {} would each need the other's file as a directory",
                        first.display(),
                        shown_owner()
                    ));
                }
            }
            outputs.push(Output {
                shown: target.clone(),
                resolved: place.resolved.clone(),
                special,
                staged: None,
            });
            planned.push((place, owner.unwrap_or(target)));
        }
        Ok(Self {
            outputs,
            created_dir: None,
            committed: false,
        })
    }

    /// Create the output directory of a batch (or of a single output named
    /// with a trailing separator) when it does not exist yet.
    pub(super) fn create_dir(&mut self, dir: &Path) -> Result<(), CliError> {
        if dir.is_dir() {
            return Ok(());
        }
        // Remember the topmost directory this run creates.
        let topmost = dir
            .ancestors()
            .take_while(|d| !d.as_os_str().is_empty() && !d.exists())
            .last()
            .map(Path::to_owned);
        fs::create_dir_all(dir)
            .map_err(|e| CliError::Io(format!("creating {}: {e}", dir.display())))?;
        self.created_dir = topmost;
        Ok(())
    }

    /// The path output `index` goes to, as it was named.
    #[cfg(feature = "render")]
    pub(super) fn shown(&self, index: usize) -> &Path {
        &self.outputs[index].shown
    }

    /// Write output `index` to a temporary file beside its destination. An
    /// existing FIFO, device or socket (allowed only as the single output) is
    /// written in place instead, since it cannot be replaced.
    pub(super) fn stage(&mut self, index: usize, bytes: &[u8]) -> Result<(), CliError> {
        let output = &mut self.outputs[index];
        let io_error = |e: io::Error| CliError::Io(format!("{}: {e}", output.shown.display()));
        if output.special {
            return fs::OpenOptions::new()
                .write(true)
                .open(&output.shown)
                .and_then(|mut file| file.write_all(bytes))
                .map_err(io_error);
        }
        let dir = output.resolved.parent().unwrap_or(Path::new("."));
        let temp = dir.join(format!(".mathema-{}-{index}.tmp", std::process::id()));
        let mut file = File::options()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(|e| CliError::Io(format!("{}: {e}", temp.display())))?;
        output.staged = Some(temp.clone());
        let written = file.write_all(bytes).and_then(|()| file.sync_all());
        drop(file);
        written.map_err(|e| CliError::Io(format!("{}: {e}", output.shown.display())))?;
        // A replaced file keeps its permissions.
        if let Ok(meta) = fs::metadata(&output.resolved) {
            let _ = fs::set_permissions(&temp, meta.permissions());
        }
        Ok(())
    }

    /// Move every staged output into place. Call only once every output
    /// has been staged.
    pub(super) fn commit(mut self) -> Result<(), CliError> {
        self.committed = true;
        for output in &mut self.outputs {
            if let Some(temp) = output.staged.take() {
                fs::rename(&temp, &output.resolved).map_err(|e| {
                    let _ = fs::remove_file(&temp);
                    CliError::Io(format!("{}: {e}", output.shown.display()))
                })?;
            }
        }
        Ok(())
    }
}

impl Drop for Plan {
    /// Without a commit (a conversion or a write failed), remove the staged
    /// files and the directory this run created, leaving existing files as
    /// they were.
    fn drop(&mut self) {
        for output in &mut self.outputs {
            if let Some(temp) = output.staged.take() {
                let _ = fs::remove_file(temp);
            }
        }
        if !self.committed
            && let Some(dir) = &self.created_dir
        {
            remove_empty_dirs(dir);
        }
    }
}

/// Remove `dir` and the empty directories below it, bottom up.
fn remove_empty_dirs(dir: &Path) {
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                remove_empty_dirs(&entry.path());
            }
        }
    }
    let _ = fs::remove_dir(dir);
}

/// The nearest existing ancestor of `path` when it is not a directory.
fn file_in_the_way(path: &Path) -> Option<PathBuf> {
    let mut ancestor = path.parent();
    while let Some(dir) = ancestor {
        match fs::metadata(dir) {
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
    fn the_probe_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let folding = probe_folding(dir.path());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        // This test directory is case-sensitive on Linux.
        if cfg!(target_os = "linux") {
            assert_eq!(folding, Folding::default());
        }
    }

    #[test]
    fn a_failed_stage_leaves_the_existing_output_and_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("out.mml");
        fs::write(&target, "previous").unwrap();
        {
            let mut plan = Plan::new(
                &Sources {
                    files: Vec::new(),
                    stdin: None,
                },
                &[],
                std::slice::from_ref(&target),
                true,
            )
            .unwrap();
            plan.stage(0, b"new").unwrap();
            // Dropped without a commit, as after a failed conversion.
        }
        assert_eq!(fs::read_to_string(&target).unwrap(), "previous");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
