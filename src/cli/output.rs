//! Output safety: plan every output before anything is written, then stage
//! each output in a temporary file beside its destination and rename each
//! into place only when every conversion has succeeded.
//!
//! The plan refuses an output that is one of the inputs or the file stdin is
//! redirected from, two outputs that are the same file, an output that is a
//! directory, read-only, not a regular file (except the single explicit
//! output of a one-input run), a path component longer than 255 bytes, or the
//! would-be parent directory of another output. Paths are compared after
//! resolving every symbolic link (dangling ones included) and `..` component,
//! and after full Unicode case folding and NFC normalization, since a
//! case- or normalization-insensitive file system would make such names one
//! file; existing files are also compared by identity (device and inode, or
//! the Windows file index), so hard links count as the same file. Nothing is
//! created or changed on disk while planning.
//!
//! Publication is atomic per file, not per batch: a failure or signal after
//! the first rename leaves the outputs already renamed in place.

use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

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

/// `name` with full Unicode case folding (`Straße` and `STRASSE`, `ς` and
/// `σ` match) and NFC normalization applied: two names with the same key may
/// be one file on a case- or normalization-insensitive file system.
fn fold(name: &str) -> String {
    caseless::default_case_fold_str(&name.nfd().collect::<String>())
        .nfc()
        .collect()
}

/// One file the run reads or writes, in comparable form.
struct Place {
    /// The resolved path.
    resolved: PathBuf,
    /// The resolved path, case-folded and normalized.
    key: String,
    /// The identity of the file, when it exists and is a regular file.
    handle: Option<Handle>,
}

