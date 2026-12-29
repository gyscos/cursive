//! Parse text with ANSI color codes.
//!
//! Needs the `ansi` feature to be enabled.
#![cfg(feature = "ansi")]
#![cfg_attr(feature = "doc-cfg", doc(cfg(feature = "ansi")))]

use crate::style::{BaseColor, Color, ColorType, Effect, EffectStatus, Style};
use crate::utils::markup::{StyledIndexedSpan, StyledString};
use crate::utils::span::IndexedCow;

use std::ops::Range;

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
    /// Byte offset of the next byte to read.
    position: usize,
    /// Where we are relative to the escape sequences in the input.
    state: State,
}

/// Mirrors the part of the `vte` state we need to know where text starts again.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    /// Plain text, outside of any escape sequence.
    Ground,
    /// Right after an `ESC` byte.
    Escape,
    /// Inside a control sequence (`ESC [`).
    Csi,
    /// Inside any other sequence (`ESC` with intermediates, OSC, DCS, SOS/PM/APC).
    Other,
}

/// Collects what `vte` reports for a single byte of an escape sequence.
struct Performer<'a> {
    style: &'a mut Style,
    /// Set when a sequence was dispatched (CSI, ESC, OSC, or the end of a DCS).
    has_dispatched: bool,
    /// Set when the sequence was cancelled (`CAN` or `SUB`).
    is_cancelled: bool,
}

impl vte::Perform for Performer<'_> {
    fn execute(&mut self, byte: u8) {
        // Other control characters inside an escape sequence are dropped.
        if matches!(byte, 0x18 | 0x1a) {
            self.is_cancelled = true;
        }
    }

    fn csi_dispatch(
        &mut self,
        params: &vte::Params,
        intermediates: &[u8],
        ignore: bool,
        action: char,
    ) {
        self.has_dispatched = true;
        // Private markers (like `?` or `>`) and intermediates end up in `intermediates`:
        // these are not graphics mode sequences.
        if action == 'm' && intermediates.is_empty() && !ignore {
            apply_sgr(self.style, params);
        }
    }

    fn esc_dispatch(&mut self, _intermediates: &[u8], _ignore: bool, _byte: u8) {
        self.has_dispatched = true;
    }

    fn osc_dispatch(&mut self, _params: &[&[u8]], _bell_terminated: bool) {
        self.has_dispatched = true;
    }

    fn unhook(&mut self) {
        self.has_dispatched = true;
    }
}

/// Parses a color from the parameters following `38`, `48` or `58`.
///
/// `params` starts with the color type (`5` or `2`).
/// Returns `None` for unknown color types, missing or out-of-range values.
fn parse_color(params: &[u16]) -> Option<Color> {
    let byte = |i: usize| params.get(i).and_then(|&value| u8::try_from(value).ok());
    match params.first()? {
        5 => Some(Color::from_256colors(byte(1)?)),
        2 => Some(Color::Rgb(byte(1)?, byte(2)?, byte(3)?)),
        _ => None,
    }
}

/// Applies a Select Graphic Rendition (`CSI ... m`) sequence to `style`.
fn apply_sgr(style: &mut Style, params: &vte::Params) {
    let mut groups = params.iter();
    while let Some(group) = groups.next() {
        let (&code, sub_params) = match group.split_first() {
            Some(split) => split,
            None => continue,
        };

        if !sub_params.is_empty() {
            // Colon-separated sub-parameters (ITU T.416 form): the group is one attribute.
            apply_sgr_group(style, code, sub_params);
            continue;
        }

        match code {
            38 | 48 | 58 => {
                // Semicolon form: the color takes the next 2 (`5;n`) or 4 (`2;r;g;b`) parameters.
                let mut color_params = Vec::with_capacity(4);
                if let Some(&[kind]) = groups.next() {
                    color_params.push(kind);
                    let count = match kind {
                        5 => 1,
                        2 => 3,
                        _ => return,
                    };
                    for _ in 0..count {
                        match groups.next() {
                            Some(&[value]) => color_params.push(value),
                            _ => return,
                        }
                    }
                }
                // An invalid color makes the rest of the sequence ambiguous: stop here.
                let Some(color) = parse_color(&color_params) else {
                    return;
                };
                set_color(style, code, color);
            }
            _ => apply_sgr_code(style, code),
        }
    }
}

