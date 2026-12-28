//! Parses cursup markup at compile time.

use proc_macro2::{Delimiter, Span, TokenStream, TokenTree};
use quote::{format_ident, quote, quote_spanned};
use syn::parse::{Parse, ParseStream};

const EFFECTS: &[&str] = &[
    "simple",
    "reverse",
    "dim",
    "bold",
    "italic",
    "strikethrough",
    "underline",
    "blink",
];

const BASE_COLORS: &[&str] = &[
    "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
];

/// These have no version in camel case.
const LOWERCASE_COLORS: &[&str] = &["default", "parent"];

const OTHER_COLORS: &[&str] = &[
    "inherit_parent",
    "background",
    "shadow",
    "view",
    "primary",
    "secondary",
    "tertiary",
    "title_primary",
    "title_secondary",
    "highlight",
    "highlight_inactive",
    "highlight_text",
];

/// Characters that the name of a style can have. `+` joins several names.
fn is_style_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || "#+._".contains(c)
}

/// Tells if `value` is `expected`, or its version in camel case such as `TitlePrimary`.
fn is_name(value: &str, expected: &str) -> bool {
    let camel_case = || {
        expected
            .split('_')
            .flat_map(|word| {
                word[..1]
                    .to_uppercase()
                    .chars()
                    .chain(word[1..].chars())
                    .collect::<Vec<_>>()
            })
            .eq(value.chars())
    };
    value == expected || camel_case()
}

/// Tells if `value` is a hexadecimal color.
///
/// The parser in `cursive_core` also accepts colors without a prefix. Here, `{done}/100{unit}` is more
/// probably a mistake than a color.
fn is_hex_color(value: &str) -> bool {
    let digits = value.strip_prefix('#').or_else(|| value.strip_prefix("0x"));
    digits.is_some_and(|digits| {
        matches!(digits.len(), 3 | 6) && digits.bytes().all(|byte| byte.is_ascii_hexdigit())
    })
}

fn is_color(value: &str) -> bool {
    let base = value
        .strip_prefix("light_")
        .or_else(|| value.strip_prefix("dark_"))
        .unwrap_or(value);
    BASE_COLORS.iter().any(|name| is_name(base, name))
        || LOWERCASE_COLORS.contains(&value)
        || OTHER_COLORS.iter().any(|name| is_name(value, name))
        || is_hex_color(value)
}

/// The `FromStr` implementation of `Style` in `cursive_core` must accept all these names.
fn is_style(value: &str) -> bool {
    match value.strip_prefix("back.") {
        Some(color) => is_color(color),
        None => is_color(value) || EFFECTS.iter().any(|name| is_name(value, name)),
    }
}

/// The input of the `cursup!` macro of `cursive_core`.
struct Input {
    /// The `$crate` of `cursup!`.
    root: TokenTree,

    text: syn::LitStr,

    /// The values for each `{}`.
    args: Vec<TokenStream>,
}

impl Parse for Input {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let root = input.parse()?;
        let text = input.parse()?;
        let mut args = Vec::new();
        while !input.is_empty() {
            match input.parse()? {
                TokenTree::Group(group) if group.delimiter() == Delimiter::Parenthesis => {
                    args.push(group.stream())
                }
                token => return Err(syn::Error::new_spanned(token, "expected a value")),
            }
        }
        Ok(Input { root, text, args })
    }
}

/// Text with a single style.
#[derive(Default)]
struct Segment {
    /// A string for `format!`.
    format: String,

    /// The values for each `{}` in `format`.
    args: Vec<TokenStream>,
}

struct Generator<'a> {
    /// What is left of the text.
    rest: &'a str,

    /// Where to report errors.
    span: Span,

    root: TokenTree,
    args: std::vec::IntoIter<TokenStream>,

    /// The text since the last change of style.
    segment: Segment,

    code: TokenStream,
}

/// The variable with the style of the text at this depth.
fn style_ident(depth: usize) -> syn::Ident {
    format_ident!("style{depth}", span = Span::mixed_site())
}

impl<'a> Generator<'a> {
    fn error<T>(&self, message: impl std::fmt::Display) -> syn::Result<T> {
        Err(syn::Error::new(self.span, message))
    }

