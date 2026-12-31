#![cfg(feature = "markdown")]

use cursive_core::utils::markup::markdown;

#[test]
fn simplify_preserves_generated_markdown_spans() {
    for input in [
        "# Heading",
        "[link](url)",
        "one\n\ntwo",
        "- item",
        "```\ncode\n```",
    ] {
        let mut text = markdown::parse(input);
        let expected = text.clone().canonical();
        text.simplify();
        assert_eq!(text.canonical(), expected, "{input}");
    }
}
