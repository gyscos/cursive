//! Checks that code outside of `cursive_core` can use the macros of the builder.
#![cfg(feature = "builder")]
// The macros must support bounds in both places.
#![allow(clippy::multiple_bound_locations)]

use cursive_core::{
    Printer, View,
    builder::{Config, Context, Error},
};
use serde_json::json;

/// Not `Resolvable`: it can only come from a variable.
#[derive(Clone, Debug, PartialEq)]
struct Token(u64);

#[derive(Clone, Debug, Default, PartialEq)]
struct TestView {
    kind: String,
    size: u64,
    token: Option<Token>,
}

impl View for TestView {
    fn draw(&self, _: &Printer) {}
}

impl TestView {
    fn new() -> Self {
        Self::default()
    }

    fn set_type(&mut self, kind: String) {
        self.kind = kind;
    }

    fn set_size(&mut self, size: u64) {
        self.size = size;
    }

    fn set_token(&mut self, token: Token) {
        self.token = Some(token);
    }
}

/// Functions with callbacks that depend on other generics.
struct Callbacks;

impl Callbacks {
    // The callback does not use `U`.
    #[cursive_core::callback_helpers]
    fn with_bounds<T: Into<U>, U: From<u64>, F>(mut count: usize, callback: F) -> usize
    where
        T: Iterator,
        F: Fn(&T, T::Item) -> bool + 'static,
    {
        drop(callback);
        count += 1;
        count
    }

    #[cursive_core::callback_helpers]
    fn with_impl<T>(item: T, callback: impl Fn(&T) -> bool + 'static) -> bool
    where
        T: Clone + 'static,
    {
        callback(&item.clone())
    }
}

fn build(context: &Context, name: &str, config: Config) -> Result<TestView, Error> {
    let view = context.build(&json!({ name: config }))?;
    Ok(view.get::<TestView>().unwrap().clone())
}

#[cursive_core::blueprint(TestView::new(), name = "Object")]
struct ObjectBlueprint {
    r#type: String,

    #[blueprint(config = false)]
    token: Token,
}

#[cursive_core::blueprint(TestView::new(), name = "Default")]
struct DefaultBlueprint {
    #[blueprint(config = false, default = Token(7))]
    token: Token,
}

#[cursive_core::blueprint(TestView::new(), name = "Variants")]
enum VariantsBlueprint {
    Empty,
    Size(u64),
    Object { r#type: String },
}

#[test]
fn a_field_can_have_a_keyword_as_name() {
    let mut context = Context::new();
    context.store("token", Token(3));
    let view = build(&context, "Object", json!({"type": "a", "token": "$token"})).unwrap();
    assert_eq!(view.kind, "a");
    assert_eq!(view.token, Some(Token(3)));
}

#[test]
fn a_field_without_config_can_have_a_default() {
    let mut context = Context::new();
    context.store("token", Token(3));
    let token = |config| build(&context, "Default", config).unwrap().token;
    assert_eq!(token(json!({})), Some(Token(7)));
    assert_eq!(token(json!({"token": "$token"})), Some(Token(3)));
}

#[test]
fn an_enum_uses_the_first_variant_that_matches() {
    let context = Context::new();
    let view = |config| build(&context, "Variants", config);
    assert_eq!(view(json!(null)).unwrap(), TestView::new());
    assert_eq!(view(json!(5)).unwrap().size, 5);
    assert_eq!(view(json!({"type": "a"})).unwrap().kind, "a");
    assert!(view(json!([])).is_err());
}

#[test]
fn callback_helpers_keep_the_bounds_of_the_callback() {
    let is_first = Callbacks::with_impl_cb(|item: &u64| *item == 1);
    assert!(Callbacks::with_impl_with_cb(1, is_first));

    type Items = std::ops::Range<u64>;
    let contains = Callbacks::with_bounds_cb(|items: &Items, item| items.contains(&item));
    assert!(contains(&(0..3), 2));
}
