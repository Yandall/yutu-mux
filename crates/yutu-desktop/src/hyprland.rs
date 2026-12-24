//! Hyprland window control for the control socket (`ctl float`,
//! `ctl resize`): tiled windows ignore client resize requests, so the
//! app asks the compositor through `hyprctl` instead, targeting its own
//! main window (found by process id, addressed by window address; never
//! the focused window, never the mini player).
//!
//! Rules:
//! - Active only under Hyprland (`HYPRLAND_INSTANCE_SIGNATURE` set);
//!   every call is a short blocking `hyprctl` run, so callers keep it
//!   off the UI thread.
//! - Lua configs (Hyprland 0.57+) take `hl.dsp.window.float/resize`
//!   with a `window = "address:<addr>"` selector, the same dispatcher a
//!   Super+T bind uses; older hyprlang configs fall back to the legacy
//!   `togglefloating` / `resizewindowpixel` dispatchers by address.
//!   Never `pid:`: with the mini player open the process has two
//!   windows and Hyprland may pick the wrong one.
//! - The mini player is its own window with its own class
//!   ([`MINI_CLASS`]): `ctl float` / `ctl resize` skip it, and the mini
//!   player uses [`class_window`] / [`move_window`] to keep its top edge
//!   and remember where the user left it (Wayland clients cannot read
//!   or set their own position).
//! - The mini player strips its own frame ([`strip_frame`]: no border,
//!   shadow, blur or rounding) so it shows only the pill without a
//!   user window rule; a user rule can still override it.

/// Wayland app id (Hyprland class) of the mini player window.
pub const MINI_CLASS: &str = "yutu-mux-mini";
/// Wayland app id (Hyprland class) of the video picture-in-picture.
pub const PIP_CLASS: &str = "yutu-mux-video";

/// One Hyprland client (window) as `hyprctl clients -j` reports it.
#[derive(Debug, Clone, PartialEq)]
pub struct HyprWindow {
    pub address: String,
    pub floating: bool,
    /// Top-left corner in global layout coordinates.
    pub at: (i64, i64),
    pub size: (i64, i64),
}

/// True when running inside a Hyprland session.
pub fn available() -> bool {
    std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some_and(|v| !v.is_empty())
}

