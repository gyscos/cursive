use proc_macro::TokenStream;

mod builder;
mod cursup;

/// Implements `cursive_core::cursup!`, which adds the path of `cursive_core` to the input.
#[doc(hidden)]
#[proc_macro]
pub fn __cursup(input: TokenStream) -> TokenStream {
    cursup::cursup(input.into()).into()
}

/// Generate two helper functions to help working with cursive blueprints.
///
/// Without the `builder` feature of cursive, this only keeps the original function.
///
/// # Problem to solve
///
/// When writing cursive blueprints, it is often necessary to load parameters or variables.
///
/// Some of these have simple types like `u64` or `String`, but in some cases we need to load a
/// callback.
///
/// In this case, the blueprint loading the variable and the user storing the variable need
/// to use the exact same type, or downcasting will not work. This is made complicated by Rust's
/// closures, where each closure is a unique anonymous type: if the user directly stores a closure,
/// there will be no way to identify its exact type to downcast it in the blueprint.
///
/// Instead, both sides (blueprint and user) need to agree to use a fixed type, for example a trait
/// object like `Arc<dyn Fn(&mut Cursive)>` (we use `Arc` rather than `Box` because we want variables
/// to be cloneable).
///
/// It's a bit cumbersome having to write the exact type including the `Arc` whenever we want to
/// store a callback for a blueprint. Similarly, it's a bit annoying when writing the blueprint to make
/// sure the correct `Arc<...>` type is fetched and converted to a type directly usable as callback.
///
/// # Solution
///
/// This is where this macro comes into play: from an original function that uses a callback, it
/// generates two helper functions:
///
/// * A _maker_ function, to be used when storing variables. This function takes a generic type
///   implementing the same `Fn` trait as the desired callback, and returns it wrapped in the correct
///   trait object.
/// * A _setter_ function, to be used when writing blueprints. This function wraps the original
///   function, but takes a trait-object instead of a generic `Fn` type, and unwraps it internally.
///
/// # Notes
///
/// * The wrapped function doesn't even have to take `self`, it can be a "static"
///   constructor method.
/// * The `maker` function has no `where` clause. If the callback needs a bound, such as `T: Iterator`
///   for `F: Fn(T::Item)`, write it as `<T: Iterator, F>`.
/// * The `maker` function always takes a `Fn`, not a `FnMut` or `FnOnce`.
///   Use the `cursive::immut1!` (and others) macros to wrap a `FnMut` if you need it.
///
/// # Examples
///
/// ```rust,ignore
/// struct Foo {
///     callback: Box<dyn Fn(&mut Cursive)>,
/// }
///
/// impl Foo {
///     #[cursive::callback_helpers]
///     pub fn new<F>(callback: F) -> Self
///     where
///         F: Fn(&mut Cursive) + 'static,
///     {
///         let callback = Box::new(callback);
///         Foo { callback }
///     }
/// }
///
/// cursive::manual_blueprint!(Foo, |config, context| {
///     Ok(Foo::new_with_cb(context.resolve_field(config, "callback")?))
/// });
///
/// // Elsewhere
/// fn foo() {
///     let mut context = cursive::builder::Context::new();
///
///     context.store("callback", Foo::new_cb(|s| s.quit()));
/// }
/// ```
#[proc_macro_attribute]
pub fn callback_helpers(_attrs: TokenStream, item: TokenStream) -> TokenStream {
    builder::callback_helpers(item.into()).into()
}

/// Defines a blueprint for creating a view from config.
///
/// It should be added to a type which defines how to build the view. The macro removes this type.
///
/// Without the `builder` feature of cursive, this only removes the type, and does not check anything.
///
/// The macro uses `cursive_core` if it is in the `Cargo.toml` of the crate, and `cursive` otherwise.
/// This must be a normal dependency: a dev-dependency, or an optional one that is not enabled, does not
/// work.
///
/// # Examples
///
/// ```rust,ignore
/// #[cursive::blueprint(TextView::empty())]
/// struct BlueprintForTextview {
///   content: StyledString,
/// }
/// ```
///
/// This recipe will:
/// * Create a base view with `TextView::empty()`.
/// * Look for a `content` key in the given config.
/// * Try to resolve the associated value to a `StyledString`.
/// * Call `set_content` on the base with the resulting `StyledString`.
///
/// A field that the expression uses, such as `label` in `Button::new(label)`, does not call a setter.
/// Do not give the name of another field to a local variable in the expression.
///
/// A struct with one unnamed field reads it from the entire config. The name of the field is then
/// the name of the struct in lowercase: `struct Content(StyledString)` has the field `content`.
///
/// # Wrappers
///
/// The `with` list of a config wraps a view. To also use a view as a wrapper, add `with = "name"` to
/// the field that gets the wrapped view:
///
/// ```rust,ignore
/// // Defines the view `HideableView`, and the wrapper `hideable`.
/// #[cursive::blueprint(HideableView::new(view))]
/// struct BlueprintForHideable {
///   #[blueprint(with = "hideable")]
///   view: BoxedView,
///   visible: Option<bool>,
/// }
/// ```
///
/// To only define a wrapper, use `with = "name"` as first argument, and a function that wraps a view:
///
/// ```rust,ignore
/// #[cursive::blueprint(with = "full_screen", ResizedView::with_full_screen)]
/// struct BlueprintForFullScreen;
/// ```
///
/// A closure can also use the fields:
///
/// ```rust,ignore
/// #[cursive::blueprint(with = "fixed_size", |view| ResizedView::with_fixed_size(size, view))]
/// struct Size(Vec2);
/// ```
///
/// # Setters that can fail
///
/// If a setter returns a `Result`, `on_err` gives the message to show for an error:
///
/// ```rust,ignore
/// #[blueprint(on_err = "Must be smaller than the number of tabs")]
/// active: Option<usize>,
/// ```
///
/// A blueprint that defines a wrapper cannot use `on_err`.
#[proc_macro_attribute]
pub fn blueprint(attrs: TokenStream, item: TokenStream) -> TokenStream {
    builder::blueprint(attrs.into(), item.into()).into()
}

