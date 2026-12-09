//! Parse markdown text.
//!
//! Needs the `markdown` feature to be enabled.
//!
//! # Examples
//!
//! ```rust
//! use cursive_core::utils::markup::markdown;
//! use cursive_core::views::TextView;
//!
//! let content = markdown::parse(
//!     "# Groceries
//!
//! Get *fresh* bread, and:
//!
//! * milk
//! * eggs",
//! );
//! let text: String = content.spans().map(|span| span.content).collect();
//! assert_eq!(
//!     text,
//!     "# Groceries\n\nGet fresh bread, and:\n\n- milk\n- eggs"
//! );
//!
//! let view = TextView::new(content);
//! ```
#![cfg(feature = "markdown")]
#![cfg_attr(feature = "doc-cfg", doc(cfg(feature = "markdown")))]

use std::borrow::Cow;
use std::collections::VecDeque;

use crate::style::{Effect, EffectStatus, Style};
use crate::utils::markup::{StyledIndexedSpan, StyledString};
use crate::utils::span::IndexedCow;

use pulldown_cmark::{self, CowStr, Event, LinkType, Tag, TagEnd};
use unicode_width::UnicodeWidthStr;

/// Newlines between two lines of a block.
const LINE_GAP: usize = 1;

/// Newlines between two blocks: they leave a blank line.
const BLOCK_GAP: usize = 2;

/// Parses the given string as markdown text.
pub fn parse<S>(input: S) -> StyledString
where
    S: Into<String>,
{
    let input = input.into();

    let spans = parse_spans(&input);

    StyledString::with_spans(input, spans)
}

// Convert a CowStr from pulldown into a regular Cow<str>
// We lose the inline optimization, but oh well.
fn cowvert(cow: CowStr) -> Cow<str> {
    match cow {
        CowStr::Borrowed(text) => Cow::Borrowed(text),
        CowStr::Boxed(text) => Cow::Owned(text.into()),
        CowStr::Inlined(text) => Cow::Owned(text.to_string()),
    }
}

/// Style with `effect` on.
///
/// Unlike `Style::from(effect)`, it does not turn the effect off when nested in a style that has
/// it already, as for bold text in a heading.
fn style_on(effect: Effect) -> Style {
    let mut style = Style::none();
    style.effects.statuses[effect] = EffectStatus::On;
    style
}

/// A blockquote or a list item: it starts each of its lines with a prefix.
struct Container {
    kind: ContainerKind,
    /// Prefix of the first line.
    marker: String,
    /// Prefix of the next lines.
    indent: String,
    /// Was its first line written already?
    has_content: bool,
}

enum ContainerKind {
    Quote,
    Item,
}

impl Container {
    fn quote() -> Self {
        Container {
            kind: ContainerKind::Quote,
            marker: "> ".into(),
            indent: "> ".into(),
            has_content: false,
        }
    }

    fn item(marker: String) -> Self {
        Container {
            kind: ContainerKind::Item,
            indent: " ".repeat(marker.width()),
            marker,
            has_content: false,
        }
    }
}

/// A list around the current position.
struct List {
    kind: ListKind,
    /// Are its items separated by blank lines?
    is_loose: bool,
}

enum ListKind {
    Bullet,
    Ordered { next_number: u64 },
}

/// What to do with the newlines in a text.
#[derive(Clone, Copy)]
enum Newlines {
    /// Start a new line, as in a code block.
    Keep,
    /// Replace them with spaces, as in a paragraph.
    Join,
}

/// Iterator that parses a markdown text and outputs styled spans.
pub struct Parser<'a> {
    stack: Vec<Style>,
    input: &'a str,
    parser: pulldown_cmark::Parser<'a>,
    /// Spans to return before parsing more events.
    ready: VecDeque<StyledIndexedSpan>,
    /// Newlines to write before the next content.
    ///
    /// They are dropped at the end of the text.
    pending_newlines: usize,
    /// Was any content written already?
    has_content: bool,
    /// Is the current position in a code block?
    is_in_code_block: bool,
    /// Blockquotes and list items around the current position, outermost first.
    containers: Vec<Container>,
    /// Lists around the current position, outermost first.
    lists: Vec<List>,
    /// URL to write after the text of each link around the current position.
    ///
    /// `None` when the text already shows it, as in `<https://example.com>`.
    links: Vec<Option<CowStr<'a>>>,
}