/// Applies a colon-separated parameter group, like `4:3` or `38:2::10:20:30`.
///
/// Unknown or invalid groups are ignored.
fn apply_sgr_group(style: &mut Style, code: u16, sub_params: &[u16]) {
    match code {
        // Underline style (`4:0` is "no underline", other values are styles like curly).
        4 => {
            set_effect(style, Effect::Underline, sub_params[0] != 0);
        }
        38 | 48 | 58 => {
            let color = match sub_params {
                // `38:2:<color space>:r:g:b`, where the color space id can be empty.
                [2, _, r, g, b, ..] => parse_color(&[2, *r, *g, *b]),
                // `38:2:r:g:b`, as emitted by many programs.
                [2, r, g, b] => parse_color(&[2, *r, *g, *b]),
                _ => parse_color(sub_params),
            };
            if let Some(color) = color {
                set_color(style, code, color);
            }
        }
        _ => (),
    }
}

fn set_color(style: &mut Style, code: u16, color: Color) {
    match code {
        38 => style.color.front = color.into(),
        48 => style.color.back = color.into(),
        // Underline color (`58`) is not supported.
        _ => (),
    }
}

/// Turns an effect on or off, regardless of the surrounding style.
///
/// SGR codes are absolute: `1` means bold, even inside a bold view, and `22`
/// means not bold, even inside one. The relative `Effects::insert`/`remove`
/// (toggle/inherit) would invert both cases.
fn set_effect(style: &mut Style, effect: Effect, on: bool) {
    style.effects.statuses[effect] = if on {
        EffectStatus::On
    } else {
        EffectStatus::Off
    };
}

/// Applies a single SGR attribute.
fn apply_sgr_code(style: &mut Style, code: u16) {
    match code {
        // The text looks like the text before any code: it uses the style of the view.
        0 => *style = Style::default(),
        // Bold and dim are independent: only `22` turns them off.
        1 => set_effect(style, Effect::Bold, true),
        2 => set_effect(style, Effect::Dim, true),
        22 => {
            set_effect(style, Effect::Dim, false);
            set_effect(style, Effect::Bold, false);
        }
        3 => {
            set_effect(style, Effect::Italic, true);
        }
        23 => {
            set_effect(style, Effect::Italic, false);
        }
        4 => {
            set_effect(style, Effect::Underline, true);
        }
        24 => {
            set_effect(style, Effect::Underline, false);
        }
        5 | 6 => {
            // Technically 6 is rapid blink...
            set_effect(style, Effect::Blink, true);
        }
        25 => {
            set_effect(style, Effect::Blink, false);
        }
        7 => {
            set_effect(style, Effect::Reverse, true);
        }
        27 => {
            set_effect(style, Effect::Reverse, false);
        }
        9 => {
            set_effect(style, Effect::Strikethrough, true);
        }
        29 => {
            set_effect(style, Effect::Strikethrough, false);
        }
        30..=37 => {
            style.color.front = BaseColor::from((code - 30) as u8).dark().into();
        }
        // The default colors are the ones of the view, as after `0`.
        39 => {
            style.color.front = ColorType::InheritParent;
        }
        40..=47 => {
            style.color.back = BaseColor::from((code - 40) as u8).dark().into();
        }
        49 => {
            style.color.back = ColorType::InheritParent;
        }
        90..=97 => {
            style.color.front = BaseColor::from((code - 90) as u8).light().into();
        }
        100..=107 => {
            style.color.back = BaseColor::from((code - 100) as u8).light().into();
        }
        _ => (),
    }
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
            state: State::Ground,
        }
    }

    fn text_span(&self, range: Range<usize>) -> StyledIndexedSpan {
        let text = &self.input[range];
        StyledIndexedSpan {
            content: IndexedCow::from_str(text, self.input),
            attr: self.current_style,
            width: text.width(),
        }
    }

    /// Feeds one byte of an escape sequence to `vte`, and updates `self.state`.
    fn advance_escape(&mut self, byte: u8) {
        let mut performer = Performer {
            style: &mut self.current_style,
            has_dispatched: false,
            is_cancelled: false,
        };
        self.parser.advance(&mut performer, &[byte]);
        let Performer {
            has_dispatched,
            is_cancelled,
            ..
        } = performer;

        self.state = match (self.state, byte) {
            // `ESC` starts a new sequence from any state.
            (_, 0x1b) => State::Escape,
            _ if is_cancelled => State::Ground,
            (State::Escape, b'[') => State::Csi,
            // A final byte ends a CSI, even when `vte` ignores it without dispatching
            // (for example with an invalid parameter byte, like in `ESC [ 1 < m`).
            (State::Csi, 0x40..=0x7e) => State::Ground,
            _ if has_dispatched => State::Ground,
            // Intermediates, or the start of an OSC, DCS, SOS, PM or APC string.
            (State::Escape, 0x20..=0x7e) => State::Other,
            (state, _) => state,
        };
    }
}

