//! Single-instance activation: launching the app while it already runs
//! (for example with only the mini player open, or no window at all)
//! asks the running instance to show its main window instead of
//! starting a second one.
//!
//! The running app listens on a Unix socket in the control socket's
//! private directory, named after its data folder (two instances on
//! separate data folders never meet). The protocol is one line each
//! way: `show` in, `ok` back. It carries no other command, so it is
//! always on (unlike the opt-in control socket).
//!
//! Debug builds (`cargo run`) skip it on both ends, so a dev build
//! runs beside an installed instance instead of only raising it.
//! `YUTU_SINGLE_INSTANCE=1` turns it back on to test it.

use std::path::{Path, PathBuf};

/// The request a second launch sends.
pub const SHOW: &str = "show";
/// The running instance's answer.
pub const ACK: &str = "ok";

/// Whether this build takes part in single-instance activation: release
/// builds always, debug builds only with `YUTU_SINGLE_INSTANCE=1`.
pub fn enabled() -> bool {
    !cfg!(debug_assertions) || std::env::var("YUTU_SINGLE_INSTANCE").as_deref() == Ok("1")
}

/// Activation socket for the app using `data_dir`.
pub fn socket_path(data_dir: &str) -> PathBuf {
    crate::control::socket_dir().join(format!("show-{:016x}.sock", fnv1a(data_dir.as_bytes())))
}

/// Stable across runs and builds (std's hasher is not).
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Ask a running instance on `path` to show its main window. True
/// only when it acknowledged (the caller then exits); any failure
/// means no instance answers and this launch goes on normally.
#[cfg(unix)]
pub fn ask_running(path: &Path) -> bool {
    use std::io::{BufRead, BufReader, Write};
    let Ok(mut stream) = std::os::unix::net::UnixStream::connect(path) else {
        return false;
    };
    let timeout = Some(std::time::Duration::from_secs(2));
    let _ = stream.set_read_timeout(timeout);
    let _ = stream.set_write_timeout(timeout);
    if stream.write_all(format!("{SHOW}\n").as_bytes()).is_err() {
        return false;
    }
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply).is_ok() && reply.trim() == ACK
}

/// Get the socket location ready for binding: the private `0700`
/// directory, a stale socket file (nobody answers) removed. A live
/// instance keeps its socket: returns an error instead.
#[cfg(unix)]
pub fn prepare(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    if path.exists() {
        if std::os::unix::net::UnixStream::connect(path).is_ok() {
            return Err(format!("another instance listens on {}", path.display()));
        }
        std::fs::remove_file(path).map_err(|e| format!("remove stale socket: {e}"))?;
    }
    Ok(())
}

#[cfg(not(unix))]
pub fn ask_running(_path: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn socket_name_follows_the_data_folder() {
        let a = socket_path("/home/u/.local/share/yutu-mux");
        let b = socket_path("/tmp/copy/yutu-mux");
        assert_ne!(a, b);
        assert_eq!(a, socket_path("/home/u/.local/share/yutu-mux"));
        let name = a.file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            name.starts_with("show-") && name.ends_with(".sock"),
            "{name}"
        );
    }

    #[test]
    fn fnv_matches_reference_vectors() {
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
    }

    #[cfg(unix)]
    #[test]
    fn a_second_launch_gets_the_ack() {
        use std::io::{BufRead, BufReader, Write};
        let dir = std::env::temp_dir().join(format!("yutu-act-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("s.sock");
        let _ = std::fs::remove_file(&path);
        assert!(!ask_running(&path), "nothing listens yet");
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let server = std::thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(conn.try_clone().unwrap())
                .read_line(&mut line)
                .unwrap();
            assert_eq!(line.trim(), SHOW);
            conn.write_all(format!("{ACK}\n").as_bytes()).unwrap();
        });
        assert!(ask_running(&path));
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
