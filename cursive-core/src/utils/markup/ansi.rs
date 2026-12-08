//! Parse text with ANSI color codes.
//!
//! Needs the `ansi` feature to be enabled.
#![cfg(feature = "ansi")]
#![cfg_attr(feature = "doc-cfg", doc(cfg(feature = "ansi")))]

use crate::style::{BaseColor, Color, Effect, Style};
use crate::utils::markup::{StyledIndexedSpan, StyledString};
use crate::utils::span::IndexedCow;

use unicode_width::UnicodeWidthStr;

/// Parses the given text with ANSI codes.
pub fn parse<S>(input: S) -> StyledString
where
    S: Into<String>,
{
    let input = input.into();

    let spans = Parser::new(&input).collect();

    StyledString::with_spans(input, spans)
}

/// Parses the given text with ANSI codes, using the given starting style.
///
/// Useful if you need to parse something in the middle of a large text.
///
/// Returns the parsed string, and the ending style.
pub fn parse_with_starting_style<S>(current_style: Style, input: S) -> (StyledString, Style)
where
    S: Into<String>,
{
    let input = input.into();

    let mut parser = Parser::with_starting_style(current_style, &input);
    let spans = (&mut parser).collect();
    let ending_style = parser.current_style();

    (StyledString::with_spans(input, spans), ending_style)
}

/// Parses the given string as text with ANSI color codes.
pub struct Parser<'a> {
    input: &'a str,
    current_style: Style,
    parser: vte::Parser,
    /// Byte offset of the next byte to feed to `parser`.
    position: usize,
    /// Graphics mode sequence to apply before reading further.
    ///
    /// Set when a sequence ends a text block that was not returned yet.
    pending_sequence: Option<Vec<u8>>,
}

/// Collects what `vte` reports while the input is fed to it.
#[derive(Default)]
struct Performer {
    /// Byte offset of the end of the byte currently being fed.
    position: usize,
    /// Byte range of the text read since the last escape sequence.
    text: Option<(usize, usize)>,
    /// Set when an escape sequence was completed.
    escape: bool,
    /// Parameters of a completed graphics mode (`CSI ... m`) sequence.
    sequence: Option<Vec<u8>>,
}

impl Performer {
    fn add_text(&mut self, len: usize) {
        let end = self.position;
        let start = end - len;
        let text = self.text.get_or_insert((start, end));
        text.1 = end;
    }
}

impl vte::Perform for Performer {
    fn print(&mut self, c: char) {
        self.add_text(c.len_utf8());
    }

    fn execute(&mut self, _byte: u8) {
        // Control characters like `\n` or `\t` are kept in the text.
        self.add_text(1);
    }

    fn csi_dispatch(
        &mut self,
        params: &vte::Params,
        _intermediates: &[u8],
        ignore: bool,
        action: char,
    ) {
        self.escape = true;
        if action == 'm' && !ignore {
            let mut bytes: Vec<u8> = params
                .iter()
                .flatten()
                .map(|&param| u8::try_from(param).unwrap_or(u8::MAX))
                .collect();
            if bytes.is_empty() {
                // `CSI m` is the same as `CSI 0 m`.
                bytes.push(0);
            }
            self.sequence = Some(bytes);
        }
    }

    fn esc_dispatch(&mut self, _intermediates: &[u8], _ignore: bool, _byte: u8) {
        self.escape = true;
    }

    fn osc_dispatch(&mut self, _params: &[&[u8]], _bell_terminated: bool) {
        self.escape = true;
    }

    fn hook(&mut self, _params: &vte::Params, _intermediates: &[u8], _ignore: bool, _action: char) {
        self.escape = true;
    }
}

fn parse_color(mut bytes: impl Iterator<Item = u8>) -> Option<Color> {
    Some(match bytes.next()? {
        5 => {
            let color = bytes.next()?;
            Color::from_256colors(color)
        }
        2 => {
            let r = bytes.next()?;
            let g = bytes.next()?;
            let b = bytes.next()?;
            Color::Rgb(r, g, b)
        }
        _ => {
            // ???
            return None;
        }
    })
}

impl<'a> Parser<'a> {
    /// Creates a new parser with the given input text.
    pub fn new(input: &'a str) -> Self {
        Self::with_starting_style(Style::default(), input)
    }

    /// Returns the current style.
    pub fn current_style(&self) -> Style {
        self.current_style
    }

    /// Creates a new parser with the given input text,
    /// using the given initial style.
    ///
    /// Useful if you need to parse something in the middle of a large text.
    pub fn with_starting_style(current_style: Style, input: &'a str) -> Self {
        Parser {
            input,
            current_style,
            parser: vte::Parser::new(),
            position: 0,
            pending_sequence: None,
        }
    }

    fn text_span(&self, (start, end): (usize, usize)) -> StyledIndexedSpan {
        let text = &self.input[start..end];
        StyledIndexedSpan {
            content: IndexedCow::from_str(text, self.input),
            attr: self.current_style,
            width: text.width(),
        }
    }

