//! Checks the messages for mistakes in the config of a view.
#![cfg(feature = "builder")]

use cursive_core::{
    builder::{Config, Context, Error},
    views::BoxedView,
};
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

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
            "Chart: {plots: [{line: [1], fill: {vertical: [rde]}}]}",
            r#"Chart > plots[0] > fill > vertical[0]: Unrecognized color type, found `"rde"`"#,
        ),
        (
            "Chart: {plots: [{line: [1], fill: {steps: [[0, red], [1, rde]]}}]}",
            r#"Chart > plots[0] > fill > steps[1]: Unrecognized color type, found `"rde"`"#,
        ),
        (
            "GradientView: {view: DummyView, gradient: {radial: {center: [0.5, 0.5], gradient: [red, $nope]}}}",
            r#"GradientView > gradient > radial > gradient: no variant matches, found `["red","$nope"]`: [1]: no variable named `nope`; [0]: Expected array, found `"red"`"#,
        ),
        (
            "ResizedView: {view: DummyView, width: {fixed: $nope}}",
            "ResizedView > width > fixed: no variable named `nope`",
        ),
        (
            "Heatmap: {rows: [{series: a}]}",
            r#"Heatmap > rows[0] > series: Expected a list of numbers, found `"a"`"#,
        ),
        (
            "TextView: {with: [full_width, {padding: {left: $nope}}]}",
            "TextView > with[1] > padding > left: no variable named `nope`",
        ),
    ]);
}

#[test]
fn errors_inside_of_variables_are_shown() {
    let mut context = Context::new();
    context.store_config("children", json!([{"Button": {"label": "a"}}]));
    let config = json!({"LinearLayout": {"children": "$children"}});
    assert_eq!(
        context.build(&config).err().unwrap().to_string(),
        "LinearLayout > children[0] > Button > callback: missing value"
    );

    check(&[
        (
            "TabView: {tabs: $nope}",
            "TabView > tabs: no variable named `nope`",
        ),
        (
            "TextView: {$concat: [a, {$nope: b}]}",
            "TextView > $concat[1] > $nope: no variable named `nope`",
        ),
    ]);
}

#[test]
fn errors_are_about_the_most_likely_variant() {
    check(&[
        (
            "TextView: {with: [{layer: {dark: rde}}]}",
            r#"TextView > with[0] > layer > dark: Expected base color, found `"rde"`"#,
        ),
        (
            "TextView: {with: [{layer: {color: rde}}]}",
            r#"TextView > with[0] > layer > color: Could not parse color, found `"rde"`"#,
        ),
        (
            "TextView: {with: [{theme: {styles: {highlight: {front: rde, back: red}}}}]}",
            r#"TextView > with[0] > theme > styles > highlight > front: Unrecognized color type, found `"rde"`"#,
        ),
        (
            "TextView: {with: [{layer: {rgb: [1, 2]}}]}",
            "TextView > with[0] > layer > rgb: Expected array of size 3, found `[1,2]`",
        ),
        (
            "TextView: {with: [{layer: {front: red}}]}",
            "TextView > with[0] > layer > back: missing value",
        ),
    ]);
}

/// Without this, the time to report an error doubles with each level of nested variables.
#[test]
fn a_failed_variable_is_read_once() {
    let reads = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&reads);
    let mut context = Context::new();
    context.store_with("children", move |_, _| -> Result<Vec<BoxedView>, _> {
        counter.fetch_add(1, Ordering::Relaxed);
        Err(Error::MakerFailed("not today".into()))
    });
    let config = json!({"LinearLayout": {"children": "$children"}});
    assert_eq!(
        context.build(&config).err().unwrap().to_string(),
        "LinearLayout > children: not today"
    );
    assert_eq!(reads.load(Ordering::Relaxed), 1);
}

#[test]
fn wrong_shapes_are_errors() {
    check(&[
        (
            "TabView: {tabs: [foo]}",
            r#"TabView > tabs[0]: Expected an object (keys: `title`, `view`), found `"foo"`"#,
        ),
        (
            "TextView: {with: full_screen}",
            r#"TextView > with: Expected a list of wrappers, found `"full_screen"`"#,
        ),
        (
            "Dialog: {title: a, buttons: [{Ok: $Cursive.quit, No: $Cursive.quit}]}",
            "Dialog > buttons[0]: Expected a single name, but got `No`, `Ok`",
        ),
        (
            "LinearLayout: [DummyView]",
            r#"LinearLayout: Expected an object (keys: `orientation`, `children`, `focus`, `with`), found `["DummyView"]`"#,
        ),
        (
            "TextView: {with: [{hideable: false}]}",
            "TextView > with[0] > hideable: Expected an object (keys: `visible`), found `false`",
        ),
        (
            "TextView: {with: [{full_screen: false}]}",
            "TextView > with[0] > full_screen: Expected no value, found `false`",
        ),
    ]);
}

#[test]
fn texts_cannot_hide_a_wrong_variable() {
    check(&[
        ("TextView: $nmae", "TextView: no variable named `nmae`"),
        (
            "Button: {label: $nmae, callback: $Cursive.quit}",
            "Button > label: no variable named `nmae`",
        ),
        (
            "TextView: {$concat: [a, $nmae]}",
            "TextView > $concat[1]: no variable named `nmae`",
        ),
        ("TextView: $$5.00", "no error"),
    ]);
}

