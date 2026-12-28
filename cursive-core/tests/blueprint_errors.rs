//! Checks the messages for mistakes in the config of a view.
#![cfg(feature = "builder")]

use cursive_core::builder::{Config, Context};

/// Builds a view from yaml, and returns the error message.
fn error(yaml: &str) -> String {
    let config: Config = yaml_serde::from_str(yaml).unwrap();
    match Context::new().build(&config) {
        Ok(_) => "no error".into(),
        Err(error) => error.to_string(),
    }
}

/// Checks pairs of a config and its error message.
fn check(cases: &[(&str, &str)]) {
    for (yaml, expected) in cases {
        assert_eq!(error(yaml), *expected, "{yaml}");
    }
}

#[test]
fn errors_show_their_location() {
    check(&[
        (
            "SliderView: {max_value: 3}",
            "SliderView > orientation: missing value",
        ),
        (
            "LinearLayout: {orientation: diagonal}",
            r#"LinearLayout > orientation: Expected horizontal or vertical, found `"diagonal"`"#,
        ),
        (
            "LinearLayout: {children: [DummyView, {Panel: {view: {Button: {label: a}}}}]}",
            "LinearLayout > children[1] > Panel > view > Button > callback: missing value",
        ),
        (
            "TabView: {tabs: [{title: a}]}",
            "TabView > tabs[0] > view: missing value",
        ),
        (
            "Heatmap: {rows: [{series: a}]}",
            r#"Heatmap > rows[0] > series: Expected a list of numbers, found `"a"`"#,
        ),
        (
            "TextView: {with: [full_width, {padding: {left: 1, right: 1, top: 1}}]}",
            "TextView > with[1] > padding > bottom: missing value",
        ),
    ]);
}

#[test]
fn unknown_names_are_errors() {
    check(&[
        (
            "EditView: {contnet: abc}",
            "EditView: unknown key `contnet` (expected: `content`, `on_edit`, `on_submit`, `with`)",
        ),
        // `TextView` tries several variants. Only the one for an object is useful here.
        (
            "TextView: {content: abc, wiht: [full_screen]}",
            "TextView: unknown key `wiht` (expected: `content`, `with`)",
        ),
        (
            "TextView: {with: [{panel: {titel: a}}]}",
            "TextView > with[0] > panel: unknown key `titel` \
             (expected: `title`, `title_position`, `title_delimiters`)",
        ),
        (
            "LinearLayout: {children: [TextVeiw: abc]}",
            "LinearLayout > children[0]: no blueprint named `TextVeiw`",
        ),
        (
            "TextView: {with: [ful_screen]}",
            "TextView > with[0]: no blueprint named `ful_screen`",
        ),
        (
            "EditView: {on_edit: $nope}",
            "EditView > on_edit: no variable named `nope`",
        ),
    ]);
}

#[test]
fn several_views_in_one_object_are_an_error() {
    check(&[
        (
            "{TextView: abc, DummyView: null}",
            "Expected a single name, but got `DummyView`, `TextView`",
        ),
        (
            "TextView: {with: [{full_width: null, full_height: null}]}",
            "TextView > with[0]: Expected a single name, but got `full_height`, `full_width`",
        ),
    ]);
}

#[test]
fn types_are_short() {
    check(&[(
        "Button: {label: a, callback: a}",
        r#"Button > callback: expected a variable of type `Arc<dyn Fn(&mut Cursive) + Send + Sync>`, found `"a"`"#,
    )]);
}

#[test]
fn every_view_can_have_wrappers() {
    for view in [
        "DummyView",
        "TextView",
        "EditView",
        "LinearLayout",
        "StackView",
        "TabView",
    ] {
        assert_eq!(
            error(&format!("{view}: {{with: [full_screen]}}")),
            "no error"
        );
    }
}

#[test]
fn missing_and_duplicate_variables_have_a_message() {
    let config: Config = yaml_serde::from_str("[$b, $a, $b]").unwrap();
    assert_eq!(
        Context::new().validate(&config).unwrap_err().to_string(),
        "missing variables: `a`, `b`; variables used more than once: `b`"
    );
}
