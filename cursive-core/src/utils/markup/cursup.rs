//! A simple markup format.
//!
//! # Examples
//!
//! ```cursup
//! /red{This} /green{text} /blue{is} /bold{very} /underline{styled}!
//! /red+bold{This too!}
//! ```
//!
//! ```
//! # use cursive_core as cursive;
//! use cursive::utils::markup::cursup;
//! use cursive::views::Button;
//!
//! // Highlight a letter from the word to show a shortcut available.
//! Button::new(cursup::parse("/red{Q}uit"), |s| s.quit());
//! ```
//!
//! # Styles
//!
//! A style is one of these names, or several names joined with `+`:
//!
//! * An effect, such as `bold` or `underline`.
//! * A color, such as `red`, `light_red`, `#ff0000` or `default`.
//! * A color of the theme, such as `highlight` or `title_primary`.
//! * A color for the background, such as `back.red`.
//!
//! # Values
//!
//! Use the [`cursup!`](crate::cursup!) macro to add values to the text. Do not use
//! `parse(format!(...))`: a value that contains `}` or `/red{` would change the styles.

use crate::style::Style;
use crate::utils::markup::{StyledIndexedSpan, StyledString};
use crate::utils::span::IndexedCow;

use unicode_width::UnicodeWidthStr;

/// Creates a `StyledString` from [cursup markup], with values like in [`format!`].
///
/// This parses the markup at compile time. An unknown style or a missing `}` is a compile error.
///
/// # Syntax
///
/// * `/red{text}` or `/red+bold{text}` gives a style to a text. See [the list of styles].
/// * `/(style){text}` uses a variable, or any expression that is `Into<Style>`.
/// * `{name}`, `{name:>5}` or `{}` adds a value, like in `format!`. Named arguments and numbers, such as
///   `{0}`, are not supported. The value is never parsed as markup.
/// * `{{` is a literal `{`. `}}` is a literal `}`, but not inside of a styled text.
/// * A color code needs `#` or `0x`, such as `/#ff0000{text}`.
///
/// For any other literal text, use a value: `{}` with `'}'` in a styled text, or `{}red{{` with `'/'`
/// for `/red{`.
///
/// So `/bold{{name}}` is the value of `name` in bold.
///
/// # Examples
///
/// ```rust
/// # use cursive_core::{cursup, style::{BaseColor, Effect}, utils::markup::StyledString};
/// let name = "photos";
/// let (done, total) = (42, 120);
///
/// let text = cursup!(
///     "/bold{{name}}: /green{{}%} ({done}/{total} files)",
///     100 * done / total
/// );
///
/// let mut expected = StyledString::styled("photos", Effect::Bold);
/// expected.append(": ");
/// expected.append_styled("35%", BaseColor::Green.dark());
/// expected.append(" (42/120 files)");
/// assert_eq!(text, expected);
/// ```
///
/// With a style that is not always the same:
///
/// ```rust
/// # use cursive_core::{cursup, style::BaseColor};
/// # let errors = 3;
/// let color = if errors == 0 {
///     BaseColor::Green.dark()
/// } else {
///     BaseColor::Red.light()
/// };
/// let text = cursup!("Result: /(color){{errors} errors}");
/// # assert_eq!(text.source(), "Result: 3 errors");
/// ```
///
/// [cursup markup]: crate::utils::markup::cursup
/// [the list of styles]: crate::utils::markup::cursup#styles
#[macro_export]
macro_rules! cursup {
    ($text:literal $(, $arg:expr)* $(,)?) => {
        $crate::__cursup!($crate $text $(($arg))*)
    };
}

/// Returns the style for names such as `red+bold`.
///
/// This is only public for `cursup!`, which checks the names.
#[doc(hidden)]
pub fn style(names: &str) -> Style {
    names
        .parse()
        .expect("`cursup!` should only accept valid styles")
}

enum State {
    Plain,
    Slash(usize),
}

struct Candidate {
    slash: usize,
    brace: usize,
}

#[derive(Debug, PartialEq, Eq)]
enum Event {
    Start { style: Style, brace: usize },
    End,
}