/// Implements `Resolvable` for a struct, to use it as a field of a blueprint.
///
/// This is useful for the items of a list, or for a group of options. The config is an object, with
/// one key for each field. Other keys are errors.
///
/// Without the `builder` feature of cursive, this does not do anything.
///
/// # Examples
///
/// ```rust,ignore
/// use cursive::builder::Resolvable;
///
/// // `{title: Home, view: ...}`
/// #[derive(Resolvable)]
/// struct Page {
///     title: StyledString,
///     view: BoxedView,
/// }
///
/// #[cursive::blueprint(Book::new())]
/// struct BlueprintForBook {
///     #[blueprint(foreach = add_page(pages.title, pages.view))]
///     pages: Vec<Page>,
/// }
/// ```
///
/// # Attributes
///
/// The key of an `Option` field can be missing. Write `Option<T>`, not `std::option::Option<T>`. Other
/// fields can use these attributes:
///
/// ```rust,ignore
/// #[derive(Resolvable)]
/// struct Page {
///     // The value to use if the key is missing.
///     #[resolvable(default = 1)]
///     columns: usize,
///
///     // The key to use instead of the name of the field.
///     #[resolvable(config_name = "type")]
///     kind: String,
///
///     // Only accepts a variable, for a type that is not `Resolvable`.
///     #[resolvable(config = false)]
///     state: Arc<State>,
/// }
/// ```
///
/// A type parameter needs the bounds `Resolvable + 'static`.
#[proc_macro_derive(Resolvable, attributes(resolvable))]
pub fn derive_resolvable(item: TokenStream) -> TokenStream {
    builder::derive_resolvable(item.into()).into()
}

/// Writes the documentation of all blueprints in this crate.
///
/// Use it in a public module, once per crate:
///
/// ```rust,ignore
/// /// How to use the views of this crate in a config.
/// pub mod blueprints {
///     cursive_core::document_blueprints!(crate::views);
/// }
/// ```
///
/// This adds the modules `views`, `wrappers` and `functions`, with one page for each name that a config
/// can use. The arguments are the modules that export the views, for the links to these views. They must
/// export each public view that has a blueprint, or its links do not work. Without arguments, the pages
/// have no links.
///
/// Without the `builder` feature of cursive, this does not do anything.
///
/// # Contents
///
/// The macro reads the source files of the crate. Blueprints can be in any file. It uses these doc
/// comments:
///
/// * For a blueprint: the ones on the type with `#[blueprint]`, or else on its view. In
///   `manual_blueprint!` and `fn_blueprint!`, write them before the name.
/// * For a key: the ones on the field, or else on the setter.
/// * For the values of a key: the ones on `impl Resolvable`, for a type of this crate. This is not
///   necessary for a type with `#[derive(Resolvable)]`.
///
/// ```rust,ignore
/// /// `left`, `center` or `right`.
/// impl Resolvable for Side {
///     // ...
/// }
///
/// cursive_core::fn_blueprint!(
///     /// Closes the current file.
///     "Editor.close",
///     |config, context| {
///         // ...
///     }
/// );
/// ```
///
/// If links appear in these doc comments, the pages only contain their text.
///
/// # Limits
///
/// * The macro does not see a blueprint that another macro defines.
/// * It ignores items for tests, but no other `cfg` condition. The pages can thus include a blueprint
///   from a disabled feature.
/// * It reads all files in `src`, except `src/bin`. If a package has a library and a `src/main.rs`, the
///   pages include the blueprints of both.
/// * If the source of the crate is in another directory, it only reads the file that calls it.
#[proc_macro]
pub fn document_blueprints(input: TokenStream) -> TokenStream {
    builder::document_blueprints(input.into()).into()
}
