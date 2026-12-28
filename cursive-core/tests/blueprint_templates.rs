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

/// Defines `Each`, that shows `$row` for each item, with the item in `$item`.
fn context_with_each() -> Context {
    let mut context = Context::new();
    context.store("title", String::from("app"));
    context.register_blueprint("Each", |config, context| {
        let mut layout = LinearLayout::vertical();
        for (i, item) in config["items"].as_array().unwrap().iter().enumerate() {
            let context = context.sub_context(|context| {
                match item.as_str().and_then(|item| item.strip_prefix('$')) {
                    Some(name) => context.store_proxy("item", name),
                    None => context.store_config("item", item.clone()),
                }
            });
            let view: BoxedView = context.resolve(&config["row"])?;
            layout.add_child(view.with_name(format!("row{i}")));
        }
        Ok(BoxedView::boxed(layout))
    });
    context
}

/// Returns the content of each row of an `Each` with 2 items.
fn rows(view: &mut BoxedView) -> [String; 2] {
    ["row0", "row1"].map(|name| {
        view.call_on_name(name, |view: &mut BoxedView| {
            let view = view.get_mut::<TextView>().unwrap();
            view.get_content().source().to_string()
        })
        .unwrap()
    })
}

/// The template writes the items, and the user of the template writes the row.
#[test]
fn inner_scopes_keep_the_variables_of_their_configs() {
    let mut context = context_with_each();
    context.register_blueprint("Menu", |config, context| {
        let items = json!([{"$concat": ["1 ", "$title"]}, "$title"]);
        let template = json!({"Each": {"items": items, "row": "$row"}});
        context.build_template(config, &template)
    });
    for (row, expected) in [
        (json!({"TextView": "$item"}), ["1 T", "T"]),
        (
            json!({"TextView": {"$concat": ["$title", " ", "$item"]}}),
            ["app 1 T", "app T"],
        ),
    ] {
        let config = json!({"Menu": {"title": "T", "row": row}});
        assert_eq!(
            rows(&mut context.build(&config).unwrap()),
            expected,
            "{row}"
        );
    }
}

/// `$alias` always is the `$name` that was visible where `$alias` was stored.
#[test]
fn a_proxy_ignores_inner_scopes() {
    let mut context = Context::new();
    context.store("name", String::from("app"));
    let context = context
        .sub_context(|context| context.store_proxy("alias", "name"))
        .sub_context(|context| context.store_config("name", json!({"$concat": ["$alias", "!"]})));
    let names: Vec<String> = context.resolve(&json!(["$name", "$alias"])).unwrap();
    assert_eq!(names, ["app!", "app"]);
}

/// A config uses the same variables, whether its name is `$greeting` or `$label`.
#[test]
fn a_proxy_to_a_config_keeps_the_variables_of_its_scope() {
    let mut context = Context::new();
    context.store_config("greeting", json!({"$concat": ["Hello ", "$name"]}));
    let context = context.sub_context(|context| {
        context.store("name", String::from("Ada"));
        context.store_proxy("label", "greeting");
    });
    let texts: Vec<String> = context.resolve(&json!(["$greeting", "$label"])).unwrap();
    assert_eq!(texts, ["Hello Ada", "Hello Ada"]);
}

/// Each template gives its argument to the next one.
#[test]
fn a_forwarded_argument_can_use_inner_scopes() {
    let mut context = context_with_each();
    for (name, template) in [
        (
            "Inner",
            json!({"Each": {"items": ["a", "b"], "row": {"TextView": "$text"}}}),
        ),
        ("Outer", json!({"Inner": {"text": "$label"}})),
    ] {
        context.register_blueprint(name, move |config, context| {
            context.build_template(config, &template)
        });
    }
    let config = json!({"Outer": {"label": {"$concat": ["$title", " ", "$item"]}}});
    assert_eq!(
        rows(&mut context.build(&config).unwrap()),
        ["app a", "app b"]
    );
}

/// The template and the app both have a variable `$item`.
#[test]
fn a_variable_as_argument_is_the_one_of_the_caller() {
    let mut context = context_with_each();
    context.store("item", String::from("app"));
    for (name, argument) in [("Quoted", "$text"), ("QuotedDot", "$.")] {
        let items = json!(["a", {"$concat": ["> ", argument]}]);
        let row = json!({"TextView": {"$concat": [argument, " ", "$item"]}});
        let template = json!({"Each": {"items": items, "row": row}});
        context.register_blueprint(name, move |config, context| {
            context.build_template(config, &template)
        });
    }
    for config in [
        json!({"Quoted": {"text": "$item"}}),
        json!({"QuotedDot": "$item"}),
    ] {
        let mut view = context.build(&config).unwrap();
        assert_eq!(rows(&mut view), ["app a", "app > app"], "{config}");
    }
}

#[test]
fn a_function_as_argument_uses_the_variables_of_the_caller() {
    let mut context = context_with_templates();
    context.store_with("greeting", |_, context| {
        context.resolve::<String>(&json!({"$concat": ["hi ", "$title"]}))
    });
    context.register_blueprint("Forward", |config, context| {
        let child = json!({"TextView": {"content": "$text", "with": [{"name": "child"}]}});
        context.build_template(config, &child)
    });
    for text_config in [json!("$greeting"), json!({"$concat": ["$greeting"]})] {
        // The function must not use this title.
        let config = json!({"Forward": {"title": "T", "text": text_config}});
        let mut view = context.build(&config).unwrap();
        assert_eq!(text(&mut view, "child"), "hi app", "{config}");
    }
}
