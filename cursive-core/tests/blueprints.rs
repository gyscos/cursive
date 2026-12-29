//! Checks that code outside of `cursive_core` can use the macros of the builder.
#![cfg(feature = "builder")]
// The generated code must not cause warnings in user code.
#![deny(unused, nonstandard_style)]

use cursive_core::{
    Cursive, Printer, Vec2, View,
    buffer::PrintBuffer,
    builder::{Config, Context, Error, Resolvable},
    direction::Direction,
    event::{Event, Key},
    style::{Color, ColorType},
    theme,
    view::Nameable,
    views::{BoxedView, EditView, ResizedView, TextView},
};
use serde_json::json;
use std::{
    cell::RefCell,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

type Callback = Arc<dyn Fn(&mut Cursive) + Send + Sync>;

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

fn draw(view: &mut dyn View, size: Vec2) -> PrintBuffer {
    let mut buffer = PrintBuffer::new();
    buffer.resize(size);
    let buffer = RefCell::new(buffer);
    view.layout(size);
    view.draw(&Printer::new(size, &theme::load_default(), &buffer));
    buffer.into_inner()
}

/// Checks that both views have the same size, and draw the same cells.
fn assert_same(view: &mut dyn View, expected: &mut dyn View, message: &str) {
    let size = Vec2::new(12, 6);
    assert_eq!(
        view.required_size(size),
        expected.required_size(size),
        "{message}"
    );
    let (cells, expected_cells) = (draw(view, size), draw(expected, size));
    for (y, x) in (0..size.y).flat_map(|y| (0..size.x).map(move |x| (y, x))) {
        let pos = Vec2::new(x, y);
        assert_eq!(
            cells.cell_text(pos),
            expected_cells.cell_text(pos),
            "{message} at {pos:?}"
        );
        assert_eq!(
            cells.cell_style(pos),
            expected_cells.cell_style(pos),
            "{message} at {pos:?}"
        );
    }
}

#[test]
fn wrappers_build_the_same_views_as_the_code() {
    use cursive_core::{style::ColorStyle, view::Margins, views::*};

    fn text() -> TextView {
        TextView::new("abc def")
    }

    let red = ColorType::Color(Color::Rgb(255, 0, 0));
    let mut red_layer = Layer::new(text());
    red_layer.set_color(ColorStyle::new(red, red));
    let mut theme = theme::Theme::default();
    theme.palette[theme::PaletteColor::View] = Color::Rgb(255, 0, 0);

    let cases: Vec<(Config, Box<dyn View>)> = vec![
        (
            json!("full_screen"),
            Box::new(ResizedView::with_full_screen(text())),
        ),
        (
            json!("full_width"),
            Box::new(ResizedView::with_full_width(text())),
        ),
        (
            json!("full_height"),
            Box::new(ResizedView::with_full_height(text())),
        ),
        (
            json!({"fixed_size": [5, 3]}),
            Box::new(ResizedView::with_fixed_size((5, 3), text())),
        ),
        (
            json!({"min_size": [9, 3]}),
            Box::new(ResizedView::with_min_size((9, 3), text())),
        ),
        (
            json!({"max_size": [5, 1]}),
            Box::new(ResizedView::with_max_size((5, 1), text())),
        ),
        (
            json!({"fixed_width": 5}),
            Box::new(ResizedView::with_fixed_width(5, text())),
        ),
        (
            json!({"min_width": 9}),
            Box::new(ResizedView::with_min_width(9, text())),
        ),
        (
            json!({"max_width": 5}),
            Box::new(ResizedView::with_max_width(5, text())),
        ),
        (
            json!({"fixed_height": 3}),
            Box::new(ResizedView::with_fixed_height(3, text())),
        ),
        (
            json!({"min_height": 3}),
            Box::new(ResizedView::with_min_height(3, text())),
        ),
        (
            json!({"max_height": 1}),
            Box::new(ResizedView::with_max_height(1, text())),
        ),
        (
            json!({"padding": {"left": 1, "right": 0, "top": 2, "bottom": 0}}),
            Box::new(PaddedView::new(Margins::lrtb(1, 0, 2, 0), text())),
        ),
        (
            json!({"padding": {"top": 2}}),
            Box::new(PaddedView::new(Margins::lrtb(0, 0, 2, 0), text())),
        ),
        (json!("shadow"), Box::new(ShadowView::new(text()))),
        (json!("layer"), Box::new(Layer::new(text()))),
        (
            json!({"layer": {"front": "#ff0000", "back": "#ff0000"}}),
            Box::new(red_layer),
        ),
        (
            json!({"theme": {"palette": {"View": "#ff0000"}}}),
            Box::new(ThemedView::new(theme, text())),
        ),
        (
            json!({"hideable": {"visible": false}}),
            Box::new(HideableView::new(text()).hidden()),
        ),
        (json!("hideable"), Box::new(text())),
        (
            json!({"enableable": {"enabled": false}}),
            Box::new(EnableableView::new(text()).disabled()),
        ),
        (json!("enableable"), Box::new(text())),
    ];
    for (config, mut expected) in cases {
        let message = config.to_string();
        let config = json!({"TextView": {"content": "abc def", "with": [config]}});
        let mut view = Context::new().build(&config).unwrap();
        assert_same(&mut view, &mut *expected, &message);
    }

    // These do not change what the view draws.
    assert!(
        wrap(json!("tracked"))
            .unwrap()
            .is::<TrackedView<BoxedView>>()
    );
    assert!(
        wrap(json!("last_size"))
            .unwrap()
            .is::<LastSizeView<BoxedView>>()
    );
    let named = wrap(json!({"name": "a"})).unwrap();
    assert_eq!(named.get::<NamedView<BoxedView>>().unwrap().name(), "a");
}

#[test]
fn wrappers_call_their_callbacks() {
    use cursive_core::views::*;

    let calls = Arc::new(AtomicUsize::new(0));
    let mut context = Context::new();
    let counter = Arc::clone(&calls);
    context.store(
        "on_layout",
        OnLayoutView::<BoxedView>::on_layout_cb(move |view, size| {
            counter.fetch_add(1, Ordering::Relaxed);
            view.layout(size);
        }),
    );
    for (name, amount) in [("on_focus", 10), ("on_focus_lost", 100)] {
        let counter = Arc::clone(&calls);
        let callback = move |_: &mut BoxedView| {
            counter.fetch_add(amount, Ordering::Relaxed);
            cursive_core::event::EventResult::Consumed(None)
        };
        if name == "on_focus" {
            context.store(name, FocusTracker::<BoxedView>::on_focus_cb(callback));
        } else {
            context.store(name, FocusTracker::<BoxedView>::on_focus_lost_cb(callback));
        }
    }

    let config = json!({"Checkbox": {"with": [
        {"on_layout": "$on_layout"},
        {"focus_tracker": {"on_focus": "$on_focus", "on_focus_lost": "$on_focus_lost"}},
    ]}});
    let mut view = context.build(&config).unwrap();
    view.layout(Vec2::new(3, 1));
    let _ = view.take_focus(Direction::none());
    let _ = view.on_event(Event::FocusLost);
    assert_eq!(calls.load(Ordering::Relaxed), 111);
}

#[test]
fn views_use_their_fields() {
    use cursive_core::views::*;

    let build = |config| Context::new().build(&config).unwrap();

    let view = build(json!({"LinearLayout": {
        "children": [{"Checkbox": null}, {"Checkbox": null}], "focus": 1,
    }}));
    assert_eq!(view.get::<LinearLayout>().unwrap().get_focus_index(), 1);

    let view = build(json!({"TabView": {
        "tabs": [{"title": "a", "view": "DummyView"}, {"title": "b", "view": "DummyView"}],
        "active": 1,
    }}));
    assert_eq!(view.get::<TabView>().unwrap().active(), Some(1));

    let view = build(json!({"StackView": {"children": [{
        "child": "DummyView",
        "placement": "fullscreen",
        "position": {"x": "center", "y": "center"},
    }]}}));
    assert_eq!(view.get::<StackView>().unwrap().len(), 1);

    let mut view = build(json!({"Heatmap": {
        "rows": [{"label": "a", "series": [1, 2]}],
        "range": [0, 3],
        "scale": ["#000000", "#ff0000"],
        "legend": {"low": "l", "high": "h"},
    }}));
    let mut expected = Heatmap::new();
    expected.add_row("a", vec![1.0, 2.0]);
    expected.set_range(0.0..=3.0);
    expected.set_scale([Color::Rgb(0, 0, 0), Color::Rgb(255, 0, 0)]);
    expected.set_legend(Some(("l".into(), "h".into())));
    assert_same(&mut view, &mut expected, "Heatmap");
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
fn a_dialog_title_can_be_a_styled_variable() {
    use cursive_core::{style::Effect, utils::markup::StyledString, views::Dialog};

    let title = StyledString::styled("abc", Effect::Bold);
    let mut context = Context::new();
    context.store("title", title.clone());
    let config = json!({"Dialog": {"title": "$title"}});
    let mut view = context.build(&config).unwrap();
    assert_same(&mut view, &mut Dialog::new().title(title), "Dialog");
}

#[test]
fn a_missing_padding_side_of_a_dialog_is_zero() {
    let size = |padding: Config| {
        let config = json!({"Dialog": {"content": {"TextView": "abc"}, "padding": padding}});
        let mut view = Context::new().build(&config).unwrap();
        view.required_size(Vec2::new(20, 20))
    };
    assert_eq!(size(json!({})), size(json!(0)));
    assert_eq!(size(json!({"left": 2})), size(json!(0)) + (2, 0));
    // The default is 1 on the left and on the right.
    assert_eq!(size(json!(null)), size(json!(0)) + (2, 0));
}

#[test]
fn a_dialog_does_not_need_a_title() {
    use cursive_core::views::Dialog;

    let config = json!({"Dialog": {"content": {"TextView": "abc"}, "buttons": []}});
    let mut view = Context::new().build(&config).unwrap();
    let mut expected = Dialog::around(TextView::new("abc"));
    assert_same(&mut view, &mut expected, "Dialog");
}

#[test]
fn a_select_view_calls_its_callbacks() {
    use cursive_core::views::SelectView;

    type Strings = SelectView<String>;

    let mut context = Context::new();
    context.store(
        "select",
        Strings::on_select_cb(|siv, item| siv.set_user_data(format!("select {item}"))),
    );
    context.store(
        "submit",
        Strings::on_submit_cb(|siv, item| siv.set_user_data(format!("submit {item}"))),
    );
    let config = json!({"SelectView": {
        "items": ["a", "b"], "on_select": "$select", "on_submit": "$submit",
    }});
    let mut view = context.build(&config).unwrap();
    view.layout(Vec2::new(5, 2));

    let mut siv = Cursive::new();
    for (key, expected) in [(Key::Down, "select b"), (Key::Enter, "submit b")] {
        view.on_event(Event::Key(key)).process(&mut siv);
        assert_eq!(siv.take_user_data::<String>().as_deref(), Some(expected));
    }
}

#[derive(Debug, PartialEq, Resolvable)]
struct Item<T: Resolvable + 'static> {
    label: String,
    value: Option<T>,

    #[resolvable(default = 3)]
    size: usize,

    r#type: Option<String>,

    #[resolvable(config_name = "other")]
    renamed: Option<bool>,

    #[resolvable(config = false, default = Token(7))]
    token: Token,

    #[resolvable(config = false)]
    optional_token: Option<Token>,
}

#[test]
fn a_struct_can_derive_resolvable() {
    let item = |label: &str| Item {
        label: label.to_string(),
        value: None,
        size: 3,
        r#type: None,
        renamed: None,
        token: Token(7),
        optional_token: None,
    };
    let mut context = Context::new();
    context.store("token", Token(1));

    for (config, expected) in [
        (json!([]), Ok(vec![])),
        (
            json!([
                {"label": "a"},
                {
                    "label": "b", "value": 1, "size": 2, "type": "c", "other": true,
                    "token": "$token", "optional_token": "$token",
                },
            ]),
            Ok(vec![
                item("a"),
                Item {
                    value: Some(1),
                    size: 2,
                    r#type: Some("c".to_string()),
                    renamed: Some(true),
                    token: Token(1),
                    optional_token: Some(Token(1)),
                    ..item("b")
                },
            ]),
        ),
        (json!([{}]), Err("[0] > label: missing value")),
        (
            json!([{"label": "a", "renamed": true}]),
            Err("[0]: unknown key `renamed` \
                 (expected: `label`, `value`, `size`, `type`, `other`, `token`, `optional_token`)"),
        ),
    ] {
        let items = context
            .resolve::<Vec<Item<u64>>>(&config)
            .map_err(|error| error.to_string());
        assert_eq!(items, expected.map_err(str::to_string), "{config}");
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
        let buffer = draw(&mut view, Vec2::new(12, 3));
        let bar: String = (0..12)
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

#[test]
fn a_text_can_use_any_simple_variable() {
    let mut context = Context::new();
    context.store("text", "a");
    context.store("number", 5usize);
    context.store("float", 0.5f64);
    context.store("bool", true);
    for (config, expected) in [
        (json!("$text"), "a"),
        (json!("$number"), "5"),
        (json!("$float"), "0.5"),
        (json!("$bool"), "true"),
        (json!("$$text"), "$text"),
        (json!({"$concat": ["$number", "$$"]}), "5$"),
    ] {
        assert_eq!(context.resolve::<String>(&config).unwrap(), expected);
        let mut view = context.build(&json!({"TextView": config})).unwrap();
        assert_same(&mut view, &mut TextView::new(expected), expected);
    }
}

#[test]
fn with_content_ignores_a_missing_view() {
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
    let callback: Callback = context
        .resolve(&json!({
            "$EditView.with_content": {"name": "input", "callback": {"$count": "$content"}}
        }))
        .unwrap();

    let mut siv = Cursive::new();
    callback(&mut siv);
    assert_eq!(calls.load(Ordering::Relaxed), 0);

    siv.add_layer(EditView::new().content("abc").with_name("input"));
    callback(&mut siv);
    assert_eq!(calls.load(Ordering::Relaxed), 3);
}

// These are copies of the values in the comments on `impl Resolvable` and on the blueprints. After a
// change to these comments, update this test.
#[test]
fn documented_values_are_accepted() {
    let context = Context::new();
    let gradient = json!({"start": "black", "end": "#ffffff"});
    let red = "#ff0000";

    for (view, key, values) in [
        (
            "Panel",
            "title_position",
            json!(["left", "center", "right"]),
        ),
        ("Dialog", "focus", json!(["content", {"Button": 0}])),
        ("Dialog", "buttons", json!([[{"Quit": "$Cursive.quit"}]])),
        ("Dialog", "padding", json!([1, {"left": 1, "top": 2}])),
        (
            "LinearLayout",
            "orientation",
            json!(["horizontal", "vertical"]),
        ),
        (
            "ListView",
            "children",
            json!([["delimiter", {"label": "Name", "view": "EditView"}]]),
        ),
        ("ProgressBar", "style", json!(["solid", "line", "block"])),
        (
            "ProgressBar",
            "label_position",
            json!(["inside", "right", "hidden"]),
        ),
        (
            "ProgressBar",
            "color",
            json!(["red", "light blue", "#12ab00", "highlight"]),
        ),
        (
            "ProgressBar",
            "fill",
            json!([
                "red", {"vertical": ["red", "blue"]}, {"horizontal": ["red"]}, {"by_value": ["red"]},
                {"steps": [[0, "red"], [0.5, "blue"]]},
            ]),
        ),
        (
            "Chart",
            "plots",
            json!([[{"line": [1, 2]}, {"area": [1], "fill": "red", "label": "a"}]]),
        ),
        (
            "Chart",
            "range",
            json!([
                "auto", [0, 1], {"min": 0, "max": 9, "include": 1, "cover": 2, "step": 1, "margin": 0.5},
            ]),
        ),
        (
            "Chart",
            "min_size",
            json!([[1, 2], {"x": 1, "y": 2}, "zero"]),
        ),
        (
            "ResizedView",
            "width",
            json!([
                "free", "full", {"fixed": 10}, {"at_most": 10}, {"at_least": 10},
            ]),
        ),
        (
            "ScrollView",
            "scroll_strategy",
            json!(["keep_row", "stick_to_top", "stick_to_bottom"]),
        ),
        (
            "TabView",
            "bar_placement",
            json!(["top", "bottom", "left", "right"]),
        ),
        (
            "Layer",
            "color",
            json!(["red", {"front": "white", "back": "blue"}]),
        ),
        ("Row", "label", json!(["Text", {"TextView": "View"}])),
        (
            "StackView",
            "children",
            json!([[
                {"child": "DummyView", "placement": "fullscreen", "position": ["center", "center"]},
                {
                    "child": "DummyView", "modal": false,
                    "placement": ["center", {"parent": 3}],
                    "position": [{"absolute": 3}, {"parent": 3}],
                },
            ]]),
        ),
        (
            "ThemedView",
            "theme",
            json!([{
                "shadow": true, "borders": "outset", "glyphs": "ascii",
                "palette": {"primary": "red"}, "styles": {"title_primary": "bold"},
            }]),
        ),
        (
            "GradientView",
            "gradient",
            json!([
                {"radial": {"center": [1, 1], "gradient": gradient}},
                {"angled": {"angle_deg": 45, "gradient": "rainbow"}},
                {"angled": {"angle_rad": 1, "gradient": [red, "red", [18, 171, 0]]}},
                {"bilinear": {
                    "top_left": red, "top_right": red, "bottom_left": red, "bottom_right": red,
                }},
            ]),
        ),
    ] {
        for accepted in values.as_array().unwrap() {
            let mut config = json!({ key: accepted });
            // The other required key.
            match view {
                "Row" => config["value"] = json!("DummyView"),
                "Panel" | "ResizedView" | "ScrollView" | "Layer" | "ThemedView"
                | "GradientView" => {
                    config["view"] = json!("DummyView");
                }
                _ => (),
            }
            let result = context.build(&json!({ view: config }));
            assert!(
                result.is_ok(),
                "{view} > {key}: {accepted}: {}",
                result.err().unwrap()
            );
        }
    }

    for (wrapper, values) in [
        (
            "scroll",
            json!([null, "x", "y", ["x", "y"], {"x": true, "y": true}]),
        ),
        (
            "circular_focus",
            json!(["tab", "arrows", "left_right", "up_down", ["tab", "arrows"], {"tab": true}]),
        ),
        (
            "theme_overlay",
            json!([{
                "shadow": true, "borders": "none", "glyphs": "unicode",
                "palette": {"primary": {"parent": "secondary"}, "view": "red"}, "styles": {"title_primary": "bold"},
            }]),
        ),
    ] {
        for accepted in values.as_array().unwrap() {
            let config = json!({"DummyView": {"with": [{ wrapper: accepted }]}});
            let result = context.build(&config);
            assert!(
                result.is_ok(),
                "{wrapper}: {accepted}: {}",
                result.err().unwrap()
            );
        }
    }
}
