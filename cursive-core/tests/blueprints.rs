//! Checks that code outside of `cursive_core` can use the macros of the builder.
#![cfg(feature = "builder")]
// The generated code must not cause warnings in user code.
#![deny(unused, nonstandard_style)]

use cursive_core::{
    Printer, Vec2, View,
    buffer::PrintBuffer,
    builder::{Config, Context, Error},
    direction::Direction,
    event::{Event, Key},
    style::{Color, ColorType},
    views::{BoxedView, ResizedView},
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

    fn with_type(kind: Option<String>) -> Self {
        let mut view = Self::new();
        view.set_type(kind.unwrap_or_else(|| "none".into()));
        view
    }

    fn set_type(&mut self, kind: String) {
        self.kind = kind;
    }

    fn set_size(&mut self, size: u64) {
        self.size = size;
    }

    fn set_dimensions(&mut self, size: cursive_core::Vec2) {
        self.size = (size.x * size.y) as u64;
    }

    fn set_theme(&mut self, theme: cursive_core::theme::Theme) {
        self.size = theme.shadow.into();
    }

    fn set_even_size(&mut self, size: u64) -> Result<(), std::fmt::Error> {
        if size % 2 == 1 {
            return Err(std::fmt::Error);
        }
        self.size = size;
        Ok(())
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

    #[blueprint(setter = set_type("on".into()), config_name = "is_on")]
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
struct Callbacks(u64);

impl Callbacks {
    // The callback does not use `U`.
    #[cursive_core::callback_helpers]
    fn with_bounds<T: Iterator + 'static, U: 'static, F>(mut count: usize, callback: F) -> usize
    where
        T::Item: Into<U>,
        F: Fn(&T, T::Item) -> bool + 'static,
    {
        drop(callback);
        count += 1;
        count
    }

    // `Item` is a parameter and an associated type.
    #[cursive_core::callback_helpers]
    fn same_names<Item: 'static, I, F>(
        #[allow(non_snake_case)] maxItems: usize,
        items: I,
        callback: F,
    ) where
        I: Iterator<Item = Item> + 'static,
        F: Fn(&mut dyn Iterator<Item = u64>) + 'static,
    {
        callback(&mut (0..items.take(maxItems).count() as u64));
    }

    // The callback does not use the generic `Error`.
    #[cursive_core::callback_helpers]
    fn on_error<Error, F>(_source: Error, callback: F)
    where
        F: Fn(&dyn std::error::Error) + 'static,
    {
        callback(&std::fmt::Error);
    }

    #[cursive_core::callback_helpers]
    #[allow(clippy::toplevel_ref_arg)]
    fn with_ref(ref text: String, callback: impl Fn(&str) -> usize + 'static) -> usize {
        callback(text)
    }

    // The generated function also needs a name for the type of the callback.
    #[cursive_core::callback_helpers]
    fn with_generic_f<F: 'static>(item: F, callback: impl Fn(&F) -> u64 + 'static) -> u64 {
        callback(&item)
    }

    #[cursive_core::callback_helpers]
    fn with_lifetime<F>(callback: F) -> usize
    where
        for<'a> F: Fn(&'a str) -> &'a str + 'static,
    {
        callback("abc").len()
    }

    #[cursive_core::callback_helpers]
    fn with_impl<T>(item: T, callback: impl Fn(&T) -> bool + 'static) -> bool
    where
        T: Clone + 'static,
    {
        callback(&item.clone())
    }

    #[cursive_core::callback_helpers]
    fn with_self(mut self, callback: impl Fn(u64) -> u64 + 'static) -> Self {
        self.0 = callback(self.0);
        self
    }

    #[cursive_core::callback_helpers]
    fn with_array<'a, const N: usize, F>(items: &'a [u64; N], callback: F) -> u64
    where
        F: Fn(&'a [u64; N]) -> u64,
        F::Output: Copy,
    {
        callback(items)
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
        F: Fn(T, u32) -> bool + 'static,
    {
        callback(item, 1)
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

#[cursive_core::blueprint(TestView::new(), name = "Optional")]
struct OptionalBlueprint {
    #[blueprint(config = false)]
    token: Option<Token>,
}

#[cursive_core::blueprint(TestView::new(), name = "OptionalDefault")]
struct OptionalDefaultBlueprint {
    #[blueprint(config = false, default = Some(Token(7)))]
    token: Option<Token>,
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
    let lints = view("Lints", json!({"maxSize": 4, "is_on": true}));
    assert_eq!((lints.size, lints.kind.as_str()), (4, "on"));
}

#[test]
fn an_optional_field_without_config_can_be_missing() {
    let mut context = Context::new();
    context.store("token", Token(3));
    let view = |name, config| build(&context, name, config).unwrap();
    assert_eq!(view("Optional", json!({})).token, None);
    assert_eq!(
        view("Optional", json!({"token": "$token"})).token,
        Some(Token(3))
    );
    assert_eq!(view("OptionalDefault", json!({})).token, Some(Token(7)));
    assert_eq!(
        view("OptionalDefault", json!({"token": "$token"})).token,
        Some(Token(3))
    );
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
    let double = Callbacks::with_self_cb(|number| number * 2);
    assert_eq!(Callbacks(2).with_self_with_cb(double).0, 4);

    let sum = Callbacks::with_array_cb(|items: &[u64; 2]| items.iter().sum());
    assert_eq!(Callbacks::with_array_with_cb(&[1, 2], sum), 3);

    let on_error = Callbacks::on_error_cb(|error| assert!(!error.to_string().is_empty()));
    Callbacks::on_error_with_cb((), on_error);

    let next = Callbacks::with_generic_f_cb(|number: &u64| number + 1);
    assert_eq!(Callbacks::with_generic_f_with_cb(1, next), 2);

    let tail = Callbacks::with_lifetime_cb(|text| &text[1..]);
    assert_eq!(Callbacks::with_lifetime_with_cb(tail), 2);

    let length = Callbacks::with_ref_cb(|text: &str| text.len());
    assert_eq!(Callbacks::with_ref_with_cb("abc".into(), length), 3);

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

    let sum = Callbacks::same_names_cb(|items| assert_eq!(items.sum::<u64>(), 1));
    Callbacks::same_names_with_cb(2, ["a", "b", "c"].into_iter(), sum);

    let is_one = Callbacks::type_cb(|item: u64, side: u32| item == 1 && side == 1);
    assert!(Callbacks::type_with_cb::<_, u64>(1, is_one));
}

/// Reads its entire config as one value.
#[cursive_core::blueprint(TestView::new(), name = "Whole")]
struct WholeBlueprint(#[blueprint(setter = set_dimensions)] cursive_core::Vec2);

#[cursive_core::blueprint(TestView::new(), name = "Themed")]
struct ThemedBlueprint(#[blueprint(setter = set_theme)] cursive_core::theme::Theme);

#[test]
fn a_view_that_is_one_value_can_have_wrappers() {
    let context = Context::new();
    for config in [
        json!({"Whole": {"x": 1, "y": 2, "with": ["full_screen"]}}),
        json!({"Themed": {"shadow": false, "with": ["full_screen"]}}),
    ] {
        context.build(&config).unwrap();
    }
}

#[cursive_core::blueprint(TestView::new(), name = "Fallible")]
struct FallibleBlueprint {
    #[blueprint(setter = set_even_size, on_err = "Must be even", config_name = "even")]
    size: Option<u64>,

    #[blueprint(foreach = set_even_size(all), on_err = "All must be even")]
    all: Option<Vec<u64>>,
}

#[cursive_core::blueprint(TestView::new(), name = "FallibleValue")]
struct FallibleValueBlueprint(#[blueprint(setter = set_even_size, on_err = "Must be even")] u64);

#[test]
fn a_setter_can_fail() {
    let context = Context::new();
    assert_eq!(
        build(&context, "Fallible", json!({"even": 2}))
            .unwrap()
            .size,
        2
    );
    assert_eq!(build(&context, "FallibleValue", json!(4)).unwrap().size, 4);
    for (name, config, expected) in [
        (
            "Fallible",
            json!({"even": 1}),
            "Fallible > even: Must be even, found `1`",
        ),
        (
            "Fallible",
            json!({"all": [2, 3]}),
            "Fallible > all: All must be even, found `[2,3]`",
        ),
        (
            "FallibleValue",
            json!(3),
            "FallibleValue: Must be even, found `3`",
        ),
    ] {
        let error = build(&context, name, config).unwrap_err();
        assert_eq!(error.to_string(), expected);
    }
}

#[derive(Debug, PartialEq)]
struct Named {
    text: String,
    count: u64,
}

/// A wrapper that keeps the values that it gets.
struct TestWrapper {
    view: BoxedView,
    named: Named,
}

impl View for TestWrapper {
    fn draw(&self, printer: &Printer) {
        self.view.draw(printer);
    }
}

impl TestWrapper {
    fn new(view: BoxedView) -> Self {
        let named = Named {
            text: String::new(),
            count: 0,
        };
        Self { view, named }
    }

    fn with_text(view: BoxedView, text: String) -> Self {
        let mut wrapper = Self::new(view);
        wrapper.set_text(text);
        wrapper
    }

    fn set_view(&mut self, view: BoxedView) {
        self.view = view;
    }

    fn set_text(&mut self, text: String) {
        self.named.text = text;
    }

    fn set_count(&mut self, count: u64) {
        self.named.count = count;
    }
}

#[cursive_core::blueprint(with = "no_option", TestWrapper::new)]
struct NoOptionWrapper;

#[cursive_core::blueprint(with = "one_value", |view| TestWrapper::new(view))]
struct OneValueWrapper(#[blueprint(setter = set_text)] String);

#[cursive_core::blueprint(with = "fields", TestWrapper::new)]
struct FieldsWrapper {
    #[blueprint(setter = set_text, config_name = "text")]
    view: String,
    count: Option<u64>,
}

#[cursive_core::blueprint(with = "variants", TestWrapper::new)]
enum VariantsWrapper {
    Empty,
    Text(String),
    Object { count: u64 },
}

#[cursive_core::blueprint(with = "constructor", |child| ResizedView::with_fixed_width(size.x, child))]
struct Size(cursive_core::Vec2);

#[cursive_core::blueprint(TestWrapper::new(child), name = "Both")]
struct BothBlueprint {
    #[blueprint(with = "both")]
    child: BoxedView,
    text: Option<String>,
}

/// The wrapped view can also use a setter.
#[cursive_core::blueprint(
    TestWrapper::new(BoxedView::boxed(TestView::new())),
    name = "BothSetter"
)]
struct BothSetterBlueprint {
    #[blueprint(with = "both_setter")]
    view: BoxedView,
}

#[cursive_core::blueprint(TestView::with_type(kind), name = "OptionalArgument")]
struct OptionalArgumentBlueprint {
    kind: Option<String>,
}

#[test]
fn a_constructor_argument_can_be_optional() {
    let kind = |config| {
        build(&Context::new(), "OptionalArgument", config)
            .unwrap()
            .kind
    };
    assert_eq!(kind(json!({})), "none");
    assert_eq!(kind(json!({"kind": "a"})), "a");
}

#[test]
fn one_struct_can_define_a_view_and_its_wrapper() {
    let named = |view: BoxedView| {
        let view = view.get::<TestWrapper>().unwrap();
        assert!(view.view.is::<TestView>());
        view.named.text.clone()
    };
    let build = |config| Context::new().build(&config).unwrap();

    assert_eq!(
        named(build(json!({"Both": {"child": "NoField", "text": "a"}}))),
        "a"
    );
    assert_eq!(named(wrap(json!({"both": {"text": "a"}})).unwrap()), "a");
    assert_eq!(named(wrap(json!("both")).unwrap()), "");
    named(wrap(json!("both_setter")).unwrap());

    assert_eq!(
        wrap(json!({"both": {"child": "NoField"}}))
            .err()
            .unwrap()
            .to_string(),
        "NoField > with[0] > both: unknown key `child` (expected: `text`)",
    );
}

#[cursive_core::blueprint(with = "formatted", |mut view| {
    view.layout(Vec2::new(1, 1));
    TestWrapper::with_text(view, format!("{prefix}-{}", suffix))
})]
struct FormattedWrapper {
    prefix: String,
    suffix: String,
}

#[test]
fn a_closure_can_use_fields_in_any_expression() {
    let view = wrap(json!({"formatted": {"prefix": "a", "suffix": "b"}})).unwrap();
    assert_eq!(view.get::<TestWrapper>().unwrap().named.text, "a-b");
}

fn wrap(wrapper: Config) -> Result<BoxedView, Error> {
    Context::new().build(&json!({"NoField": {"with": [wrapper]}}))
}

#[test]
fn a_blueprint_can_define_a_wrapper() {
    for (wrapper, text, count) in [
        (json!("no_option"), "", 0),
        (json!({"one_value": "a"}), "a", 0),
        (json!({"fields": {"text": "a"}}), "a", 0),
        (json!({"fields": {"text": "a", "count": 2}}), "a", 2),
        (json!("variants"), "", 0),
        (json!({"variants": "a"}), "a", 0),
        (json!({"variants": {"count": 2}}), "", 2),
    ] {
        let view = wrap(wrapper.clone()).unwrap();
        let view = view.get::<TestWrapper>().unwrap();
        let text = text.to_string();
        assert_eq!(view.named, Named { text, count }, "{wrapper}");
        assert!(view.view.is::<TestView>(), "{wrapper}");
    }

    let view = wrap(json!({"constructor": [3, 4]})).unwrap();
    assert!(view.is::<ResizedView<BoxedView>>());
}

#[test]
fn a_wrapper_refuses_unknown_keys() {
    for (wrapper, expected) in [
        (
            json!({"no_option": {"a": 1}}),
            "NoField > with[0] > no_option: unknown key `a`",
        ),
        (
            json!({"fields": {"text": "a", "with": []}}),
            "NoField > with[0] > fields: unknown key `with` (expected: `text`, `count`)",
        ),
    ] {
        assert_eq!(wrap(wrapper).err().unwrap().to_string(), expected);
    }
}

#[test]
fn a_wrapper_can_use_the_config_of_a_template() {
    let template = json!({
        "NoField": {"with": [{"circular_focus": "$focus"}, {"scroll": "$scroll"}]}
    });
    for config in [
        json!({"focus": "tab", "scroll": "x"}),
        json!({"focus": {"arrows": true}, "scroll": {"x": true}}),
        json!({"focus": ["tab", "arrows"], "scroll": true}),
    ] {
        Context::new().build_template(&config, &template).unwrap();
    }
}

/// Returns which keys the view uses, after it tries to take the focus.
fn uses(view: &mut BoxedView, keys: [Key; 3]) -> [bool; 3] {
    view.layout(Vec2::new(5, 5));
    // A view that cannot scroll refuses the focus.
    let _ = view.take_focus(Direction::none());
    keys.map(|key| view.on_event(Event::Key(key)).is_consumed())
}

#[test]
fn circular_focus_wraps_the_given_keys() {
    for (config, [tab, up_down, left_right]) in [
        (json!(null), [false, false, false]),
        (json!("tab"), [true, false, false]),
        (json!("up_down"), [false, true, false]),
        (json!("left_right"), [false, false, true]),
        (json!("arrows"), [false, true, true]),
        (json!(["tab", "left_right"]), [true, false, true]),
        (json!({"arrows": true}), [false, true, true]),
        (json!({"up_down": true}), [false, true, false]),
        (
            json!({"tab": true, "arrows": false, "up_down": true}),
            [true, false, false],
        ),
    ] {
        let config = json!({"Checkbox": {"with": [{"circular_focus": config}]}});
        let mut view = Context::new().build(&config).unwrap();
        assert_eq!(
            uses(&mut view, [Key::Tab, Key::Down, Key::Right]),
            [tab, up_down, left_right],
            "{config}"
        );
    }
}

#[test]
fn scroll_uses_the_given_axes() {
    for (config, [x, y]) in [
        (json!(null), [false, true]),
        (json!(false), [false, false]),
        (json!("x"), [true, false]),
        (json!("y"), [false, true]),
        (json!(["x", "y"]), [true, true]),
        (json!([true, false]), [true, false]),
        (json!({"x": true}), [true, false]),
    ] {
        let config = json!({"DummyView": {"with": [{"fixed_size": [20, 20]}, {"scroll": config}]}});
        let mut view = Context::new().build(&config).unwrap();
        assert_eq!(
            uses(&mut view, [Key::Right, Key::Down, Key::Tab]),
            [x, y, false],
            "{config}"
        );
    }
}

#[test]
fn panel_accepts_a_title() {
    for (config, title) in [
        (json!(null), None),
        (json!("abc"), Some("abc")),
        (json!({"title": "abc"}), Some("abc")),
    ] {
        let config = json!({"DummyView": {"with": [{"panel": config}]}});
        let mut view = Context::new().build(&config).unwrap();
        let size = Vec2::new(12, 3);
        let mut buffer = PrintBuffer::new();
        buffer.resize(size);
        let buffer = std::cell::RefCell::new(buffer);
        view.layout(size);
        let theme = cursive_core::theme::load_default();
        view.draw(&Printer::new(size, &theme, &buffer));

        let buffer = buffer.borrow();
        let bar: String = (0..size.x)
            .filter_map(|x| buffer.cell_text(Vec2::new(x, 0)))
            .collect();
        let bar = bar.trim_matches(|c: char| !c.is_alphanumeric());
        assert_eq!(bar, title.unwrap_or_default(), "{config}");
    }
}

#[test]
fn a_heatmap_scale_is_read_once() {
    let mut context = Context::new();
    context.store_once("colors", vec![ColorType::Color(Color::Rgb(1, 2, 3))]);
    context
        .build(&json!({"Heatmap": {"scale": "$colors"}}))
        .unwrap();
}