fn hyprctl(args: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new("hyprctl")
        .args(args)
        .output()
        .map_err(|e| format!("hyprctl unavailable: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    // `dispatch` prints `ok` on success and an error text otherwise.
    if !out.status.success() || (args.first() == Some(&"dispatch") && text != "ok") {
        return Err(format!("hyprctl {}: {text}", args.join(" ")));
    }
    Ok(text)
}

/// Pick this process's main window out of `hyprctl clients -j`
/// output (the mini player and picture-in-picture windows are skipped).
pub fn parse_window(clients_json: &str, pid: u32) -> Result<HyprWindow, String> {
    find_window(clients_json, |c| {
        c.get("pid").and_then(|p| p.as_u64()) == Some(u64::from(pid))
            && !matches!(
                c.get("class").and_then(|k| k.as_str()),
                Some(MINI_CLASS | PIP_CLASS)
            )
    })
    .ok_or_else(|| "no Hyprland window for this process".to_string())?
}

/// Pick this process's window with the given class.
pub fn parse_class_window(clients_json: &str, pid: u32, class: &str) -> Result<HyprWindow, String> {
    find_window(clients_json, |c| {
        c.get("pid").and_then(|p| p.as_u64()) == Some(u64::from(pid))
            && c.get("class").and_then(|k| k.as_str()) == Some(class)
    })
    .ok_or_else(|| format!("no Hyprland window with class {class}"))?
}

fn find_window(
    clients_json: &str,
    pick: impl Fn(&serde_json::Value) -> bool,
) -> Option<Result<HyprWindow, String>> {
    let v: serde_json::Value = match serde_json::from_str(clients_json) {
        Ok(v) => v,
        Err(e) => return Some(Err(format!("bad hyprctl json: {e}"))),
    };
    let c = v.as_array()?.iter().find(|c| pick(c))?;
    let pair = |key: &str| {
        c.get(key)
            .and_then(|s| s.as_array())
            .map(|s| {
                (
                    s.first().and_then(|x| x.as_i64()).unwrap_or(0),
                    s.get(1).and_then(|x| x.as_i64()).unwrap_or(0),
                )
            })
            .unwrap_or((0, 0))
    };
    Some(Ok(HyprWindow {
        address: match c.get("address").and_then(|a| a.as_str()) {
            Some(a) => a.to_string(),
            None => return Some(Err("window has no address".into())),
        },
        floating: c.get("floating").and_then(|f| f.as_bool()).unwrap_or(false),
        at: pair("at"),
        size: pair("size"),
    }))
}

/// This process's window with the given class (the mini player).
pub fn class_window(class: &str) -> Result<HyprWindow, String> {
    parse_class_window(&hyprctl(&["clients", "-j"])?, std::process::id(), class)
}

/// Wait (bounded) until this process's `class` window is mapped and,
/// with `size`, has that size; returns it as last seen.
pub fn wait_class_window(
    class: &str,
    size: Option<(i64, i64)>,
    timeout: std::time::Duration,
) -> Result<HyprWindow, String> {
    let until = std::time::Instant::now() + timeout;
    loop {
        let found = class_window(class);
        let done = match &found {
            // Fractional scales round the logical size: 1px slack.
            Ok(w) => {
                size.is_none_or(|s| w.size.0.abs_diff(s.0) <= 1 && w.size.1.abs_diff(s.1) <= 1)
            }
            Err(_) => false,
        };
        if done || std::time::Instant::now() >= until {
            return found;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
}

/// Lua expression for an absolute move of one window by address.
pub fn move_lua(address: &str, x: i64, y: i64) -> String {
    format!("hl.dsp.window.move({{ window = \"address:{address}\", x = {x}, y = {y} }})")
}

/// Lua expression focusing one window by address (switches to its
/// workspace when it sits on another one).
pub fn focus_lua(address: &str) -> String {
    format!("hl.dsp.focus({{ window = \"address:{address}\" }})")
}

/// Focus this process's main window. Hyprland ignores a client's own
/// activation request unless `misc:focus_on_activate` is on, so the
/// mini player's Open asks the compositor directly.
pub fn focus_main() -> Result<(), String> {
    let w = own_window()?;
    let target = format!("address:{}", w.address);
    dispatch(&focus_lua(&w.address), &["focuswindow", &target])
}

/// Move a window (by address) to an absolute layout position.
pub fn move_window(address: &str, x: i64, y: i64) -> Result<(), String> {
    let arg = format!("exact {x} {y},address:{address}");
    dispatch(&move_lua(address, x, y), &["movewindowpixel", &arg])
}

/// This process's window.
pub fn own_window() -> Result<HyprWindow, String> {
    parse_window(&hyprctl(&["clients", "-j"])?, std::process::id())
}

/// The window that had focus before this process's `class` window:
/// the lowest focus history entry other than that window (Hyprland
/// numbers the focused window 0, the one before it 1, ...).
pub fn parse_previous_focus(clients_json: &str, pid: u32, class: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(clients_json).ok()?;
    v.as_array()?
        .iter()
        .filter(|c| {
            !(c.get("pid").and_then(|p| p.as_u64()) == Some(u64::from(pid))
                && c.get("class").and_then(|k| k.as_str()) == Some(class))
        })
        .filter_map(|c| {
            let order = c.get("focusHistoryID").and_then(|f| f.as_i64())?;
            let address = c.get("address").and_then(|a| a.as_str())?;
            (order >= 0).then(|| (order, address.to_string()))
        })
        .min_by_key(|(order, _)| *order)
        .map(|(_, address)| address)
}

/// Address of the window focused before this process's `class`
/// window (read it before closing that window).
pub fn focus_before(class: &str) -> Result<Option<String>, String> {
    Ok(parse_previous_focus(
        &hyprctl(&["clients", "-j"])?,
        std::process::id(),
        class,
    ))
}

/// Once this process's `class` window is gone (bounded wait), give
/// focus back to `address`: Hyprland would otherwise focus whatever
/// it picks on close (often our main window).
pub fn focus_after_close(class: &str, address: &str) -> Result<(), String> {
    let until = std::time::Instant::now() + std::time::Duration::from_millis(1500);
    while class_window(class).is_ok() && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    let target = format!("address:{address}");
    dispatch(&focus_lua(address), &["focuswindow", &target])
}

/// Keep this process's `class` window at its aspect ratio while the
/// user resizes it (waits for it to map first).
pub fn keep_aspect(class: &str) -> Result<(), String> {
    let w = wait_class_window(class, None, std::time::Duration::from_secs(2))?;
    let target = format!("address:{}", w.address);
    dispatch(
        &set_prop_lua(&w.address, "keep_aspect_ratio", "1"),
        &["setprop", &target, "keep_aspect_ratio", "1"],
    )
}

/// Lua dispatch (current syntax) first, legacy dispatcher second.
fn dispatch(lua: &str, legacy: &[&str]) -> Result<(), String> {
    match hyprctl(&["dispatch", lua]) {
        Ok(_) => Ok(()),
        Err(lua_err) => {
            let mut args = vec!["dispatch"];
            args.extend_from_slice(legacy);
            hyprctl(&args).map(|_| ()).map_err(|_| lua_err)
        }
    }
}

/// Lua expression for a floating change on one window.
pub fn float_lua(address: &str, action: &str) -> String {
    format!("hl.dsp.window.float({{ window = \"address:{address}\", action = \"{action}\" }})")
}

/// Lua expression for an exact resize of one window.
pub fn resize_lua(address: &str, width: u32, height: u32) -> String {
    format!("hl.dsp.window.resize({{ window = \"address:{address}\", x = {width}, y = {height} }})")
}

/// Lua expression setting one window property by address.
pub fn set_prop_lua(address: &str, prop: &str, value: &str) -> String {
    format!(
        "hl.dsp.window.set_prop({{ prop = \"{prop}\", value = \"{value}\", window = \"address:{address}\" }})"
    )
}

/// Window properties that frame a window: the transparent mini window
/// would otherwise show a bordered, shadowed, blurred box around the
/// pill.
pub const FRAMELESS_PROPS: &[(&str, &str)] = &[
    ("border_size", "0"),
    ("no_shadow", "1"),
    ("no_blur", "1"),
    ("rounding", "0"),
];

/// Remove the compositor frame (border, shadow, blur, rounding) from
/// one window by address. Every property is tried; the first error is
/// returned.
pub fn strip_frame(address: &str) -> Result<(), String> {
    let target = format!("address:{address}");
    let mut first_err = None;
    for (prop, value) in FRAMELESS_PROPS {
        if let Err(e) = dispatch(
            &set_prop_lua(address, prop, value),
            &["setprop", &target, prop, value],
        ) {
            first_err.get_or_insert(e);
        }
    }
    first_err.map_or(Ok(()), Err)
}

/// Set (or with `None` toggle) floating; returns the new floating state.
pub fn set_floating(want: Option<bool>) -> Result<bool, String> {
    let w = own_window()?;
    if want == Some(w.floating) {
        return Ok(w.floating);
    }
    let action = match want {
        Some(true) => "on",
        Some(false) => "off",
        None => "toggle",
    };
    let target = format!("address:{}", w.address);
    dispatch(&float_lua(&w.address, action), &["togglefloating", &target])?;
    Ok(!w.floating)
}

/// Resize this process's window (logical px). Tiled windows refuse:
/// the layout owns their size.
pub fn resize(width: u32, height: u32) -> Result<HyprWindow, String> {
    let w = own_window()?;
    if !w.floating {
        return Err(
            "the window is tiled in Hyprland: run `ctl float on` (or Super+T) first".into(),
        );
    }
    let arg = format!("exact {width} {height},address:{}", w.address);
    dispatch(
        &resize_lua(&w.address, width, height),
        &["resizewindowpixel", &arg],
    )?;
    own_window()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLIENTS: &str = r#"[
        {"address":"0x1","pid":10,"floating":false,"size":[800,600]},
        {"address":"0x3","pid":42,"class":"yutu-mux-mini","floating":true,
         "at":[1500,60],"size":[380,112]},
        {"address":"0x2","pid":42,"class":"yutu-mux","floating":true,
         "at":[0,0],"size":[1280,720]}
    ]"#;

    #[test]
    fn finds_own_window_by_pid() {
        let w = parse_window(CLIENTS, 42).unwrap();
        assert_eq!(w.address, "0x2");
        assert!(w.floating);
        assert_eq!(w.size, (1280, 720));
        assert!(parse_window(CLIENTS, 7).is_err());
        assert!(parse_window("nope", 42).is_err());
    }

    #[test]
    fn previous_focus_skips_the_closing_window() {
        let clients = r#"[
            {"address":"0xa","pid":42,"class":"yutu-mux-video","focusHistoryID":0},
            {"address":"0xb","pid":42,"class":"yutu-mux","focusHistoryID":2},
            {"address":"0xc","pid":9,"class":"browser","focusHistoryID":1},
            {"address":"0xd","pid":9,"class":"hidden","focusHistoryID":-1}
        ]"#;
        // The browser had focus before the PiP, not our main window.
        assert_eq!(
            parse_previous_focus(clients, 42, PIP_CLASS).as_deref(),
            Some("0xc")
        );
        // Another process's window of that class is not ours to skip.
        assert_eq!(
            parse_previous_focus(clients, 7, PIP_CLASS).as_deref(),
            Some("0xa")
        );
        assert_eq!(parse_previous_focus("nope", 42, PIP_CLASS), None);
    }

    #[test]
    fn main_window_skips_the_pip() {
        let clients = r#"[
            {"address":"0xa","pid":42,"class":"yutu-mux-video","floating":true},
            {"address":"0xb","pid":42,"class":"yutu-mux","floating":false}
        ]"#;
        assert_eq!(parse_window(clients, 42).unwrap().address, "0xb");
    }

    #[test]
    fn mini_window_is_found_by_class_and_skipped_for_main() {
        let m = parse_class_window(CLIENTS, 42, MINI_CLASS).unwrap();
        assert_eq!(m.address, "0x3");
        assert_eq!(m.at, (1500, 60));
        assert_eq!(m.size, (380, 112));
        assert!(parse_class_window(CLIENTS, 10, MINI_CLASS).is_err());
        assert_eq!(
            focus_lua("0x2"),
            r#"hl.dsp.focus({ window = "address:0x2" })"#
        );
        assert_eq!(
            move_lua("0x3", 10, 20),
            r#"hl.dsp.window.move({ window = "address:0x3", x = 10, y = 20 })"#
        );
    }

    #[test]
    fn lua_dispatchers_target_one_window_by_address() {
        assert_eq!(
            float_lua("0x2", "on"),
            r#"hl.dsp.window.float({ window = "address:0x2", action = "on" })"#
        );
        assert_eq!(
            resize_lua("0x2", 900, 700),
            r#"hl.dsp.window.resize({ window = "address:0x2", x = 900, y = 700 })"#
        );
    }

    #[test]
    fn frame_props_go_to_one_window_by_address() {
        assert_eq!(
            set_prop_lua("0x3", "border_size", "0"),
            r#"hl.dsp.window.set_prop({ prop = "border_size", value = "0", window = "address:0x3" })"#
        );
        let props: Vec<_> = FRAMELESS_PROPS.iter().map(|(p, _)| *p).collect();
        assert_eq!(props, ["border_size", "no_shadow", "no_blur", "rounding"]);
    }
}