#[test]
fn wrong_gradients_are_errors() {
    let gradient = |gradient: &str| {
        error(&format!(
            "GradientView: {{view: DummyView, gradient: {{radial: {{center: [0, 0], gradient: {gradient}}}}}}}"
        ))
    };
    for (config, expected) in [
        ("[]", "Expected at least one color, found `[]`"),
        (
            "{points: []}",
            "points: Expected at least one point, found `[]`",
        ),
        (
            "{points: [[0.5]]}",
            "points[0]: Expected array of size 2, found `[0.5]`",
        ),
        (
            "{points: [[0.5, red, blue]]}",
            r#"points[0]: Expected array of size 2, found `[0.5,"red","blue"]`"#,
        ),
    ] {
        let error = gradient(config);
        assert!(error.ends_with(expected), "{config}: {error}");
    }
}

#[test]
fn wrong_palette_colors_are_errors() {
    for wrapper in ["theme", "theme_overlay"] {
        for (palette, expected) in [
            (
                "{primary: rde}",
                r#"primary: Could not parse color, found `"rde"`"#,
            ),
            (
                "{charts: {axis: rde}}",
                r#"charts.axis: Could not parse color, found `"rde"`"#,
            ),
            ("{primary: red, charts: {axis: blue}}", "no error"),
        ] {
            let error = error(&format!(
                "TextView: {{with: [{{{wrapper}: {{palette: {palette}}}}}]}}"
            ));
            assert!(error.ends_with(expected), "{wrapper} {palette}: {error}");
        }
    }
}

#[test]
fn the_callback_of_with_content_is_checked() {
    check(&[
        (
            "Button: {label: a, callback: {$EditView.with_content: {name: a, calback: $b}}}",
            "Button > callback > $EditView.with_content: unknown key `calback` \
             (expected: `name`, `callback`)",
        ),
        (
            "Button: {label: a, callback: {$EditView.with_content: {name: a}}}",
            "Button > callback > $EditView.with_content > callback: missing value",
        ),
    ]);
}

#[test]
fn all_keys_of_a_view_are_valid() {
    let nothing = "with: null";
    for yaml in [
        "LinearLayout: {orientation: vertical, children: [], focus: null, NOTHING}",
        "TabView: {tabs: [{title: a, view: DummyView}], bar_placement: top, bar_align: center, \
         show_bar: true, active: 0, NOTHING}",
        "StackView: {children: [{child: DummyView, modal: true, placement: fullscreen, \
         position: {x: center, y: center}}], NOTHING}",
        "Heatmap: {rows: [{label: a, series: [1]}], range: auto, scale: [red], \
         legend: {low: a, high: b}, NOTHING}",
        "View: {view: DummyView, NOTHING}",
        "TextView: {$concat: [a], with: [full_width]}",
        "TextView: {with: [{panel: {title: a, title_position: center, title_delimiters: true}}]}",
        "Button: {label: a, callback: {$EditView.with_content: {name: a, callback: $Cursive.quit}}}",
        "TextView: {with: [{circular_focus: null}]}",
        "TextView: {with: [{full_screen: true}, {theme: {palette: {primary: null, a: {b: red}}}}]}",
        "TextView: {with: [shadow, tracked, last_size, full_screen, full_width, full_height]}",
        "TextView: {with: [{scroll: {x: true, y: true}}, {enableable: {enabled: true}}]}",
        "TextView: {with: [{circular_focus: {tab: true, arrows: true}}, {hideable: {visible: true}}]}",
        "TextView: {with: [{circular_focus: {tab: true, left_right: true, up_down: true}}]}",
        "TextView: {with: [{focus_tracker: {on_focus: null, on_focus_lost: null}}]}",
        "TextView: {with: [{theme_overlay: {shadow: true, borders: simple, glyphs: null, \
         palette: {}, styles: {}}}]}",
        "TextView: {with: [{theme: {shadow: true, borders: simple, palette: {}, styles: {}}}]}",
    ] {
        let yaml = yaml.replace("NOTHING", nothing);
        assert_eq!(error(&yaml), "no error", "{yaml}");
    }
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
            "Dialog: {buttons: [], padding: {lfet: 1}}",
            "Dialog > padding: unknown key `lfet` (expected: `left`, `right`, `top`, `bottom`)",
        ),
        (
            "TextView: {with: [{panel: {titel: a}}]}",
            "TextView > with[0] > panel: unknown key `titel` \
             (expected: `title`, `title_position`, `title_delimiters`)",
        ),
        (
            "TextView: {with: [{shadow: {top_padding: false}}]}",
            "TextView > with[0] > shadow: unknown key `top_padding`",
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

#[test]
fn themes_and_wrappers_are_checked() {
    for (wrapper, expected) in [
        ("theme: dark", "Expected an object"),
        ("theme: {pallete: {}}", "unknown key `pallete`"),
        (
            "circular_focus: 5",
            "Expected a string, a list or an object",
        ),
        ("full_screen: false", "Expected no value"),
        (
            "theme: {palette: {primary: {$nope: red}}}",
            "no variable named `nope`",
        ),
        (
            "theme: {styles: {primary: {$nope: red}}}",
            "no variable named `nope`",
        ),
        (
            "theme_overlay: {palette: {primary: {parent: $nope}}}",
            "no variable named `nope`",
        ),
        (
            "theme: {styles: {a: {front: {custom: $nope}}}}",
            "no variable named `nope`",
        ),
    ] {
        let error = error(&format!("TextView: {{with: [{{{wrapper}}}]}}"));
        assert!(error.contains(expected), "{wrapper}: {error}");
    }
}

#[test]
fn a_text_with_a_dollar_has_a_hint() {
    for text in ["$5.00", "$", "$ ls"] {
        let error = error(&format!("TextView: '{text}'"));
        assert!(error.contains("write `$$`"), "{error}");
    }
    assert_eq!(error("TextView: $$5.00"), "no error");
}
