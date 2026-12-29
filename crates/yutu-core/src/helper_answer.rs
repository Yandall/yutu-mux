//! What the `yutu-mux-login` helper says when it is done: one JSON object
//! on the last line of its stdout, told apart by `result` (the list is in
//! `src/login/main.rs`).

use serde_json::Value;

/// The helper's answer.
pub(crate) struct HelperAnswer(Value);

impl HelperAnswer {
    /// Read it from the helper's whole stdout. `None` when there is none:
    /// a crash, or a write cut off at `cap` bytes.
    pub(crate) fn read(stdout: &[u8], cap: u64) -> Option<Self> {
        if stdout.len() as u64 >= cap {
            return None;
        }
        // Libraries may print their own lines first.
        let last = stdout.trim_ascii_end().rsplit(|&b| b == b'\n').next()?;
        let answer: Value = serde_json::from_slice(last).ok()?;
        answer["result"].is_string().then_some(Self(answer))
    }

    pub(crate) fn result(&self) -> &str {
        self.0["result"].as_str().unwrap_or_default()
    }

    /// A text field, trimmed; `None` when missing or empty.
    pub(crate) fn text(&self, field: &str) -> Option<&str> {
        let text = self.0[field].as_str()?.trim();
        (!text.is_empty()).then_some(text)
    }

    /// The reason of an `error` answer.
    pub(crate) fn why(&self) -> String {
        self.text("why").unwrap_or("no reason given").to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_last_line_only() {
        let out =
            b"Gtk warning\n{\"result\":\"old\"}\n{\"result\":\"closed\",\"why\":\" x \"}\r\n\n";
        let answer = HelperAnswer::read(out, 1024).unwrap();
        assert_eq!(answer.result(), "closed");
        assert_eq!(answer.text("why"), Some("x"));
        assert_eq!(answer.text("token"), None);
    }

    #[test]
    fn no_answer_in_junk_or_cut_off_output() {
        for out in [
            &b""[..],
            b"\n",
            b"closed",
            b"{\"result\":",
            b"{}",
            b"[1]",
            b"\xff\xfe",
        ] {
            assert!(HelperAnswer::read(out, 1024).is_none(), "{out:?}");
        }
        let out = b"{\"result\":\"closed\"}";
        assert!(HelperAnswer::read(out, out.len() as u64).is_none());
    }
}