impl<'a> Parser<'a> {
    /// Creates a new parser with the given input text.
    pub fn new(input: &'a str) -> Self {
        Parser {
            input,
            parser: pulldown_cmark::Parser::new(input),
            stack: Vec::new(),
            ready: VecDeque::new(),
            pending_newlines: 0,
            has_content: false,
            is_in_code_block: false,
            containers: Vec::new(),
            lists: Vec::new(),
            links: Vec::new(),
        }
    }

    fn handle(&mut self, event: Event<'a>) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Rule => {
                self.break_lines(LINE_GAP);
                self.push_literal("---".into());
                self.break_lines(self.block_gap());
            }
            Event::SoftBreak => self.push_literal(" ".into()),
            Event::HardBreak => self.break_lines(LINE_GAP),
            Event::Text(text) if self.is_in_code_block => self.push_text(text, Newlines::Keep),
            Event::Html(text) => self.push_text(text, Newlines::Keep),
            // Treat all other text the same
            Event::FootnoteReference(text)
            | Event::InlineHtml(text)
            | Event::Text(text)
            | Event::Code(text)
            | Event::InlineMath(text)
            | Event::DisplayMath(text) => self.push_text(text, Newlines::Join),
            Event::TaskListMarker(checked) => {
                let mark = if checked { "[x]" } else { "[ ]" };
                self.push_literal(mark.into());
            }
        }
    }

    fn start(&mut self, tag: Tag<'a>) {
        match tag {
            Tag::Paragraph => {
                // Only the items of loose lists hold paragraphs.
                if let (
                    Some(Container {
                        kind: ContainerKind::Item,
                        ..
                    }),
                    Some(list),
                ) = (self.containers.last(), self.lists.last_mut())
                {
                    list.is_loose = true;
                    self.break_lines(BLOCK_GAP);
                }
                self.break_lines(LINE_GAP);
            }
            Tag::HtmlBlock => self.break_lines(LINE_GAP),
            Tag::Heading { level, .. } => {
                self.break_lines(LINE_GAP);
                self.stack.push(style_on(Effect::Bold));
                self.push_literal(format!("{} ", heading(level as usize)));
            }
            Tag::BlockQuote(_) => {
                self.break_lines(LINE_GAP);
                self.containers.push(Container::quote());
                self.stack.push(style_on(Effect::Italic));
            }
            Tag::CodeBlock(_) => {
                self.break_lines(LINE_GAP);
                self.push_literal("```".into());
                self.break_lines(LINE_GAP);
                self.is_in_code_block = true;
            }
            Tag::List(first_number) => {
                self.break_lines(LINE_GAP);
                let kind = match first_number {
                    Some(next_number) => ListKind::Ordered { next_number },
                    None => ListKind::Bullet,
                };
                self.lists.push(List {
                    kind,
                    is_loose: false,
                });
            }
            Tag::Item => {
                self.break_lines(LINE_GAP);
                let marker = match self.lists.last_mut().map(|list| &mut list.kind) {
                    Some(ListKind::Ordered { next_number }) => {
                        let marker = format!("{next_number}. ");
                        *next_number += 1;
                        marker
                    }
                    Some(ListKind::Bullet) | None => "- ".into(),
                };
                self.containers.push(Container::item(marker));
            }
            Tag::Emphasis => self.stack.push(style_on(Effect::Italic)),
            Tag::Strong => self.stack.push(style_on(Effect::Bold)),
            Tag::Link {
                link_type,
                dest_url,
                ..
            } => {
                let url = match link_type {
                    LinkType::Autolink | LinkType::Email => None,
                    _ if dest_url.is_empty() => None,
                    _ => Some(dest_url),
                };
                self.links.push(url);
            }
            _ => (),
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::HtmlBlock => self.break_lines(self.block_gap()),
            TagEnd::Heading(_) => {
                self.stack.pop().unwrap();
                self.break_lines(self.block_gap());
            }
            TagEnd::BlockQuote(_) => {
                self.stack.pop().unwrap();
                self.containers.pop().unwrap();
                self.end_container(self.block_gap());
            }
            TagEnd::CodeBlock => {
                self.is_in_code_block = false;
                self.break_lines(LINE_GAP);
                self.push_literal("```".into());
                self.break_lines(self.block_gap());
            }
            TagEnd::List(_) => {
                self.lists.pop().unwrap();
                self.end_container(self.block_gap());
            }
            TagEnd::Item => {
                let item = self.containers.last_mut().unwrap();
                if !item.has_content {
                    // Write the marker of an empty item, without its trailing space.
                    item.marker.truncate(item.marker.trim_end().len());
                    self.start_content();
                }
                self.containers.pop().unwrap();
                let gap = match self.lists.last() {
                    Some(List { is_loose: true, .. }) => BLOCK_GAP,
                    _ => LINE_GAP,
                };
                self.end_container(gap);
            }
            TagEnd::Emphasis | TagEnd::Strong => {
                self.stack.pop().unwrap();
            }
            TagEnd::Link => {
                if let Some(url) = self.links.pop().unwrap() {
                    self.push_literal(format!(" ({url})"));
                }
            }
            _ => (),
        }
    }

    /// Newlines after a block that ends at the current position.
    ///
    /// The blocks in an item of a tight list are not separated by blank lines.
    fn block_gap(&self) -> usize {
        match (self.containers.last(), self.lists.last()) {
            (
                Some(Container {
                    kind: ContainerKind::Item,
                    ..
                }),
                Some(List {
                    is_loose: false, ..
                }),
            ) => LINE_GAP,
            _ => BLOCK_GAP,
        }
    }

    /// Makes the next content start at least `newlines` lines below the current one.
    fn break_lines(&mut self, newlines: usize) {
        self.pending_newlines = self.pending_newlines.max(newlines);
    }

    /// Makes the next content start `newlines` lines below a container that just ended.
    ///
    /// This replaces the gap that the last block in the container asked for.
    fn end_container(&mut self, newlines: usize) {
        self.pending_newlines = newlines;
    }

    /// Writes text, which can span several lines.
    fn push_text(&mut self, text: CowStr<'a>, newlines: Newlines) {
        let text = cowvert(text);
        for (i, line) in text.split('\n').enumerate() {
            if i > 0 {
                match newlines {
                    Newlines::Keep => self.pending_newlines += 1,
                    Newlines::Join => self.push_literal(" ".into()),
                }
            }
            if line.is_empty() {
                continue;
            }
            self.start_content();
            // Pulldown can borrow text that is not in the input, like the indentation of an HTML
            // block.
            let content = IndexedCow::try_from_str(line, self.input)
                .unwrap_or_else(|| IndexedCow::Owned(line.to_owned()));
            self.ready.push_back(StyledIndexedSpan {
                content,
                attr: Style::merge(&self.stack),
                width: line.width(),
            });
        }
    }

    /// Writes text that is not in the input, such as a heading marker.
    fn push_literal(&mut self, text: String) {
        self.start_content();
        self.ready.push_back(StyledIndexedSpan::simple_owned(
            text,
            Style::merge(&self.stack),
        ));
    }

    /// Writes the pending newlines and the prefix of the new line, if content starts a line.
    fn start_content(&mut self) {
        let newlines = std::mem::take(&mut self.pending_newlines);
        if self.has_content && newlines == 0 {
            return;
        }

        let mut gap = String::new();
        if self.has_content {
            let blank_line = self.blank_line_prefix();
            for _ in 1..newlines {
                gap.push('\n');
                gap.push_str(&blank_line);
            }
            gap.push('\n');
        }
        gap.push_str(&self.line_prefix());
        self.has_content = true;
        for container in &mut self.containers {
            container.has_content = true;
        }

        if !gap.is_empty() {
            self.ready
                .push_back(StyledIndexedSpan::simple_owned(gap, Style::none()));
        }
    }

    /// Prefix of a blank line inside the current containers.
    ///
    /// Containers that have not started yet are left out.
    fn blank_line_prefix(&self) -> String {
        let prefix: String = self
            .containers
            .iter()
            .filter(|container| container.has_content)
            .map(|container| container.indent.as_str())
            .collect();
        prefix.trim_end().to_string()
    }

    /// Prefix of a new line: the marker of containers that start on it, and the indent of others.
    fn line_prefix(&self) -> String {
        self.containers
            .iter()
            .map(|container| {
                if container.has_content {
                    container.indent.as_str()
                } else {
                    container.marker.as_str()
                }
            })
            .collect()
    }
}

