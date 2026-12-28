//! Checks that code outside of `cursive_core` can use the macros of the builder.
#![cfg(feature = "builder")]
// The generated code must not cause warnings in user code.
#![deny(unused, nonstandard_style)]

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

    fn with_size(size: u64) -> Self {
        let mut view = Self::new();
        view.set_size(size);
        view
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

#[cursive_core::blueprint(TestView::new(), name = "NoField")]
struct NoFieldBlueprint();

#[cursive_core::blueprint(TestView::new(), name = "Lints")]
struct LintsBlueprint {
    #[blueprint(setter = set_size)]
    maxSize: u64,

    #[blueprint(setter = set_type("on".into()))]
    enabled: Option<bool>,
}

/// Defines a blueprint where a macro gives the name of the constructor argument.
macro_rules! sized_blueprint {
    ($size:ident) => {
        #[cursive_core::blueprint(TestView::with_size(size), name = "Macro")]
        struct MacroBlueprint {
            $size: u64,
        }
    };
}

sized_blueprint!(size);

trait Shape {
    type F: Copy;
}

impl Shape for u64 {
    type F = u32;
}

/// Functions with callbacks that depend on other generics.
struct Callbacks;

impl Callbacks {
    // The callback does not use `U`.
    #[cursive_core::callback_helpers]
    fn with_bounds<T: Iterator + Into<U> + 'static, U: From<u64>, F>(
        mut count: usize,
        callback: F,
    ) -> usize
    where
        F: Fn(&T, T::Item) -> bool + 'static,
    {
        drop(callback);
        count += 1;
        count
    }

    // `Item` is a parameter and an associated type.
    #[cursive_core::callback_helpers]
    fn same_names<Item, I, F>(#[allow(non_snake_case)] maxItems: usize, items: I, callback: F)
    where
        Item: 'static,
        I: Iterator<Item = Item> + 'static,
        F: Fn(I::Item) + 'static,
    {
        items.take(maxItems).for_each(callback);
    }

    #[cursive_core::callback_helpers]
    fn with_impl<T>(item: T, callback: impl Fn(&T) -> bool + 'static) -> bool
    where
        T: Clone + 'static,
    {
        callback(&item.clone())
    }

    // Neither `T` nor the callback has to be `'static`.
    #[cursive_core::callback_helpers]
    fn borrowing<T, F: Fn(&T) -> usize>(item: T, callback: F) -> usize {
        callback(&item)
    }

    // The associated type has the same name as the type of the callback, which does not use `U`.
    #[cursive_core::callback_helpers]
    fn r#type<T, U: From<u64>, F>(item: T, callback: F) -> bool
    where
        T: Shape<F = u32> + Into<U> + 'static,
        F: Fn(T, T::F) -> bool + 'static,
    {
        callback(item, 1)
    }
}

struct Items<T>(T);

impl<T> Items<T> {
    #[cursive_core::callback_helpers]
    fn each<F>(items: T, callback: F) -> bool
    where
        T: Iterator + 'static,
        F: Fn(T::Item) -> bool + 'static,
    {
        Self(items).0.all(callback)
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

#[allow(non_upper_case_globals)]
const value: u64 = 9;

#[cursive_core::blueprint(TestView::new(), name = "DefaultName")]
struct DefaultNameBlueprint {
    #[blueprint(default = value)]
    size: u64,

    // `gen` is a keyword since the edition 2024.
    #[blueprint(default = value, setter = set_size)]
    r#gen: u64,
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
fn a_default_can_use_any_name() {
    let view = build(&Context::new(), "DefaultName", json!({})).unwrap();
    assert_eq!(view.size, 9);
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
fn unusual_fields_work() {
    let context = Context::new();
    let view = |name, config| build(&context, name, config).unwrap();
    assert_eq!(view("NoField", json!(null)), TestView::new());
    assert_eq!(view("Macro", json!({"size": 2})).size, 2);
    let lints = view("Lints", json!({"maxSize": 4, "enabled": true}));
    assert_eq!((lints.size, lints.kind.as_str()), (4, "on"));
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

    let contains =
        Callbacks::with_bounds_cb(|items: &std::ops::Range<u64>, item| items.contains(&item));
    assert!(contains(&(0..3), 2));

    let text = String::from("abc");
    let len = Callbacks::borrowing_cb(|text: &&str| text.len());
    assert_eq!(len(&"ab"), 2);
    let len = std::sync::Arc::new(|text: &&str| text.len());
    assert_eq!(Callbacks::borrowing_with_cb(text.as_str(), len), 3);

    let positive = Callbacks::same_names_cb::<_, u64, std::vec::IntoIter<u64>>(|i| assert!(i > 0));
    Callbacks::same_names_with_cb(1, vec![1, 0].into_iter(), positive);

    let is_one = Callbacks::type_cb(|item: u64, side: u32| item == 1 && side == 1);
    assert!(Callbacks::type_with_cb::<_, u64>(1, is_one));

    let is_even = Items::<std::ops::Range<u64>>::each_cb(|item| item % 2 == 0);
    assert!(!Items::each_with_cb(0..2, is_even));
}
