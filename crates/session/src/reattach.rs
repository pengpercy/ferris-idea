//! The reattach socket of a stdio backend (`ADR-0025` §5, SEC-11): one Unix domain socket per
//! session in a folder of mode 0700 owned by the user; a peer with another user id is refused
//! before a byte is read; the first message must be `session.resume` with the token.

use std::path::{Path, PathBuf};

/// Why a private folder or a peer was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PrivateError {
    /// The folder belongs to another user.
    #[error("{0} belongs to user {1}, not to this user ({2}); refusing to use it")]
    Owner(PathBuf, u32, u32),
    /// The folder could not be made private.
    #[error("{0}: {1}")]
    Io(PathBuf, String),
    /// The peer of a socket is another user.
    #[error("peer user {0} is not this user ({1}); refused before reading")]
    Peer(u32, u32),
}

/// Refuses a peer whose user id is not ours.
pub fn check_peer(peer_uid: u32, own_uid: u32) -> Result<(), PrivateError> {
    if peer_uid == own_uid {
        Ok(())
    } else {
        Err(PrivateError::Peer(peer_uid, own_uid))
    }
}

/// The user id of this process.
#[cfg(unix)]
pub fn own_uid() -> u32 {
    nix::unistd::getuid().as_raw()
}

/// Creates `dir` (and parents) as needed and makes sure it is ours with mode 0700: a folder of
/// another user is refused, our own one with wider rights is narrowed.
#[cfg(unix)]
pub fn private_dir(dir: &Path) -> Result<PathBuf, PrivateError> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let io = |e: std::io::Error| PrivateError::Io(dir.to_path_buf(), e.to_string());
    std::fs::create_dir_all(dir).map_err(io)?;
    let meta = std::fs::symlink_metadata(dir).map_err(io)?;
    if !meta.is_dir() {
        return Err(PrivateError::Io(dir.to_path_buf(), "not a folder".into()));
    }
    if meta.uid() != own_uid() {
        return Err(PrivateError::Owner(
            dir.to_path_buf(),
            meta.uid(),
            own_uid(),
        ));
    }
    if meta.mode() & 0o777 != 0o700 {
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).map_err(io)?;
    }
    Ok(dir.to_path_buf())
}

/// What a build without POSIX modes says instead of making something private (`SPEC-0321` v6
/// behaviour 8a): it refuses rather than write a file or folder others could read.
#[cfg(not(unix))]
const NOT_PRIVATE: &str = "private files and folders are not supported on this platform yet";

/// Refused: without POSIX modes the folder cannot be made private yet.
#[cfg(not(unix))]
pub fn private_dir(dir: &Path) -> Result<PathBuf, PrivateError> {
    Err(PrivateError::Io(dir.to_path_buf(), NOT_PRIVATE.into()))
}

/// Refused: without POSIX modes the file cannot be made private yet.
#[cfg(not(unix))]
pub fn append_private(path: &Path, line: &str) -> std::io::Result<()> {
    let _ = (path, line);
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        NOT_PRIVATE,
    ))
}

/// Refused: without POSIX modes the file cannot be made private yet.
#[cfg(not(unix))]
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let _ = (path, bytes);
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        NOT_PRIVATE,
    ))
}

/// Refused: without POSIX modes the file cannot be made private yet.
#[cfg(not(unix))]
pub fn lock_private(path: &Path) -> std::io::Result<std::fs::File> {
    let _ = path;
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        NOT_PRIVATE,
    ))
}

/// Opens the lock file `path` with mode 0600, made when missing; it is locked until the answered
/// file is dropped.
#[cfg(unix)]
pub fn lock_private(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let f = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .open(path)?;
    f.lock()?;
    Ok(f)
}

