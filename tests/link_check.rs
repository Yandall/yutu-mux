//! The app binary must never link the web engine: wry and tao are
//! dependencies of this package only for the sign-in window
//! (`yutu-mux-login`). If `yutu-mux` ever used them, the app would not
//! start on a machine without WebKitGTK, and the cookie-file fallback
//! would be unreachable. The helper does link it, which proves the
//! check can see a web engine at all.

use std::process::Command;

/// The engine libraries a binary loads, as the platform's own tool
/// lists them (`ldd` on Linux, `otool -L` on macOS), or `None` when the
/// tool is missing (the check is skipped then).
fn linked_libraries(bin: &str) -> Option<String> {
    let out = if cfg!(target_os = "macos") {
        Command::new("otool").arg("-L").arg(bin).output().ok()?
    } else {
        Command::new("ldd").arg(bin).output().ok()?
    };
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).to_lowercase())
}

/// Library names that mean "this binary loads a web engine".
fn mentions_web_engine(libs: &str) -> bool {
    ["webkit", "javascriptcore"]
        .iter()
        .any(|n| libs.contains(n))
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn only_the_sign_in_window_links_the_web_engine() {
    let Some(app) = linked_libraries(env!("CARGO_BIN_EXE_yutu-mux")) else {
        eprintln!("skipped: no ldd/otool");
        return;
    };
    assert!(
        !mentions_web_engine(&app),
        "yutu-mux links a web engine (it must stay in yutu-mux-login):\n{app}"
    );
    let helper = linked_libraries(env!("CARGO_BIN_EXE_yutu-mux-login"))
        .expect("the tool read the app, so it reads the helper");
    assert!(
        mentions_web_engine(&helper),
        "yutu-mux-login shows no web engine, so this check cannot see one:\n{helper}"
    );
}