impl Iterator for Parser<'_> {
    type Item = StyledIndexedSpan;

    fn next(&mut self) -> Option<Self::Item> {
        while self.position < self.input.len() {
            if self.state == State::Ground {
                // A DCS string can end on a byte inside a multi-byte character (`0x9c`):
                // skip the rest of that character.
                if !self.input.is_char_boundary(self.position) {
                    self.position += 1;
                    continue;
                }

                // `vte` only leaves the ground state on `ESC`: everything until then is text
                // (including control characters like `\n`), so we don't need to feed it.
                let start = self.position;
                let end = self.input[start..]
                    .find('\x1b')
                    .map_or(self.input.len(), |offset| start + offset);
                if end > start {
                    self.position = end;
                    return Some(self.text_span(start..end));
                }
            }

            // Escape sequences are short: feed them byte by byte to know where they end.
            let byte = self.input.as_bytes()[self.position];
            self.position += 1;
            self.advance_escape(byte);
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq)]
    struct Span {
        text: String,
        style: Style,
    }

    fn span(text: &str, style: impl Into<Style>) -> Span {
        Span {
            text: text.into(),
            style: style.into(),
        }
    }

    fn spans(input: &str) -> Vec<Span> {
        parse(input)
            .spans()
            .map(|s| span(s.content, *s.attr))
            .collect()
    }

    fn front(color: Color) -> Style {
        let mut style = Style::default();
        style.color.front = color.into();
        style
    }

    fn back(color: Color) -> Style {
        let mut style = Style::default();
        style.color.back = color.into();
        style
    }

    fn effect(effect: Effect) -> Style {
        let mut style = Style::default();
        style.effects.statuses[effect] = EffectStatus::On;
        style
    }

    #[test]
    fn plain_text() {
        assert_eq!(
            spans("hello\nworld"),
            vec![span("hello\nworld", Style::default())]
        );
    }

    #[test]
    fn simple_colors() {
        assert_eq!(
            spans("a\x1b[31mb\x1b[0mc"),
            vec![
                span("a", Style::default()),
                span("b", front(BaseColor::Red.dark())),
                span("c", Style::default()),
            ]
        );
    }

    #[test]
    fn many_parameters() {
        // More than 5 parameters in a single sequence (as produced by `delta`).
        assert_eq!(
            spans("\x1b[48;5;22;38;5;231mhello\x1b[0m"),
            vec![span(
                "hello",
                front(Color::from_256colors(231)).combine(back(Color::from_256colors(22)))
            )]
        );

        let mut expected = front(BaseColor::Red.dark()).combine(back(BaseColor::Green.dark()));
        for effect in [
            Effect::Bold,
            Effect::Italic,
            Effect::Underline,
            Effect::Strikethrough,
        ] {
            expected.effects.statuses[effect] = EffectStatus::On;
        }
        assert_eq!(spans("\x1b[1;3;4;9;31;42mx"), vec![span("x", expected)]);
    }

    #[test]
    fn other_sequences_are_hidden() {
        // `CSI 0 K` (erase line) and an OSC 8 hyperlink are not shown as text.
        assert_eq!(
            spans("\x1b[48;5;52mx\x1b[0K\x1b[0my"),
            vec![
                span("x", back(Color::from_256colors(52))),
                span("y", Style::default()),
            ]
        );
        assert_eq!(
            spans("\x1b]8;;https://example.com\x1b\\link\x1b]8;;\x1b\\"),
            vec![span("link", Style::default())]
        );
        // A DCS string.
        assert_eq!(
            spans("a\x1bPq#0;2;0;0;0\x1b\\b"),
            vec![span("a", Style::default()), span("b", Style::default())]
        );
    }

    #[test]
    fn rgb_and_reset_without_parameters() {
        assert_eq!(
            spans("\x1b[38;2;1;2;3mé\x1b[mz"),
            vec![
                span("é", front(Color::Rgb(1, 2, 3))),
                span("z", Style::default()),
            ]
        );
    }

    #[test]
    fn cancelled_sequences_are_hidden() {
        // CAN and SUB abort the sequence.
        for input in ["a\x1b[31\x18b", "a\x1b[31\x1ab"] {
            assert_eq!(
                spans(input),
                vec![span("a", Style::default()), span("b", Style::default())],
                "{input:?}"
            );
        }
    }

    #[test]
    fn invalid_sequences_are_hidden() {
        // Invalid parameter byte: `vte` ignores the sequence until its final byte.
        assert_eq!(
            spans("a\x1b[1<mb\nc"),
            vec![span("a", Style::default()), span("b\nc", Style::default())]
        );
        // A control character inside a sequence is not part of the text.
        assert_eq!(
            spans("a\x1b[3\n1mb"),
            vec![
                span("a", Style::default()),
                span("b", front(BaseColor::Red.dark())),
            ]
        );
        // A DCS string ended by a `0x9c` byte inside a multi-byte character (U+1700).
        assert_eq!(
            spans("a\x1bPq\u{1700}b"),
            vec![span("a", Style::default()), span("b", Style::default())]
        );
        // Same, with that character at the end of the input.
        assert_eq!(spans("a\x1bPq\u{1700}"), vec![span("a", Style::default())]);
        // Unterminated sequence at the end of the input.
        assert_eq!(spans("a\x1b[31"), vec![span("a", Style::default())]);
    }

    #[test]
    fn private_markers_and_intermediates_are_not_sgr() {
        for input in ["a\x1b[>4;2mb", "a\x1b[?4mb", "a\x1b[4 mb"] {
            assert_eq!(
                spans(input),
                vec![span("a", Style::default()), span("b", Style::default())],
                "{input:?}"
            );
        }
    }

    #[test]
    fn colon_sub_parameters() {
        // Curly underline.
        assert_eq!(
            spans("\x1b[4:3mx"),
            vec![span("x", effect(Effect::Underline))]
        );
        // No underline.
        let mut no_underline = Style::default();
        no_underline.effects.statuses[Effect::Underline] = EffectStatus::Off;
        assert_eq!(spans("\x1b[4m\x1b[4:0mx"), vec![span("x", no_underline)]);
        // ITU form, with an empty color space id.
        assert_eq!(
            spans("\x1b[38:2::10:20:30mx"),
            vec![span("x", front(Color::Rgb(10, 20, 30)))]
        );
        // ITU form, with a color space id.
        assert_eq!(
            spans("\x1b[48:2:1:10:20:30mx"),
            vec![span("x", back(Color::Rgb(10, 20, 30)))]
        );
        // Common form without the color space id.
        assert_eq!(
            spans("\x1b[38:2:10:20:30mx"),
            vec![span("x", front(Color::Rgb(10, 20, 30)))]
        );
        assert_eq!(
            spans("\x1b[38:5:231;1mx"),
            vec![span(
                "x",
                front(Color::from_256colors(231)).combine(effect(Effect::Bold))
            )]
        );
        // Underline color is consumed as a unit.
        assert_eq!(
            spans("\x1b[58:2::1:2:3;3mx"),
            vec![span("x", effect(Effect::Italic))]
        );
    }

    #[test]
    fn out_of_range_colors_are_skipped() {
        assert_eq!(
            spans("\x1b[38;2;300;0;0mx"),
            vec![span("x", Style::default())]
        );
        assert_eq!(spans("\x1b[38;5;256mx"), vec![span("x", Style::default())]);
        assert_eq!(
            spans("\x1b[38:2::300:0:0;1mx"),
            vec![span("x", effect(Effect::Bold))]
        );
    }

    #[test]
    fn starting_and_ending_style() {
        let start = front(BaseColor::Blue.dark());
        let (parsed, end) = parse_with_starting_style(start, "a\x1b[41m");
        let spans: Vec<_> = parsed.spans().map(|span| *span.attr).collect();
        assert_eq!(spans, vec![start]);
        assert_eq!(end, start.combine(back(BaseColor::Red.dark())));
    }

    #[test]
    fn default_colors_are_the_ones_of_the_parent() {
        use crate::style::{ColorPair, ConcreteStyle, Palette};

        let colors = |front: BaseColor, back: BaseColor| ColorPair {
            front: front.dark(),
            back: back.dark(),
        };
        let parent = ConcreteStyle {
            effects: Default::default(),
            color: colors(BaseColor::Red, BaseColor::Blue),
        };
        let palette = Palette::default();
        let text = parse("a\x1b[32;43mb\x1b[39mc\x1b[49md");
        let resolved: Vec<_> = text
            .spans()
            .map(|span| (span.content, span.attr.resolve(&palette, parent).color))
            .collect();
        assert_eq!(
            resolved,
            [
                ("a", parent.color),
                ("b", colors(BaseColor::Green, BaseColor::Yellow)),
                ("c", colors(BaseColor::Red, BaseColor::Yellow)),
                ("d", parent.color),
            ]
        );
    }

    #[test]
    fn effects_are_absolute_not_relative_to_the_parent() {
        use crate::style::{ColorPair, ConcreteStyle, Palette};

        // The surrounding view is bold and italic, red on blue.
        let parent = ConcreteStyle {
            effects: Effect::Bold | Effect::Italic,
            color: ColorPair {
                front: BaseColor::Red.dark(),
                back: BaseColor::Blue.dark(),
            },
        };
        let palette = Palette::default();
        let resolved: Vec<_> = parse("a\x1b[1mb\x1b[22mc\x1b[3md\x1b[23me\x1b[0mf")
            .spans()
            .map(|span| {
                (
                    span.content.to_string(),
                    span.attr.resolve(&palette, parent),
                )
            })
            .collect();

        let effects: Vec<_> = resolved
            .iter()
            .map(|(text, style)| (text.as_str(), style.effects))
            .collect();
        assert_eq!(
            effects,
            vec![
                // Plain text inherits the parent style.
                ("a", Effect::Bold | Effect::Italic),
                // SGR 1 turns bold on, it does not toggle the parent's bold off.
                ("b", Effect::Bold | Effect::Italic),
                // SGR 22 turns bold and dim off, italic is untouched.
                ("c", Effect::Italic.into()),
                // SGR 3 turns italic on; bold stays off from the SGR 22.
                ("d", Effect::Italic.into()),
                // SGR 23 turns italic off.
                ("e", Default::default()),
                // SGR 0 returns to the parent style.
                ("f", Effect::Bold | Effect::Italic),
            ]
        );
        // Text after SGR 0 looks like text before any code, also for the colors.
        assert_eq!(resolved[5].1, parent);

        // Bold and dim can be on at the same time.
        let both: Vec<_> = parse("\x1b[1;2mx")
            .spans()
            .map(|span| {
                span.attr
                    .resolve(&palette, ConcreteStyle::terminal_default())
                    .effects
            })
            .collect();
        assert_eq!(both, vec![Effect::Bold | Effect::Dim]);
    }
}