/// Writes `bytes` to `path` with mode 0600 through a temporary file and a rename (`SPEC-0262`).
#[cfg(unix)]
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".tmp-{}", std::process::id()));
    let tmp = path.with_file_name(name);
    let result = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .and_then(|mut f| f.write_all(bytes).and_then(|()| f.sync_all()))
        .and_then(|()| std::fs::rename(&tmp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Appends one line to `path`, creating it with mode 0600.
#[cfg(unix)]
pub fn append_private(path: &Path, line: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .open(path)?;
    f.write_all(line.as_bytes())?;
    f.write_all(b"\n")
}

/// The default folder of reattach sockets: `$XDG_RUNTIME_DIR/ferris-idea`, else
/// `~/.cache/ferris-idea/run`.
pub fn default_run_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(d).join("ferris-idea"));
    }
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache/ferris-idea/run"))
}

/// The socket of session `id` in `dir`.
pub fn socket_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.sock"))
}

/// The peer user id of a connected socket.
#[cfg(unix)]
pub fn peer_uid(stream: &std::os::unix::net::UnixStream) -> std::io::Result<u32> {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        let cred = nix::sys::socket::getsockopt(stream, nix::sys::socket::sockopt::PeerCredentials)
            .map_err(std::io::Error::from)?;
        Ok(cred.uid())
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    {
        let (uid, _) = nix::unistd::getpeereid(stream).map_err(std::io::Error::from)?;
        Ok(uid.as_raw())
    }
}

/// The id that names the listener of a workspace's backend instead of a waiting session: each
/// connection to it is a new session (`SPEC-0386` behaviour 58).
pub const WORKSPACE: &str = "workspace";

/// Connects standard input and output to the socket of session `id` (`ferris-idea serve --attach`)
/// or to [`WORKSPACE`]; returns when either side ends, and then the process ends. Nothing but the bytes passes; the token travels inside.
#[cfg(unix)]
pub fn bridge_stdio(dir: &Path, id: &str) -> std::io::Result<()> {
    use std::io::{Read, Write};
    let known = id == WORKSPACE || (!id.is_empty() && id.chars().all(|c| c.is_ascii_hexdigit()));
    if !known {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "not a session id",
        ));
    }
    fn copy(from: &mut impl Read, to: &mut impl Write) {
        let mut buf = [0u8; 64 << 10];
        while let Ok(n @ 1..) = from.read(&mut buf) {
            if to.write_all(&buf[..n]).and_then(|()| to.flush()).is_err() {
                break;
            }
        }
    }
    let mut from_socket = std::os::unix::net::UnixStream::connect(socket_path(dir, id))?;
    let mut to_socket = from_socket.try_clone()?;
    // Standard input cannot be interrupted, so it has the thread that is left behind when the
    // socket ends first; when it ends itself, the socket is closed and the loop below ends.
    std::thread::spawn(move || {
        copy(&mut std::io::stdin().lock(), &mut to_socket);
        let _ = to_socket.shutdown(std::net::Shutdown::Both);
    });
    copy(&mut from_socket, &mut std::io::stdout().lock());
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    #[test]
    fn peers_of_other_users_and_open_folders_are_refused() {
        assert!(check_peer(501, 501).is_ok());
        let e = check_peer(0, 501).unwrap_err();
        assert!(e.to_string().contains("refused before reading"), "{e}");

        let dir = std::env::temp_dir().join(format!("ferris-idea-run-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        private_dir(&dir).unwrap();
        assert_eq!(std::fs::metadata(&dir).unwrap().mode() & 0o777, 0o700);
        let file = dir.join("state.json");
        write_private(&file, b"{}").unwrap();
        append_private(&dir.join("audit.jsonl"), "{}").unwrap();
        for f in [&file, &dir.join("audit.jsonl")] {
            assert_eq!(std::fs::metadata(f).unwrap().mode() & 0o777, 0o600);
        }
        // A folder of another user (the root folder is root's) is refused.
        if own_uid() != 0 {
            assert!(matches!(
                private_dir(Path::new("/")),
                Err(PrivateError::Owner(..))
            ));
        }
        // A real socket reports our own user id as its peer.
        let sock = socket_path(&dir, "abc");
        let listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
        let client = std::os::unix::net::UnixStream::connect(&sock).unwrap();
        let (server, _) = listener.accept().unwrap();
        assert_eq!(peer_uid(&server).unwrap(), own_uid());
        assert_eq!(peer_uid(&client).unwrap(), own_uid());
        let _ = std::fs::remove_dir_all(dir);
    }
}