/// Parse spans for the given text.
pub fn parse_spans(input: &str) -> Vec<StyledIndexedSpan> {
    let mut candidates = Vec::<Candidate>::new();
    let mut state = State::Plain;
    let mut events = Vec::new();

    for (i, b) in input.bytes().enumerate() {
        match (&mut state, b) {
            (State::Plain, b'/') => {
                state = State::Slash(i);
            }
            (State::Plain | State::Slash(_), b'}') if !candidates.is_empty() => {
                // Validate this span
                let candidate = candidates.pop().unwrap();

                let action = &input[candidate.slash + 1..candidate.brace];
                let style = action.parse::<Style>().unwrap_or_default();

                events.push((
                    candidate.slash,
                    Event::Start {
                        style,
                        brace: candidate.brace,
                    },
                ));
                events.push((i, Event::End));

                state = State::Plain;
            }
            (State::Plain, _) => (),

            (
                State::Slash(_),
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'#' | b'+' | b'.' | b'_',
            ) => (),
            (State::Slash(slash), b'{') => {
                // Add a candidate.
                candidates.push(Candidate {
                    slash: *slash,
                    brace: i,
                });
                state = State::Plain;
            }
            (State::Slash(start), b'/') => {
                // The previous slash is unusable, try with this one.
                *start = i;
            }
            (State::Slash(_), _) => {
                // Unsupported char found.
                state = State::Plain;
            }
        }
    }

    events.sort_by_key(|(i, _)| *i);

    let mut spans = Vec::new();
    let mut style_stack = vec![Style::default()];

    let mut cursor = 0;
    for (i, event) in events {
        match event {
            Event::Start { style, brace } => {
                // Flush everything between cursor and i.
                if cursor != i {
                    spans.push(StyledIndexedSpan {
                        content: IndexedCow::Borrowed {
                            start: cursor,
                            end: i,
                        },
                        attr: *style_stack.last().unwrap(),
                        width: input[cursor..i].width(),
                    });
                }

                let new_style = style_stack.last().unwrap().combine(style);
                style_stack.push(new_style);

                cursor = brace + 1;
            }
            Event::End => {
                // Just like StartSkip, but we pop a style from the stack.
                if cursor != i {
                    spans.push(StyledIndexedSpan {
                        content: IndexedCow::Borrowed {
                            start: cursor,
                            end: i,
                        },
                        attr: *style_stack.last().unwrap(),
                        width: input[cursor..i].width(),
                    });
                }
                style_stack.pop();
                cursor = i + 1;
            }
        }
    }
    if cursor != input.len() {
        spans.push(StyledIndexedSpan {
            content: IndexedCow::Borrowed {
                start: cursor,
                end: input.len(),
            },
            attr: *style_stack.last().unwrap(),
            width: input[cursor..].width(),
        });
    }

    spans
}

/// Parse the given text into a styled string.
pub fn parse<S>(input: S) -> crate::utils::markup::StyledString
where
    S: Into<String>,
{
    let input = input.into();

    let spans = parse_spans(&input);

    StyledString::with_spans(input, spans)
}

#[cfg(test)]
mod tests {
    use crate::style::{BaseColor, Color, ColorType, Effect, Style};
    use crate::utils::markup::StyledString;
    use crate::utils::markup::cursup::parse;
    use crate::utils::span::Span;

    #[test]
    fn empty_string() {
        let parsed = parse("");
        assert_eq!(parsed, StyledString::new());
    }

    #[test]
    fn plain() {
        let parsed = parse("abc");
        assert_eq!(parsed, StyledString::plain("abc"));
    }

    #[test]
    fn single_span() {
        let parsed = parse("/red{red}");
        let spans: Vec<_> = parsed.spans().collect();
        assert_eq!(
            &spans,
            &[Span {
                content: "red",
                width: 3,
                attr: &Style::from_color_style(BaseColor::Red.dark().into())
            }]
        );
    }

    #[test]
    fn span_and_plain() {
        let parsed = parse("/red{Q}uit");
        let spans: Vec<_> = parsed.spans().collect();
        assert_eq!(
            &spans,
            &[
                Span {
                    content: "Q",
                    width: 1,
                    attr: &Style::from_color_style(BaseColor::Red.dark().into())
                },
                Span {
                    content: "uit",
                    width: 3,
                    attr: &Style::default(),
                }
            ]
        );
    }

    #[test]
    fn nested() {
        let parsed = parse("/red{foo /bold{bar} baz}");

        let spans: Vec<_> = parsed.spans().collect();
        assert_eq!(
            spans,
            &[
                Span {
                    content: "foo ",
                    width: 4,
                    attr: &Style::from_color_style(BaseColor::Red.dark().into())
                },
                Span {
                    content: "bar",
                    width: 3,
                    attr: &Style::from_color_style(BaseColor::Red.dark().into())
                        .combine(Effect::Bold)
                },
                Span {
                    content: " baz",
                    width: 4,
                    attr: &Style::from_color_style(BaseColor::Red.dark().into())
                }
            ],
        );
    }

    #[test]
    fn inherit_parent() {
        let parsed = parse("/inherit_parent{foo}");
        let spans: Vec<_> = parsed.spans().collect();
        assert_eq!(
            &spans,
            &[Span {
                content: "foo",
                width: 3,
                attr: &Style::from_color_style(ColorType::InheritParent.into()),
            }]
        );
    }

    #[test]
    fn failed_candidates() {
        let parsed = parse("/{/{/{/{/{/{/{/");
        assert_eq!(parsed, StyledString::plain("/{/{/{/{/{/{/{/"));
    }

    #[test]
    fn simple() {
        let parsed = parse("/{simple}").canonical();
        assert_eq!(parsed, StyledString::plain("simple"));
    }

    #[test]
    fn escape() {
        let parsed = parse("/{/}red{foo}").canonical();
        assert_eq!(parsed, StyledString::plain("/red{foo}"));
    }