    /// Generates the text until the end, or until the `}` of a styled text.
    fn text(&mut self, depth: usize) -> syn::Result<()> {
        while let Some(c) = self.rest.chars().next() {
            self.rest = &self.rest[c.len_utf8()..];
            match c {
                '/' => match self.read_style()? {
                    Some(style) => self.styled_text(style, depth)?,
                    None => self.segment.format.push('/'),
                },
                '{' if self.skip('{') => self.segment.format.push_str("{{"),
                '{' => self.value()?,
                '}' if depth > 0 => {
                    self.flush(depth);
                    return Ok(());
                }
                '}' if self.skip('}') => self.segment.format.push_str("}}"),
                '}' => return self.error("unmatched `}`: write `}}` for a literal one"),
                c => self.segment.format.push(c),
            }
        }
        if depth > 0 {
            return self.error("a styled text has no `}` at its end");
        }
        self.flush(depth);
        Ok(())
    }

    fn skip(&mut self, c: char) -> bool {
        let rest = self.rest.strip_prefix(c);
        self.rest = rest.unwrap_or(self.rest);
        rest.is_some()
    }

    /// Reads a value such as `{name:>5}`, after its `{`.
    fn value(&mut self) -> syn::Result<()> {
        let Some((value, rest)) = self.rest.split_once('}') else {
            return self.error("a value has no `}` at its end");
        };
        self.rest = rest;
        let (name, options) = value.split_once(':').unwrap_or((value, ""));
        // Each segment has its own `format!`, so a number would not mean the same argument.
        if is_number(name) || options.split('$').rev().skip(1).any(ends_with_number) {
            return self.error(format!(
                "`{{{value}}}` uses the number of an argument: use `{{}}` or a name"
            ));
        }
        // `.*` takes the precision from the arguments, before the value.
        let args = usize::from(options.contains(".*")) + usize::from(name.is_empty());
        for _ in 0..args {
            let Some(arg) = self.args.next() else {
                return self.error(format!("missing a value for `{{{value}}}`"));
            };
            self.segment.args.push(arg);
        }
        // `format!` checks the rest.
        self.segment.format.push_str(&format!("{{{value}}}"));
        Ok(())
    }