    fn parse_sequence(&mut self, seq: &[u8]) -> Option<()> {
        let mut bytes = seq.iter().copied();
        loop {
            let byte = bytes.next()?;

            match byte {
                0 => self.current_style = Style::default(),
                1 => {
                    self.current_style.effects.insert(Effect::Bold);
                    self.current_style.effects.remove(Effect::Dim);
                }
                2 => {
                    self.current_style.effects.insert(Effect::Dim);
                    self.current_style.effects.remove(Effect::Bold);
                }
                22 => {
                    self.current_style.effects.remove(Effect::Dim);
                    self.current_style.effects.remove(Effect::Bold);
                }
                3 => {
                    self.current_style.effects.insert(Effect::Italic);
                }
                23 => {
                    self.current_style.effects.remove(Effect::Italic);
                }
                4 => {
                    self.current_style.effects.insert(Effect::Underline);
                }
                24 => {
                    self.current_style.effects.remove(Effect::Underline);
                }
                5 | 6 => {
                    // Technically 6 is rapid blink...
                    self.current_style.effects.insert(Effect::Blink);
                }
                25 => {
                    // Technically 6 is rapid blink...
                    self.current_style.effects.remove(Effect::Blink);
                }
                7 => {
                    self.current_style.effects.insert(Effect::Reverse);
                }
                27 => {
                    self.current_style.effects.remove(Effect::Reverse);
                }
                9 => {
                    self.current_style.effects.insert(Effect::Strikethrough);
                }
                29 => {
                    self.current_style.effects.remove(Effect::Strikethrough);
                }
                30..=37 => {
                    self.current_style.color.front = BaseColor::from(byte - 30).dark().into();
                }
                38 => {
                    self.current_style.color.front = parse_color(&mut bytes)?.into();
                }
                39 => {
                    self.current_style.color.front = Color::TerminalDefault.into();
                }
                40..=47 => {
                    self.current_style.color.back = BaseColor::from(byte - 40).dark().into();
                }
                48 => {
                    self.current_style.color.back = parse_color(&mut bytes)?.into();
                }
                49 => {
                    self.current_style.color.back = Color::TerminalDefault.into();
                }
                58 => {
                    // Set underline color.
                    // Not implemented, but consumes the rest
                    parse_color(&mut bytes)?;
                }
                90..=97 => {
                    self.current_style.color.front = BaseColor::from(byte - 90).light().into();
                }
                100..=107 => {
                    self.current_style.color.back = BaseColor::from(byte - 100).light().into();
                }
                _ => (),
            }
        }
    }
}

impl Iterator for Parser<'_> {
    type Item = StyledIndexedSpan;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(sequence) = self.pending_sequence.take() {
            self.parse_sequence(&sequence);
        }

        let mut performer = Performer::default();
        let bytes = self.input.as_bytes();

        while self.position < bytes.len() {
            let byte = self.position;
            self.position += 1;
            performer.position = self.position;
            self.parser
                .advance(&mut performer, &bytes[byte..self.position]);

            if !performer.escape {
                continue;
            }
            performer.escape = false;

            let sequence = performer.sequence.take();
            match performer.text.take() {
                Some(text) => {
                    // Return the text with the style it was written in,
                    // and apply the new style on the next call.
                    self.pending_sequence = sequence;
                    return Some(self.text_span(text));
                }
                None => {
                    if let Some(sequence) = sequence {
                        self.parse_sequence(&sequence);
                    }
                }
            }
        }

        performer.text.map(|text| self.text_span(text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spans(input: &str) -> Vec<(String, Style)> {
        parse(input)
            .spans()
            .map(|span| (span.content.to_string(), *span.attr))
            .collect()
    }

    fn style(front: Option<Color>, back: Option<Color>) -> Style {
        let mut style = Style::default();
        if let Some(front) = front {
            style.color.front = front.into();
        }
        if let Some(back) = back {
            style.color.back = back.into();
        }
        style
    }

    #[test]
    fn plain_text() {
        assert_eq!(
            spans("hello\nworld"),
            vec![("hello\nworld".into(), Style::default())]
        );
    }

    #[test]
    fn simple_colors() {
        assert_eq!(
            spans("a\x1b[31mb\x1b[0mc"),
            vec![
                ("a".into(), Style::default()),
                ("b".into(), style(Some(BaseColor::Red.dark()), None)),
                ("c".into(), Style::default()),
            ]
        );
    }

    #[test]
    fn many_parameters() {
        // More than 5 parameters in a single sequence (as produced by `delta`).
        assert_eq!(
            spans("\x1b[48;5;22;38;5;231mhello\x1b[0m"),
            vec![(
                "hello".into(),
                style(
                    Some(Color::from_256colors(231)),
                    Some(Color::from_256colors(22))
                )
            )]
        );

        let mut expected = style(Some(BaseColor::Red.dark()), Some(BaseColor::Green.dark()));
        for effect in [
            Effect::Bold,
            Effect::Italic,
            Effect::Underline,
            Effect::Strikethrough,
        ] {
            expected.effects.insert(effect);
        }
        assert_eq!(spans("\x1b[1;3;4;9;31;42mx"), vec![("x".into(), expected)]);
    }

    #[test]
    fn other_sequences_are_hidden() {
        // `CSI 0 K` (erase line) and an OSC 8 hyperlink are not shown as text.
        assert_eq!(
            spans("\x1b[48;5;52mx\x1b[0K\x1b[0my"),
            vec![
                ("x".into(), style(None, Some(Color::from_256colors(52)))),
                ("y".into(), Style::default()),
            ]
        );
        assert_eq!(
            spans("\x1b]8;;https://example.com\x1b\\link\x1b]8;;\x1b\\"),
            vec![("link".into(), Style::default())]
        );
    }

    #[test]
    fn rgb_and_reset_without_parameters() {
        assert_eq!(
            spans("\x1b[38;2;1;2;3mé\x1b[mz"),
            vec![
                ("é".into(), style(Some(Color::Rgb(1, 2, 3)), None)),
                ("z".into(), Style::default()),
            ]
        );
    }

    #[test]
    fn starting_and_ending_style() {
        let start = style(Some(BaseColor::Blue.dark()), None);
        let (parsed, end) = parse_with_starting_style(start, "a\x1b[41m");
        let spans: Vec<_> = parsed.spans().map(|span| *span.attr).collect();
        assert_eq!(spans, vec![start]);
        assert_eq!(
            end,
            style(Some(BaseColor::Blue.dark()), Some(BaseColor::Red.dark()))
        );
    }
}
