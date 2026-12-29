//! "Sign in with Google": runs the `yutu-mux-login` helper (the
//! root package's second binary, `src/login/`) and reads the session it
//! hands back.
//!
//! The helper is its own program so the app never links a web engine:
//! when it (or the system webview it needs) is missing, the app still
//! starts and cookie-file import stays the way in. Std-only and blocking:
//! callers run [`run`] off the UI thread.
//!
//! Secrecy: the session travels on the child's stdout pipe only (never
//! argv, env or a file), its stderr is dropped (a web engine's log can
//! quote page state), and errors never echo cookie material.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use crate::helper_answer::HelperAnswer;

/// The helper's file name (`.exe` on Windows).
pub const HELPER_NAME: &str = if cfg!(windows) {
    "yutu-mux-login.exe"
} else {
    "yutu-mux-login"
};

/// Cap on what the helper may write: a Google cookie header is a few KB.
const MAX_STDOUT_BYTES: u64 = 256 * 1024;

/// How a sign-in window ended.
#[derive(Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Signed in: the `Cookie` header for music.youtube.com.
    Signed(String),
    /// The window was closed before signing in.
    Cancelled,
    /// The helper could not run or reported a failure (no secrets).
    Failed(String),
}

impl std::fmt::Debug for Outcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Outcome::Signed(_) => f.write_str("Signed([cookie-redacted])"),
            Outcome::Cancelled => f.write_str("Cancelled"),
            Outcome::Failed(e) => f.debug_tuple("Failed").field(e).finish(),
        }
    }
}

/// The helper beside the running app (where every package puts it:
/// the tarball folder, the macOS bundle's `Contents/MacOS`, the Windows
/// install folder), else on `PATH` (absolute entries only: a relative
/// entry means the current directory, which must never supply it).
pub fn find_helper() -> Option<PathBuf> {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.canonicalize().ok())
        .and_then(|exe| exe.parent().map(|d| d.join(HELPER_NAME)));
    if let Some(p) = beside.filter(|p| is_executable_file(p)) {
        return Some(p);
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .filter(|d| d.is_absolute())
        .map(|d| d.join(HELPER_NAME))
        .find(|p| is_executable_file(p))
}

fn is_executable_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .map(|m| m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Open the sign-in window (titled `title`) and wait until it closes.
/// Blocking: run it on a worker thread.
pub fn run(helper: &Path, title: &str) -> Outcome {
    let mut cmd = crate::ytdlp::sidecar_command(&helper.to_string_lossy());
    cmd.arg("--title")
        .arg(title)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return Outcome::Failed(format!("could not open the sign-in window: {e}")),
    };
    let mut out = Vec::new();
    let read = match child.stdout.take() {
        Some(stdout) => stdout.take(MAX_STDOUT_BYTES).read_to_end(&mut out),
        None => Ok(0),
    };
    // A helper over the cap is killed rather than waited on forever.
    if out.len() as u64 >= MAX_STDOUT_BYTES {
        let _ = child.kill();
    }
    let status = child.wait();
    if let Err(e) = read {
        return Outcome::Failed(format!("could not read the sign-in window: {e}"));
    }
    match parse_output(&out) {
        Some(outcome) => outcome,
        // 127: the dynamic loader could not start it, which on Linux
        // means the web engine library (WebKitGTK) is not installed.
        None => Outcome::Failed(match status {
            Ok(s) if cfg!(target_os = "linux") && s.code() == Some(127) => {
                "the sign-in window needs WebKitGTK 4.1 (webkit2gtk-4.1): install it, then sign in again".to_owned()
            }
            Ok(s) => format!("the sign-in window closed unexpectedly ({s})"),
            Err(e) => format!("the sign-in window closed unexpectedly ({e})"),
        }),
    }
}

/// The helper's answer, or `None` when it left none (a crash, a cut-off
/// write). The cookies go through [`crate::CookieAuth`]'s own checks
/// later; here they only have to be there.
pub fn parse_output(out: &[u8]) -> Option<Outcome> {
    let answer = HelperAnswer::read(out, MAX_STDOUT_BYTES)?;
    match answer.result() {
        "signed-in" => answer
            .text("cookies")
            .map(|c| Outcome::Signed(c.to_owned())),
        "closed" => Some(Outcome::Cancelled),
        "error" => Some(Outcome::Failed(answer.why())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_each_answer() {
        let signed = br#"{"result":"signed-in","cookies":"SID=a; SAPISID=b"}"#;
        assert_eq!(
            parse_output(signed),
            Some(Outcome::Signed("SID=a; SAPISID=b".into()))
        );
        assert_eq!(
            parse_output(br#"{"result":"closed"}"#),
            Some(Outcome::Cancelled)
        );
        assert_eq!(
            parse_output(br#"{"result":"error","why":"no web view"}"#),
            Some(Outcome::Failed("no web view".into()))
        );
    }

    #[test]
    fn incomplete_answers_are_not_sessions() {
        assert_eq!(parse_output(b""), None);
        assert_eq!(parse_output(br#"{"result":"signed-in"}"#), None);
        assert_eq!(
            parse_output(br#"{"result":"signed-in","cookies":" "}"#),
            None
        );
        assert_eq!(parse_output(br#"{"result":"passed","token":"t"}"#), None);
    }

    #[test]
    fn debug_never_prints_the_session() {
        let s = format!("{:?}", Outcome::Signed("SAPISID=secret".into()));
        assert!(!s.contains("secret"), "{s}");
    }

    #[cfg(unix)]
    #[test]
    fn runs_a_helper_and_reads_its_answer() {
        let dir = std::env::temp_dir().join(format!("yutu-sign-in-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join(HELPER_NAME);
        // Echoes its title back inside the header, so the argument is
        // checked too.
        crate::test_exec::write_executable(
            &fake,
            "#!/bin/sh\necho noise\necho \"{\\\"result\\\":\\\"signed-in\\\",\\\"cookies\\\":\\\"SAPISID=$2\\\"}\"\n",
        );
        assert_eq!(run(&fake, "x"), Outcome::Signed("SAPISID=x".into()));
        let no_engine = dir.join("no-engine");
        crate::test_exec::write_executable(&no_engine, "#!/bin/sh\nexit 127\n");
        match run(&no_engine, "x") {
            Outcome::Failed(e) if cfg!(target_os = "linux") => {
                assert!(e.contains("WebKitGTK"), "{e}")
            }
            other => assert!(matches!(other, Outcome::Failed(_))),
        }
        let quits = dir.join("quits");
        crate::test_exec::write_executable(&quits, "#!/bin/sh\nexit 3\n");
        assert!(matches!(run(&quits, "x"), Outcome::Failed(_)));
        assert!(matches!(run(&dir.join("missing"), "x"), Outcome::Failed(_)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