    /// Reads a style and its `{`, after a `/`.
    ///
    /// Returns `None` if this is not a style, such as in `a/b` or `{a}/{b}`.
    fn read_style(&mut self) -> syn::Result<Option<TokenStream>> {
        if self.rest.starts_with('(') {
            return self.read_computed_style();
        }
        let end = self.rest.find(|c| !is_style_char(c));
        let (names, rest) = self.rest.split_at(end.unwrap_or(self.rest.len()));
        let Some(rest) = rest.strip_prefix('{') else {
            return Ok(None);
        };
        if names.is_empty() {
            return Ok(None);
        }
        if let Some(name) = names.split('+').find(|name| !is_style(name)) {
            return self.error(format!("unknown style `{name}` in `/{names}{{`"));
        }
        self.rest = rest;
        let root = &self.root;
        Ok(Some(quote! { #root::utils::markup::cursup::style(#names) }))
    }

    /// Reads a style such as `(color){`, where `color` is an expression.
    fn read_computed_style(&mut self) -> syn::Result<Option<TokenStream>> {
        let Some((style, rest)) = closing_parenthesis(self.rest).and_then(|end| {
            let rest = self.rest[end..].strip_prefix("){")?;
            Some((&self.rest[1..end], rest))
        }) else {
            return Ok(None);
        };
        let Ok(tokens) = style.parse::<TokenStream>() else {
            return self.error(format!("`{style}` is not an expression"));
        };
        if tokens.is_empty() {
            return self.error("missing a style in `/(){`");
        }
        self.rest = rest;
        Ok(Some(with_span(tokens, self.span)))
    }

    fn styled_text(&mut self, style: TokenStream, depth: usize) -> syn::Result<()> {
        self.flush(depth);
        let [outer, inner] = [depth, depth + 1].map(style_ident);
        self.code
            .extend(quote! { let #inner = #outer.combine(#style); });
        self.text(depth + 1)
    }

    /// Generates the code for the text since the last change of style.
    fn flush(&mut self, depth: usize) {
        let Segment { format, args } = std::mem::take(&mut self.segment);
        if format.is_empty() {
            return;
        }
        // With this location, `format!` can use the variables of the caller.
        let format = syn::LitStr::new(&format, self.span);
        let style = style_ident(depth);
        self.code.extend(quote_spanned! { Span::mixed_site() =>
            text.append_styled(::std::format!(#format #(, #args)*), #style);
        });
    }
}

fn is_number(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit())
}

/// Tells if the last word of `value` is a number.
fn ends_with_number(value: &str) -> bool {
    let word = value.rsplit(|c: char| !c.is_alphanumeric() && c != '_');
    word.take(1).any(is_number)
}

/// Finds the end of the expression in parentheses at the start of `text`.
///
/// This ignores the parentheses in strings and characters.
fn closing_parenthesis(text: &str) -> Option<usize> {
    let mut depth = 0;
    let mut chars = text.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '(' => depth += 1,
            ')' if depth == 1 => return Some(i),
            ')' => depth -= 1,
            '"' => loop {
                match chars.next()?.1 {
                    '"' => break,
                    '\\' => drop(chars.next()),
                    _ => (),
                }
            },
            '\'' => {
                // This can also be a lifetime.
                let mut literal = chars.clone();
                if literal.next()?.1 == '\\' {
                    literal.next();
                }
                if literal.next()?.1 == '\'' {
                    chars = literal;
                }
            }
            _ => (),
        }
    }
    None
}

/// Changes the location of all tokens, so they can use the variables at this location.
fn with_span(tokens: TokenStream, span: Span) -> TokenStream {
    tokens
        .into_iter()
        .map(|token| match token {
            TokenTree::Group(group) => {
                let stream = with_span(group.stream(), span);
                let mut group = proc_macro2::Group::new(group.delimiter(), stream);
                group.set_span(span);
                group.into()
            }
            mut token => {
                token.set_span(span);
                token
            }
        })
        .collect()
}

pub fn cursup(input: TokenStream) -> TokenStream {
    expand(input).unwrap_or_else(syn::Error::into_compile_error)
}

fn expand(input: TokenStream) -> syn::Result<TokenStream> {
    let Input { root, text, args } = syn::parse2(input)?;
    let value = text.value();
    let mut generator = Generator {
        rest: &value,
        span: text.span(),
        root: root.clone(),
        args: args.into_iter(),
        segment: Segment::default(),
        code: TokenStream::new(),
    };
    generator.text(0)?;
    if let Some(arg) = generator.args.next() {
        return Err(syn::Error::new_spanned(arg, "no `{}` uses this value"));
    }

    let code = generator.code;
    let style = style_ident(0);
    Ok(quote_spanned! { Span::mixed_site() => {
        #[allow(unused_mut)]
        let mut text = #root::utils::markup::StyledString::new();
        #[allow(unused_variables)]
        let #style = #root::style::Style::none();
        #code
        text
    }})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error(input: TokenStream) -> String {
        expand(input).unwrap_err().to_string()
    }

    #[test]
    fn mistakes_have_a_message() {
        for (input, expected) in [
            (quote!(c "/bolld{a}"), "unknown style `bolld` in `/bolld{`"),
            (quote!(c "/red+{a}"), "unknown style `` in `/red+{`"),
            (
                quote!(c "/back.bold{a}"),
                "unknown style `back.bold` in `/back.bold{`",
            ),
            (quote!(c "{a}/100{b}"), "unknown style `100` in `/100{`"),
            (quote!(c "/red{a"), "a styled text has no `}` at its end"),
            (
                quote!(c "a}"),
                "unmatched `}`: write `}}` for a literal one",
            ),
            (quote!(c "{a"), "a value has no `}` at its end"),
            (quote!(c "a {}"), "missing a value for `{}`"),
            (quote!(c "a {:.*}" (2)), "missing a value for `{:.*}`"),
            (quote!(c "a" (b)), "no `{}` uses this value"),
            (
                quote!(c "/Default{a}"),
                "unknown style `Default` in `/Default{`",
            ),
            (
                quote!(c "{} {0}" (b)),
                "`{0}` uses the number of an argument: use `{}` or a name",
            ),
            (
                quote!(c "{a:>1$}" (b)),
                "`{a:>1$}` uses the number of an argument: use `{}` or a name",
            ),
            (quote!(c "/(){a}"), "missing a style in `/(){`"),
        ] {
            assert_eq!(error(input.clone()), expected, "{input}");
        }
    }
}
