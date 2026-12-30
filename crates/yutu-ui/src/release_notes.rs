//! Release notes in the update dialog: Markdown drawn with the app's
//! own fonts and theme tokens.

use super::*;
use iced::widget::markdown::{self, HeadingLevel, Item, Settings, Style, Text, Viewer};

/// Body text size of the notes.
const NOTES_SIZE: f32 = 13.0;

/// Parsed release notes as one column.
pub(crate) fn view(items: &[Item]) -> iced::Element<'_, Message> {
    let style = Style {
        font: body_font(),
        inline_code_highlight: markdown::Highlight {
            background: tk().surface_hover.into(),
            border: iced::border::rounded(4),
        },
        // Drawn over the neighbors (it takes no room in the line).
        inline_code_padding: iced::Padding::from([0, 1]),
        inline_code_color: tk().text,
        inline_code_font: body_font(),
        code_block_font: body_font(),
        link_color: tk().accent,
    };
    let settings = Settings {
        h1_size: SECTION_TITLE.into(),
        h2_size: 16.0.into(),
        h3_size: 15.0.into(),
        h4_size: 14.0.into(),
        h5_size: NOTES_SIZE.into(),
        h6_size: NOTES_SIZE.into(),
        code_size: NOTES_SIZE.into(),
        spacing: 10.0.into(),
        ..Settings::with_text_size(NOTES_SIZE, style)
    };
    markdown::view_with(items, settings, &NotesViewer)
}

/// What a click on a link in the notes does: web links open, anything
/// else (a relative path, another scheme) is ignored.
fn link_message(url: String) -> Message {
    if url.starts_with("https://") || url.starts_with("http://") {
        Message::OpenUrl(url)
    } else {
        Message::NoOp
    }
}

struct NotesViewer;

impl<'a> Viewer<'a, Message> for NotesViewer {
    fn on_link_click(url: String) -> Message {
        link_message(url)
    }

    /// iced's heading in the bold font (it only makes them larger).
    fn heading(
        &self,
        mut settings: Settings,
        level: &'a HeadingLevel,
        text: &'a Text,
        index: usize,
    ) -> iced::Element<'a, Message> {
        settings.style.font = bold_font();
        markdown::heading(settings, level, text, index, link_message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changelog_markdown_becomes_headings_and_lists() {
        let items: Vec<Item> =
            markdown::parse("### Added\n\n- One that\n  wraps (`ctl x`).\n- Two\n\n### Fixed\n")
                .collect();
        assert!(matches!(items[0], Item::Heading(HeadingLevel::H3, _)));
        let Item::List { bullets, .. } = &items[1] else {
            panic!("expected a list, got {:?}", items[1]);
        };
        assert_eq!(bullets.len(), 2);
        assert!(matches!(items[2], Item::Heading(..)));
    }

    #[test]
    fn only_web_links_open() {
        assert!(matches!(
            link_message("https://example.test".into()),
            Message::OpenUrl(_)
        ));
        assert!(matches!(
            link_message("file:///etc/passwd".into()),
            Message::NoOp
        ));
    }
}