    #[test]
    fn hex_color() {
        let parsed = parse("/#ff0000{red}");
        let spans: Vec<_> = parsed.spans().collect();
        assert_eq!(
            &spans[..],
            &[Span {
                content: "red",
                width: 3,
                attr: &Style::from_color_style(Color::Rgb(255, 0, 0).into()),
            }]
        );
    }

    /// Checks that the macro and the parser agree on these texts, and returns their styles.
    macro_rules! check_both {
        ($($text:literal)*) => {
            [$({
                let text = crate::cursup!($text);
                assert_eq!(text, parse($text).canonical(), "{}", $text);
                *text.spans().next().unwrap().attr
            }),*]
        };
    }

    #[test]
    fn the_macro_knows_all_styles() {
        use crate::style::PaletteColor;
        use enum_map::Enum;

        let styles = check_both!(
            "/simple{a}" "/reverse{a}" "/dim{a}" "/bold{a}" "/italic{a}" "/strikethrough{a}"
            "/underline{a}" "/blink{a}"
            "/black{a}" "/red{a}" "/green{a}" "/yellow{a}" "/blue{a}" "/magenta{a}" "/cyan{a}"
            "/white{a}"
            "/background{a}" "/shadow{a}" "/view{a}" "/primary{a}" "/secondary{a}" "/tertiary{a}"
            "/title_primary{a}" "/title_secondary{a}" "/highlight{a}" "/highlight_inactive{a}"
            "/highlight_text{a}"
            "/default{a}" "/light_red{a}" "/dark_red{a}" "/back.red{a}" "/back.light_red{a}"
            "/Red{a}" "/TitlePrimary{a}" "/#ff0000{a}" "/#f00{a}" "/0xff0000{a}"
        );
        for style in styles {
            assert_ne!(style, Style::none());
        }
        for effect in enumset::EnumSet::<Effect>::all() {
            assert!(styles.contains(&effect.into()), "{effect:?}");
        }
        for color in (0..PaletteColor::LENGTH).map(PaletteColor::from_usize) {
            assert!(styles.contains(&color.into()), "{color:?}");
        }
        for color in (0..8).map(BaseColor::from_u8) {
            assert!(styles.contains(&color.dark().into()), "{color:?}");
        }
        // These do not change the style.
        assert_eq!(
            check_both!("/parent{a}" "/inherit_parent{a}"),
            [Style::none(); 2]
        );
    }

    #[test]
    fn the_macro_reads_the_same_markup() {
        check_both!(
            "plain" "a/b" "http://a.b/c" "/red{a}/blue{b}" "/red{a /bold{b} c} d" "/red+bold{a}é"
            "//red{a}"
        );
        assert_eq!(crate::cursup!(""), StyledString::new());
        assert_eq!(crate::cursup!("/red{}"), StyledString::new());
    }

    #[test]
    fn the_macro_does_not_parse_values() {
        for value in ["a}b", "/red{x}", "{value}", "{}", "/"] {
            let mut expected = StyledString::plain("<");
            expected.append_styled(value, Effect::Bold);
            expected.append(format!("> /{value}"));
            assert_eq!(crate::cursup!("</bold{{value}}> /{value}"), expected);
        }
    }

    #[test]
    fn the_macro_formats_like_format() {
        let (value, width) = (1.5, 6);
        let text = crate::cursup!(
            "{value:>5}|{:<4}|/bold{{:?}}|{value:width$}|{{{value}}}|{}",
            "a",
            Some(1 + 2),
            [1, 2].len(),
        );
        assert_eq!(text.source(), "  1.5|a   |Some(3)|   1.5|{1.5}|2");

        let (width1, precision) = (5, 1);
        let text = crate::cursup!(
            "{:.*}|/bold{{value:.*}|{value:>width1$.precision$}{}}",
            2,
            3.12345,
            2,
            '}'
        );
        assert_eq!(text.source(), "3.12|1.50|  1.5}");
    }

    #[test]
    fn the_macro_accepts_computed_styles() {
        struct Theme {
            colors: [Color; 2],
        }
        let theme = Theme {
            colors: [BaseColor::Red.dark(), BaseColor::Blue.dark()],
        };
        let i = 1;
        let mut expected = StyledString::plain("(a)/(b) ");
        expected.append_styled("c", BaseColor::Blue.dark());
        assert_eq!(crate::cursup!("(a)/(b) /(theme.colors[i]){c}"), expected);

        fn pick(names: [&str; 2], last: char) -> Color {
            assert_eq!((names, last), ([")", "\"("], '"'));
            BaseColor::Blue.dark()
        }
        assert_eq!(
            crate::cursup!(r#"(a)/(b) /(pick([")", "\"("], '"')){c}"#),
            expected
        );
    }

    #[test]
    fn invalid_span_as_plain_text() {
        let parsed = parse("/red{red");
        assert_eq!(parsed, StyledString::plain("/red{red"));
    }
}