fn heading(level: usize) -> &'static str {
    &"##########"[..level]
}

impl Iterator for Parser<'_> {
    type Item = StyledIndexedSpan;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(span) = self.ready.pop_front() {
                return Some(span);
            }
            let event = self.parser.next()?;
            self.handle(event);
        }
    }
}

/// Parse the given markdown text into a list of spans.
///
/// This is a shortcut for `Parser::new(input).collect()`.
pub fn parse_spans(input: &str) -> Vec<StyledIndexedSpan> {
    Parser::new(input).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::ConcreteEffects;

    /// Returns the text of the parsed `input`, without styles.
    fn text(input: &str) -> String {
        parse(input).spans().map(|span| span.content).collect()
    }

    /// Does `text`, in the parsed `input`, have `effect`?
    fn has_effect(input: &str, text: &str, effect: Effect) -> bool {
        let parsed = parse(input);
        let span = parsed
            .spans()
            .find(|span| span.content.contains(text))
            .unwrap_or_else(|| panic!("{text:?} is not in the parsed {input:?}"));
        span.attr
            .effects
            .resolve(ConcreteEffects::empty())
            .contains(effect)
    }

    #[test]
    fn emphasis_is_italic_and_strong_is_bold() {
        let input = "Plain, *emphasis* and __strong__";
        assert!(has_effect(input, "emphasis", Effect::Italic));
        assert!(has_effect(input, "strong", Effect::Bold));
        assert!(!has_effect(input, "Plain", Effect::Italic));
        assert!(!has_effect(input, "Plain", Effect::Bold));
    }

    #[test]
    fn headings_are_bold() {
        let input = "# Title with **strong** text\n\nBody";
        assert!(has_effect(input, "Title", Effect::Bold));
        assert!(has_effect(input, "strong", Effect::Bold));
        assert!(!has_effect(input, "Body", Effect::Bold));
    }

    #[test]
    fn quotes_are_italic() {
        let input = "> Quote with *emphasis*\n\nBody";
        assert!(has_effect(input, "Quote", Effect::Italic));
        assert!(has_effect(input, "emphasis", Effect::Italic));
        assert!(!has_effect(input, "Body", Effect::Italic));
    }

    #[test]
    fn paragraphs_join_lines() {
        assert_eq!(
            text("One\ntwo  \nthree <span\nclass=\"x\">"),
            "One two\nthree <span class=\"x\">"
        );
    }

    #[test]
    fn blocks_are_separated_by_a_blank_line() {
        assert_eq!(
            text("Para\n# Heading\n> Quote\n\n```\ncode\n```\n---\n- item\n\nPara"),
            "Para\n\n# Heading\n\n> Quote\n\n```\ncode\n```\n\n---\n\n- item\n\nPara"
        );
    }

    #[test]
    fn output_has_no_outer_blank_lines() {
        for input in ["> Quote\n\n```\ncode\n```\n", "\n\n# Title\n\n- item\n\n"] {
            let text = text(input);
            assert!(!text.starts_with('\n') && !text.ends_with('\n'), "{text:?}");
        }
    }

    #[test]
    fn quotes_mark_each_line() {
        assert_eq!(
            text("> First\n> paragraph.\n>\n> Second."),
            "> First paragraph.\n>\n> Second."
        );
    }

    #[test]
    fn code_blocks_keep_lines() {
        let input = "```\nfn main() {\n\n}\n```";
        assert_eq!(text(input), input);
    }

    #[test]
    fn lists_show_markers() {
        assert_eq!(
            text("* a\n* b\n\n9. nine\n9. ten"),
            "- a\n- b\n\n9. nine\n10. ten"
        );
    }

    #[test]
    fn empty_items_show_markers() {
        for input in ["-\n- a", "1.\n2. b"] {
            assert_eq!(text(input), input);
        }
    }

    #[test]
    fn tight_lists_have_no_blank_lines() {
        let input = "- a\n  > quote\n- # heading\n- ```\n  code\n  ```\n- b\n  - nested\n- c";
        assert_eq!(text(input), input);
    }

    #[test]
    fn loose_lists_have_blank_lines() {
        for input in [
            "- - nested\n\n- a\n\n  more\n\n- b",
            "- a\n\n- - nested\n\n- ```\n  code\n  ```",
        ] {
            assert_eq!(text(input), input);
        }
    }

    #[test]
    fn nested_blocks_keep_prefixes() {
        let input = "- item\n\n  > quote\n\n  ```\n  code\n  ```\n\n> - in quote\n>   1. nested";
        assert_eq!(text(input), input);
        assert_eq!(
            text("> ```\n> a\n>\n> b\n> ```"),
            "> ```\n> a\n>\n> b\n> ```"
        );
    }

    #[test]
    fn links_show_urls() {
        assert_eq!(
            text(
                "[text](https://a.org \"Title\") [ref][r] [r][] [r] <https://auto.org> \
                <me@x.org> [empty]()\n\n[r]: https://r.org"
            ),
            "text (https://a.org) ref (https://r.org) r (https://r.org) r (https://r.org) \
            https://auto.org me@x.org empty"
        );
    }

    #[test]
    fn indented_html_and_code_render() {
        assert_eq!(text("  <div>)"), "  <div>)");
        assert_eq!(text(">\t\tcode"), "> ```\n>   code\n> ```");
    }
}