impl Place {
    fn of(path: &Path) -> Result<(Self, Option<fs::Metadata>), CliError> {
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
        let key = fold(&resolved.to_string_lossy());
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

    /// Why `self` and `other` count as one file, if they do.
    fn same_as(&self, other: &Place) -> Option<&'static str> {
        if self.resolved == other.resolved
            || matches!((&self.handle, &other.handle), (Some(a), Some(b)) if a == b)
        {
            Some("")
        } else if self.key == other.key {
            Some(" (the names differ only in case or Unicode normalization)")
        } else {
            None
        }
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
    /// The staged temporary file, once created.
    staged: Option<PathBuf>,
}

/// The files and directories a run has created and not yet published,
/// removed on failure, on unwinding and on SIGINT/SIGTERM/SIGHUP.
struct Cleanup {
    temps: Vec<PathBuf>,
    dirs: Vec<PathBuf>,
}

static CLEANUP: Mutex<Cleanup> = Mutex::new(Cleanup {
    temps: Vec::new(),
    dirs: Vec::new(),
});

fn cleanup() -> MutexGuard<'static, Cleanup> {
    CLEANUP.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Cleanup {
    /// Remove every staged file, then every created directory that is
    /// empty, deepest first.
    fn run(&mut self) {
        for temp in self.temps.drain(..) {
            let _ = fs::remove_file(temp);
        }
        for dir in self.dirs.drain(..).rev() {
            let _ = fs::remove_dir(dir);
        }
    }
}

/// On SIGINT, SIGTERM or SIGHUP, remove what the run staged or created, then
/// die by that signal as the default action would (exit status 128 plus the
/// signal number in a shell). A signal the CLI was started with ignored, as
/// under `nohup` or for a background job of a non-interactive shell, stays
/// ignored. The cleanup lock is held to the end, so the main thread can stage
/// or publish nothing further.
#[cfg(unix)]
fn clean_up_on_signals() {
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    INSTALLED.call_once(|| {
        use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
        use std::io::Read as _;
        use std::os::fd::AsRawFd as _;
        use std::sync::Arc;

        let Ok((mut reader, writer)) = io::pipe() else {
            return;
        };
        // SAFETY: the fresh pipe owns this write end. A signal must never
        // block on a full pipe, including while another thread holds CLEANUP.
        if unsafe { libc::fcntl(writer.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) } == -1 {
            return;
        }
        let writer = Arc::new(writer);
        for signal in [SIGINT, SIGTERM, SIGHUP]
            .into_iter()
            .filter(|&s| !is_ignored(s))
        {
            let writer = Arc::clone(&writer);
            let byte = [signal as u8];
            // SAFETY: the handler only writes a single byte to an owned,
            // nonblocking descriptor. POSIX write is async-signal-safe. A full
            // pipe already holds a terminating signal for the cleanup thread.
            unsafe {
                let _ = signal_hook::low_level::register(signal, move || {
                    libc::write(writer.as_raw_fd(), byte.as_ptr().cast(), 1);
                });
            }
        }
        std::thread::spawn(move || {
            let mut byte = [0];
            if reader.read_exact(&mut byte).is_ok() {
                let signal = i32::from(byte[0]);
                let mut cleanup = cleanup();
                cleanup.run();
                let _ = signal_hook::low_level::emulate_default_handler(signal);
                std::process::exit(128 + signal);
            }
        });
    });
}

/// Whether `signal` is currently ignored (`SIG_IGN`).
#[cfg(unix)]
fn is_ignored(signal: i32) -> bool {
    let mut current = std::mem::MaybeUninit::<libc::sigaction>::zeroed();
    // SAFETY: with a null new action, sigaction only writes the current
    // action into `current`, which is valid for writes; on success it is
    // initialized, and a zeroed sigaction is a valid value either way.
    let read = unsafe { libc::sigaction(signal, std::ptr::null(), current.as_mut_ptr()) };
    // SAFETY: zero-initialized, and filled in by sigaction on success.
    read == 0 && unsafe { current.assume_init() }.sa_sigaction == libc::SIG_IGN
}

/// Whether the current user may create files in `dir`, the nearest existing
/// ancestor of a destination. Asking does not change the directory.
#[cfg(unix)]
fn may_create_in(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt as _;
    let Ok(path) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else {
        return true;
    };
    // SAFETY: `path` is a valid NUL-terminated string for the call.
    unsafe { libc::access(path.as_ptr(), libc::W_OK | libc::X_OK) == 0 }
}

#[cfg(not(unix))]
fn may_create_in(_dir: &Path) -> bool {
    true
}

#[cfg(not(unix))]
fn clean_up_on_signals() {}

/// Every output of a run, checked, then staged and committed together.
pub(super) struct Plan {
    outputs: Vec<Output>,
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
        let inputs = sources
            .files
            .iter()
            .map(|path| Place::of(path).map(|(place, _)| (place, *path)))
            .collect::<Result<Vec<_>, _>>()?;
        let mut planned: Vec<(Place, &Path)> = Vec::with_capacity(targets.len());
        let mut outputs = Vec::with_capacity(targets.len());
        for (index, target) in targets.iter().enumerate() {
            let owner = owners.get(index).copied();
            let shown_owner = || owner.unwrap_or(target).display().to_string();
            let (place, meta) = Place::of(target)?;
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
                .components()
                .any(|part| part.as_os_str().len() > NAME_MAX)
            {
                return conflict(format!(
                    "a name in the output path {} is longer than {NAME_MAX} bytes",
                    target.display()
                ));
            }
            if !special
                && let Some(dir) = place
                    .resolved
                    .parent()
                    .and_then(|parent| parent.ancestors().find(|d| d.is_dir()))
                && !may_create_in(dir)
            {
                return conflict(format!(
                    "cannot write {}: the directory {} is not writable",
                    target.display(),
                    dir.display()
                ));
            }
            if let Some(blocker) = file_in_the_way(&place.resolved) {
                return conflict(format!(
                    "cannot write {}: {} is not a directory",
                    target.display(),
                    blocker.display()
                ));
            }
            if let Some((input_place, input, why)) = inputs
                .iter()
                .find_map(|(input, path)| input.same_as(&place).map(|why| (input, path, why)))
            {
                let own_input = match owner {
                    Some(owner) => Place::of(owner)?.0.same_as(input_place).is_some(),
                    None => true,
                };
                return conflict(if own_input {
                    format!("refusing to overwrite the input {}{why}", input.display())
                } else {
                    format!(
                        "the output of {} would overwrite the input {}{why}",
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
                if let Some(why) = other.same_as(&place) {
                    return conflict(format!(
                        "{} and {} would both be written to {}{why}",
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
        clean_up_on_signals();
        Ok(Self {
            outputs,
            committed: false,
        })
    }

    /// Create the output directory of a batch (or of a single output named
    /// with a trailing separator), at its resolved path, before anything is
    /// staged. Each directory created is recorded, so a failure, even part
    /// way through, removes them again.
    pub(super) fn create_dir(&mut self, dir: &Path) -> Result<(), CliError> {
        let error = |e: io::Error| CliError::Io(format!("creating {}: {e}", dir.display()));
        let resolved = resolve_path(dir).map_err(error)?;
        let missing: Vec<&Path> = resolved.ancestors().take_while(|d| !d.is_dir()).collect();
        for dir in missing.into_iter().rev() {
            let mut cleanup = cleanup();
            match fs::create_dir(dir) {
                Ok(()) => cleanup.dirs.push(dir.to_owned()),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && dir.is_dir() => {},
                Err(e) => return Err(error(e)),
            }
        }
        Ok(())
    }

    /// The path output `index` goes to, as it was named.
    #[cfg(feature = "render")]
    pub(super) fn shown(&self, index: usize) -> &Path {
        &self.outputs[index].shown
    }

    /// Write output `index` to a temporary file beside its destination. An
    /// existing FIFO, device or socket (allowed only as the single output) is
    /// opened once and written in place instead, since it cannot be replaced.
    ///
    /// The temporary file is created with the destination's permissions (or
    /// the default ones for a new file) before any data goes into it.
    pub(super) fn stage(&mut self, index: usize, bytes: &[u8]) -> Result<(), CliError> {
        let output = &mut self.outputs[index];
        let shown = output.shown.display().to_string();
        let io_error = |e: io::Error| CliError::Io(format!("{shown}: {e}"));
        if output.special {
            return fs::OpenOptions::new()
                .write(true)
                .open(&output.shown)
                .and_then(|mut file| file.write_all(bytes))
                .map_err(io_error);
        }
        let dir = output.resolved.parent().unwrap_or(Path::new("."));
        let temp = dir.join(format!(".mathema-{}-{index}.tmp", std::process::id()));
        let temp_error = |e: io::Error| CliError::Io(format!("{}: {e}", temp.display()));
        let mut options = File::options();
        options.write(true).create_new(true);
        #[cfg(unix)]
        let existing = fs::metadata(&output.resolved).ok();
        #[cfg(unix)]
        let mode = {
            use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
            let mode = existing
                .as_ref()
                .map_or(0o666, |meta| meta.permissions().mode() & 0o777);
            options.mode(mode);
            mode
        };
        let mut file = {
            let mut cleanup = cleanup();
            let file = options.open(&temp).map_err(temp_error)?;
            cleanup.temps.push(temp.clone());
            file
        };
        output.staged = Some(temp.clone());
        // The umask may have narrowed the mode; restore the destination's.
        #[cfg(unix)]
        if existing.is_some() {
            use std::os::unix::fs::PermissionsExt as _;
            file.set_permissions(fs::Permissions::from_mode(mode))
                .map_err(temp_error)?;
        }
        file.write_all(bytes)
            .and_then(|()| file.sync_all())
            .map_err(io_error)
    }

    /// Rename every staged output into place. Call only once every output
    /// has been staged. Each rename is atomic; if one fails, the outputs
    /// already renamed stay and the rest are removed.
    pub(super) fn commit(mut self) -> Result<(), CliError> {
        for output in &mut self.outputs {
            if let Some(temp) = output.staged.take() {
                let mut cleanup = cleanup();
                fs::rename(&temp, &output.resolved)
                    .map_err(|e| CliError::Io(format!("{}: {e}", output.shown.display())))?;
                cleanup.temps.retain(|t| *t != temp);
                // A directory holding a published output is kept.
                cleanup.dirs.retain(|d| !output.resolved.starts_with(d));
            }
        }
        self.committed = true;
        let mut cleanup = cleanup();
        cleanup.temps.clear();
        cleanup.dirs.clear();
        Ok(())
    }
}

impl Drop for Plan {
    /// Without a complete commit (a conversion or a write failed, or the
    /// thread is unwinding), remove the staged files and the directories this
    /// run created, leaving existing files as they were.
    fn drop(&mut self) {
        if !self.committed {
            cleanup().run();
        }
    }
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
    fn names_fold_case_and_normalization() {
        assert_eq!(fold("Straße.mml"), fold("STRASSE.mml"));
        assert_eq!(fold("ος.mml"), fold("οσ.mml"));
        assert_eq!(fold("caf\u{e9}.mml"), fold("CAFE\u{301}.mml"));
        assert_ne!(fold("a.mml"), fold("b.mml"));
    }

    /// One test, since plans share the process-wide cleanup list.
    #[test]
    fn a_failed_stage_leaves_the_existing_output_and_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("out.mml");
        fs::write(&target, "previous").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();
        }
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
            // The staged file is no more open than its destination.
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let temp = plan.outputs[0].staged.as_ref().unwrap();
                assert_eq!(
                    fs::metadata(temp).unwrap().permissions().mode() & 0o777,
                    0o600
                );
            }
            // Dropped without a commit, as after a failed conversion.
        }
        assert_eq!(fs::read_to_string(&target).unwrap(), "previous");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
