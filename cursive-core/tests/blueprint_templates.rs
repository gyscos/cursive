//! Checks which variables a template and its arguments can use.
#![cfg(feature = "builder")]

use cursive_core::{
    Cursive,
    builder::Context,
    event::{Event, Key},
    view::{Finder, Nameable},
    views::{BoxedView, EditView, LinearLayout, TextView},
};
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

type Callback = Arc<dyn Fn(&mut Cursive) + Send + Sync>;

/// Returns the content of the `TextView` named `name`.
fn text(view: &mut BoxedView, name: &str) -> String {
    view.call_on_name(name, |view: &mut TextView| {
        view.get_content().source().to_string()
    })
    .unwrap()
}

/// Defines a template, that shows `$title` and then `$child`.
fn context_with_templates() -> Context {
    let mut context = Context::new();
    context.store("title", String::from("app"));
    for (name, template) in [
        (
            "Titled",
            json!({"LinearLayout": {"children": [
                {"TextView": {"content": "$title", "with": [{"name": "title"}]}},
                "$child",
            ]}}),
        ),
        (
            "Nested",
            json!({"Titled": {"title": {"$concat": ["nested ", "$title"]}, "child": "$child"}}),
        ),
        (
            "Label",
            json!({"Titled": {"title": "$.", "child": "DummyView"}}),
        ),
        ("SameLabel", json!({"Label": "$."})),
    ] {
        context.register_blueprint(name, move |config, context| {
            context.build_template(config, &template)
        });
    }
    context
}

#[test]
fn template_arguments_use_the_variables_of_the_caller() {
    let child = json!({"TextView": {"content": "$title", "with": [{"name": "child"}]}});
    let mut context = context_with_templates();
    context.store_config("stored", child.clone());
    context.store_config("shown", json!({"$concat": ["the ", "$title"]}));

    for (title, expected) in [
        (json!("T"), "T"),
        (json!("$title"), "app"),
        (json!("$shown"), "the app"),
        // This was an infinite loop.
        (json!({"$concat": ["x ", "$title"]}), "x app"),
    ] {
        // The child can be a config, or a variable that holds one.
        for child in [&child, &json!("$stored")] {
            for (template, prefix) in [("Titled", ""), ("Nested", "nested ")] {
                let config = json!({template: {"title": title, "child": child}});
                let mut view = context.build(&config).unwrap();
                assert_eq!(text(&mut view, "title"), format!("{prefix}{expected}"));
                assert_eq!(text(&mut view, "child"), "app", "{config}");
            }
        }
    }
}

#[test]
fn a_template_can_forward_its_only_argument() {
    for template in ["Label", "SameLabel"] {
        let mut view = context_with_templates()
            .build(&json!({template: "abc"}))
            .unwrap();
        assert_eq!(text(&mut view, "title"), "abc", "{template}");
    }
}

#[test]
fn a_template_argument_does_not_see_itself() {
    let child = json!({"LinearLayout": {"children": ["$child"]}});
    let config = json!({"Titled": {"title": "T", "child": child}});
    let error = context_with_templates().build(&config).err().unwrap();
    assert!(
        error.to_string().ends_with("no variable named `child`"),
        "{error}"
    );
}

/// The callback is an argument of a template, but `$content` only exists inside of the template.
#[test]
fn a_template_can_add_variables_for_its_arguments() {
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    let mut context = Context::new();
    context.store_with("count", move |config, context| {
        let content: String = context.resolve(config)?;
        let counter = Arc::clone(&counter);
        let callback: Callback = Arc::new(move |_| {
            counter.fetch_add(content.len(), Ordering::Relaxed);
        });
        Ok(callback)
    });
    context.register_blueprint("Submit", |config, context| {
        let template = json!({"Button": {
            "label": "Submit",
            "callback": {"$EditView.with_content": {"name": "input", "callback": "$action"}},
        }});
        context.build_template(config, &template)
    });
    let button = context
        .build(&json!({"Submit": {"action": {"$count": "$content"}}}))
        .unwrap();

    let mut siv = Cursive::new();
    siv.add_layer(
        LinearLayout::vertical()
            .child(EditView::new().content("abc").with_name("input"))
            .child(button),
    );
    siv.on_event(Event::Key(Key::Down));
    siv.on_event(Event::Key(Key::Enter));
    assert_eq!(calls.load(Ordering::Relaxed), 3);
}
