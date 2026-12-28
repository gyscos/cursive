use proc_macro2::{Span, TokenStream};
use quote::{quote, quote_spanned};
use syn::ext::IdentExt;
use syn::spanned::Spanned;
use syn::visit::Visit;

use std::collections::HashSet;

fn is_single_generic<'a>(path: &'a syn::Path, name: &str) -> Option<&'a syn::Type> {
    if path.segments.len() != 1 {
        return None;
    }

    let segment = &path.segments[0];

    if segment.ident != name {
        return None;
    }

    if let syn::PathArguments::AngleBracketed(args) = &segment.arguments {
        if args.args.len() != 1 {
            return None;
        }
        let arg = &args.args[0];
        if let syn::GenericArgument::Type(ty) = arg {
            Some(ty)
        } else {
            None
        }
    } else {
        None
    }
}

// fn is_vec(path: &syn::Path) -> Option<&syn::Type> {
//     // TODO: handle std::vec::Vec?
//     is_single_generic(path, "Vec")
// }

fn is_option(path: &syn::Path) -> Option<&syn::Type> {
    // TODO: handle std::option::Option?
    is_single_generic(path, "Option")
}

fn is_option_type(ty: &syn::Type) -> Option<&syn::Type> {
    match ty {
        syn::Type::Path(syn::TypePath { path, .. }) => is_option(path),
        _ => None,
    }
}

/// Returns the type inside of an `Option`, also if it is written `std::option::Option`.
///
/// Only use this to load a value: the setter of a qualified `Option` gets the `Option` itself.
fn qualified_option_type(ty: &syn::Type) -> Option<&syn::Type> {
    let syn::Type::Path(syn::TypePath { path, .. }) = ty else {
        return None;
    };
    let mut names = path.segments.iter().map(|segment| &segment.ident);
    let is_option = match path.segments.len() {
        1 => names.eq(["Option"]),
        3 => {
            let root = names.next()?;
            (root == "std" || root == "core") && names.eq(["option", "Option"])
        }
        _ => false,
    };
    let syn::PathArguments::AngleBracketed(arguments) = &path.segments.last()?.arguments else {
        return None;
    };
    match arguments.args.first()? {
        syn::GenericArgument::Type(ty) if is_option => Some(ty),
        _ => None,
    }
}

fn looks_inferred(ty: &syn::Type) -> bool {
    match ty {
        syn::Type::Infer(_) => true,
        syn::Type::Path(syn::TypePath { path, .. }) => {
            if let Some(ty) = is_option(path) {
                looks_inferred(ty)
            } else {
                false
            }
        }
        _ => false,
    }
}

/// What a blueprint makes.
enum Target {
    View,
    /// A function that wraps a view, for the `with` list of a config.
    Wrapper {
        /// The name of the wrapped view in the base expression.
        view: syn::PatIdent,
    },
}

impl Target {
    /// Returns the expression for the result, from the code that builds the view.
    fn build(&self, code: TokenStream, root: &TokenStream) -> TokenStream {
        match self {
            Self::View => quote! {{ #code }},
            Self::Wrapper { view } => {
                let boxed_view = quote! { #root::views::BoxedView };
                // The variants of an enum have different closures, but need the same type.
                quote! {
                    ::std::boxed::Box::new(move |#view: #boxed_view| { #code })
                        as ::std::boxed::Box<
                            dyn ::std::ops::FnOnce(#boxed_view) -> _ + ::std::marker::Send
                        >
                }
            }
        }
    }
}

fn parse_enum(
    item: &syn::ItemEnum,
    attributes: &BlueprintAttributes,
    root: &TokenStream,
) -> syn::Result<TokenStream> {
    // Try to find disjoint set of config targets
    let mut cases = Vec::new();

    for variant in &item.variants {
        // Possible sources:
        // - Null (unit)
        // - String (single tuple)
        // - Number (single tuple with number type?)
        // - Array  (tuple with >1 items or tuple with a single array)
        // - Object (struct)
        if let syn::Fields::Unit = variant.fields {
            // Null?
            let base = &attributes.base;
            let result = attributes.target.build(quote! { #base }, root);
            cases.push(quote! {
                if config.is_null() {
                    return Ok(#result);
                }
            });
            continue;
        }

        if let Some(name) = field_wrapper(&variant.fields)? {
            return Err(syn::Error::new(
                name.span(),
                "`with` only works on a field of a struct",
            ));
        }

        let consumer = parse_struct(&variant.fields, &variant.ident, attributes, root)?;
        cases.push(quote! {
            match || -> Result<_, #root::builder::Error> {
                Ok({ #consumer })
            }() {
                Ok(res) => return Ok(res),
                Err(err) => errors.push(err),
            }
        });
    }

    Ok(quote! {
        || -> Result<_, #root::builder::Error> {
            let mut errors = Vec::new();
            #(#cases)*
            Err(#root::builder::Error::AllVariantsFailed {
                config: config.clone(),
                errors
            })
        }()?
    })
}

// #[blueprint(
//      config = false,
//      setter = set_enabled,
//      config_name = "foo",
//      foreach = add_stuff,
//      callback = true,
//      default = Foo::default(),
//      on_err = "Must be an index",
//      with = "panel",
// )]
struct VariableSpecs {
    no_config: bool,
    setter: Option<syn::Expr>,
    foreach: Option<syn::Expr>,
    callback: Option<bool>,
    config_name: Option<String>,
    default: Option<syn::Expr>,
    on_err: Option<syn::LitStr>,
    /// Name of the wrapper that gives its view to this field.
    with: Option<syn::Ident>,
}

struct Variable {
    // How to load the variable from a config.
    loader: Loader,

    // How to call the variable between loading and consuming.
    // Mostly irrelevant, except for constructor.
    ident: syn::Ident,

    // How to consume the data (set some fields?)
    consumer: Consumer,

    // Message to show when the setter returns an error.
    on_err: Option<syn::LitStr>,

    // In a wrapper, this variable is the wrapped view, and is not loaded.
    is_wrapped: bool,
}

pub(super) struct Loader {
    // When `true`, load it through a `cursive::builder::NoConfig`.
    pub(super) no_config: bool,

    // How the value is called in the config.
    pub(super) config_name: Option<String>,

    // Type we want to load.
    pub(super) ty: syn::Type,

    // Default constructor for the value.
    pub(super) default: Option<syn::Expr>,
}

impl Loader {
    fn load(&self, ident: &syn::Ident, root: &TokenStream) -> TokenStream {
        let ty = &self.ty;
        let value = self.value(root);
        // Some constructor require &mut access to the fields
        quote! { let mut #ident: #ty = #value; }
    }

    /// Returns the expression that reads the value.
    pub(super) fn value(&self, root: &TokenStream) -> TokenStream {
        let ty = &self.ty;
        let no_config = quote! { #root::builder::NoConfig };

        // An optional value can be missing, also without config.
        let (resolve_type, unwrap) = match (self.no_config, qualified_option_type(ty)) {
            (false, _) => (quote! { #ty }, None),
            (true, None) => (quote! { #no_config<#ty> }, Some(quote! { .into_inner() })),
            (true, Some(ty)) => (
                quote! { Option<#no_config<#ty>> },
                Some(quote! { .map(#no_config::into_inner) }),
            ),
        };

        let (resolve_type, suffix) = match &self.default {
            None => (resolve_type, quote! { #unwrap }),
            Some(default) => {
                let unwrap = unwrap.map(|unwrap| quote! { .map(|loaded| loaded #unwrap) });
                (
                    quote! { Option<#resolve_type> },
                    quote! { #unwrap.unwrap_or_else(|| #default) },
                )
            }
        };

        let load = match &self.config_name {
            Some(name) => quote! { resolve_field::<#resolve_type>(config, #name) },
            None => quote! { resolve::<#resolve_type>(config) },
        };

        quote! { context.#load? #suffix }
    }
}

impl VariableSpecs {
    fn parse(field: &syn::Field) -> syn::Result<Self> {
        let mut result = VariableSpecs {
            no_config: false,
            setter: None,
            foreach: None,
            callback: None,
            config_name: None,
            default: None,
            on_err: None,
            with: None,
        };
        // Look for an explicit #[blueprint]
        for attr in &field.attrs {
            if !attr.path().is_ident("blueprint") {
                continue;
            }

            // eprintln!("Parsing {attr:?}");

            attr.parse_nested_meta(|meta| {
                // eprintln!("Parsed nested meta: {:?} / {:?}", meta.path, meta.input);
                if meta.path.is_ident("config") {
                    let value = meta.value()?;
                    let config: syn::LitBool = value.parse()?;
                    result.no_config = !config.value();
                } else if meta.path.is_ident("foreach") {
                    let value = meta.value()?;
                    let foreach = value.parse()?;
                    result.foreach = Some(foreach);
                } else if meta.path.is_ident("setter") {
                    let value = meta.value()?;
                    let setter = value.parse()?;
                    result.setter = Some(setter);
                } else if meta.path.is_ident("callback") {
                    let value = meta.value()?;
                    let callback: syn::LitBool = value.parse()?;
                    result.callback = Some(callback.value());
                } else if meta.path.is_ident("default") {
                    let value = meta.value()?;
                    let default: syn::Expr = value.parse()?;
                    result.default = Some(default);
                } else if meta.path.is_ident("config_name") {
                    let value = meta.value()?;
                    let name: syn::LitStr = value.parse()?;
                    result.config_name = Some(name.value());
                } else if meta.path.is_ident("on_err") {
                    let value = meta.value()?;
                    result.on_err = Some(value.parse()?);
                } else if meta.path.is_ident("with") {
                    result.with = Some(parse_name(meta.value()?)?);
                } else {
                    return Err(meta.error(
                        "unknown key: expected `config`, `foreach`, `setter`, `callback`, `default`, `config_name`, `on_err` or `with`",
                    ));
                }
                Ok(())
            })?;
        }

        Ok(result)
    }
}

/// Returns an identifier for a variable. It is always raw, because the name can be a keyword.
fn local_ident(name: &str, span: Span) -> syn::Ident {
    match name {
        // These cannot be raw identifiers.
        "self" | "super" | "crate" => syn::Ident::new(&format!("{name}_"), span),
        _ => syn::Ident::new_raw(name, span),
    }
}

impl Variable {
    fn load(&self, root: &TokenStream) -> TokenStream {
        self.loader.load(&self.ident, root)
    }

    /// Returns the code that sets this variable to the wrapped view.
    fn receive_view(&self) -> TokenStream {
        let Self { ident, loader, .. } = self;
        let ty = &loader.ty;
        // The compiler reports a wrong type on the type of the field.
        let view = wrapped_view(ty.span());
        quote! { let mut #ident: #ty = #view; }
    }

    fn consume(&self, base_ident: &syn::Ident, root: &TokenStream) -> TokenStream {
        let on_err = self
            .on_err
            .as_ref()
            .map(|message| self.report_error(message, root));
        self.consumer
            .consume(base_ident, &self.ident, on_err.as_ref())
    }

    /// Returns the code to add after the call of a setter that can fail.
    fn report_error(&self, message: &syn::LitStr, root: &TokenStream) -> TokenStream {
        let error = quote! { #root::builder::Error };
        let error = match &self.loader.config_name {
            Some(name) => quote! {
                #error::invalid_config(#message, &config[#name]).in_field(#name)
            },
            None => quote! { #error::invalid_config(#message, config) },
        };
        // If the setter cannot fail, the compiler reports it on the message.
        let span = message.span().resolved_at(Span::call_site());
        quote_spanned! {span=> .map_err(|_| #error)? }
    }

    fn parse(
        field: &syn::Field,
        struct_name: &syn::Ident,
        attributes: &BlueprintAttributes,
    ) -> syn::Result<Self> {
        // First: is it one of the constructor fields? If so, skip the setter.
        let specs = VariableSpecs::parse(field)?;

        // An example from TextView:
        //
        // ```
        // #[crate::blueprint(TextView::empty())]
        // enum Blueprint {
        //     Empty,
        //
        //     Content(String),
        //
        //     Object { content: Option<String> },
        // }
        // ```
        //
        // Here we should be able to parse both:
        // * `Object { content: Object<String> }` as usual.
        // * `Content(String)` as `set_content(...)`
        //      For this, we need to know the name of the "struct" (here `Content`),
        //      since the field itself (`String`) is unnamed.

        let (parameter_name, span) = match field.ident {
            Some(ref ident) => (ident.unraw().to_string(), ident.span()),
            None => (
                struct_name.unraw().to_string().to_lowercase(),
                struct_name.span(),
            ),
        };
        // With this location, the compiler reports a missing setter or a wrong type on the field.
        // It is still generated code, so the lints for user code do not apply.
        let span = span.resolved_at(Span::call_site());
        let ident = local_ident(&parameter_name, span);
        let is_wrapped = specs.with.is_some();

        if let Target::Wrapper { view } = &attributes.target
            && !is_wrapped
        {
            if view.ident.unraw() == parameter_name {
                return Err(syn::Error::new(
                    span,
                    format!("`{}` is already the wrapped view: use another name", view.ident),
                ));
            }
            if let Some(on_err) = &specs.on_err {
                return Err(syn::Error::new_spanned(
                    on_err,
                    "a blueprint that defines a wrapper cannot use `on_err`: check the value when it is loaded",
                ));
            }
        }

        // Only one of setter/foreach/callback.
        let mut consumer = if attributes.base_parameters.contains(&parameter_name) {
            if let Some(on_err) = &specs.on_err {
                return Err(syn::Error::new_spanned(
                    on_err,
                    "`on_err` needs a setter, but this field is an argument of the constructor",
                ));
            }
            Consumer::Noop
        } else {
            let inferred_type = looks_inferred(&field.ty);
            Consumer::parse(&specs, inferred_type, &parameter_name, span)?
        };

        // Some types have special handling
        if is_option_type(&field.ty).is_some() && !matches!(consumer, Consumer::Noop) {
            consumer = Consumer::Opt(Box::new(consumer));
        }

        // Now, how to fetch the config?
        // Either specs.config_name, or the parameter name
        let loader = Loader {
            no_config: specs.no_config,
            config_name: specs
                .config_name
                .or_else(|| field.ident.is_some().then_some(parameter_name)),
            ty: field.ty.clone(),
            default: specs.default,
        };

        Ok(Variable {
            consumer,
            loader,
            ident,
            on_err: specs.on_err,
            is_wrapped,
        })
    }
}

enum Setter {
    /// A method call, implicitly applied to the target object.
    Call(syn::ExprCall),
    /// An ident, the name of the method to call, with a single arg.
    Ident(syn::Ident),
}

impl Setter {
    fn consume(&self, base_ident: &syn::Ident, field_ident: &syn::Ident) -> TokenStream {
        match self {
            Self::Call(call) => {
                // Here we don't care about the field ident.
                quote! { #base_ident.#call }
            }
            Self::Ident(function) => {
                // An error can cover the whole call, so all of it must be at the same location.
                let span = field_ident.span();
                let base_ident = syn::Ident::new(&base_ident.to_string(), span);
                quote_spanned! {span=> #base_ident.#function(#field_ident) }
            }
        }
    }

    fn parse(expr: &syn::Expr) -> syn::Result<Self> {
        match expr {
            syn::Expr::Path(path) => {
                if let Some(ident) = path.path.get_ident() {
                    return Ok(Self::Ident(ident.clone()));
                }
            }
            syn::Expr::Call(call) => {
                let is_method = match &*call.func {
                    syn::Expr::Path(path) => path.path.segments.len() == 1,
                    // Such as a method that returns a closure: `method()(value)`.
                    _ => true,
                };
                if is_method {
                    return Ok(Self::Call(call.clone()));
                }
            }
            _ => (),
        }

        Err(syn::Error::new_spanned(
            expr,
            "expected a method of the view, such as `set_content` or `add_item(label, value)`",
        ))
    }
}

/// Defines how to consume/use a variable.
///
/// For example: just include it in the constructor, or run a method on the item, ...
enum Consumer {
    // Not individually consumed.
    //
    // Most likely, the value is used in the constructor, no need to set it here.
    Noop,

    // The value is a Vec<T> and we need to call something on each item.
    ForEach(Box<Consumer>),

    // Optional consumer - unwraps an option and calls the inner consumer.
    Opt(Box<Consumer>),

    // We need to call this method to "set" the value.
    //
    // TODO: support more than just ident (expr? closure?)
    Setter(Setter),
}

impl Consumer {
    /// Returns the code that uses the variable.
    ///
    /// `on_err` is the code to add after the call of a setter.
    fn consume(
        &self,
        base_ident: &syn::Ident,
        field_ident: &syn::Ident,
        on_err: Option<&TokenStream>,
    ) -> TokenStream {
        match self {
            Consumer::Noop => quote! {},
            Consumer::Setter(setter) => {
                let call = setter.consume(base_ident, field_ident);
                quote! { #call #on_err; }
            }
            Consumer::Opt(consumer) => {
                let consumer = consumer.consume(base_ident, field_ident, on_err);
                quote! {
                    if let Some(#field_ident) = #field_ident {
                        #consumer
                    }
                }
            }
            Consumer::ForEach(consumer) => {
                let consumer = consumer.consume(base_ident, field_ident, on_err);
                quote! {
                    for #field_ident in #field_ident {
                        #consumer
                    }
                }
            }
        }
    }

    fn parse(
        specs: &VariableSpecs,
        inferred_type: bool,
        parameter_name: &str,
        span: Span,
    ) -> syn::Result<Self> {
        if specs.callback == Some(true)
            && let Some(setter) = specs.setter.as_ref().or(specs.foreach.as_ref())
        {
            return Err(syn::Error::new_spanned(
                setter,
                "`callback = true` already selects the setter: remove one of them",
            ));
        }

        match (&specs.setter, &specs.foreach) {
            (Some(_), Some(foreach)) => {
                return Err(syn::Error::new_spanned(
                    foreach,
                    "`foreach` cannot be used together with `setter`",
                ));
            }
            // Explicit setter function
            (Some(setter), None) => return Ok(Consumer::Setter(Setter::parse(setter)?)),
            // Foreach function (like `add_item`)
            // TODO: Check that the type is iterable? A Vec?
            (None, Some(foreach)) => {
                let setter = Consumer::Setter(Setter::parse(foreach)?);
                return Ok(Consumer::ForEach(Box::new(setter)));
            }
            (None, None) => (),
        }

        // Callback flag means we use the callback_helper-generated `_cb` setter.
        // Otherwise, use a setter based on the ident.
        let setter = if specs.callback.unwrap_or(inferred_type) {
            format!("set_{parameter_name}_cb")
        } else {
            format!("set_{parameter_name}")
        };
        Ok(Consumer::Setter(Setter::Ident(syn::Ident::new(
            &setter, span,
        ))))
    }
}

// Returns the code that refuses unknown keys in the config.
fn check_keys(vars: &[&Variable], target: &Target, root: &TokenStream) -> TokenStream {
    // Every view can have wrappers.
    let with = match target {
        Target::View => Some("with"),
        Target::Wrapper { .. } => None,
    };
    let keys: Option<Vec<_>> = vars
        .iter()
        .map(|var| var.loader.config_name.as_deref())
        .chain(with.map(Some))
        .collect();
    // A variable without a name reads the entire config, so any key can be valid.
    keys.map_or_else(TokenStream::new, |keys| {
        quote! { #root::builder::check_keys(config, &[#(#keys),*])?; }
    })
}

// Returns the quote!d code to build the object using this struct.
fn parse_struct(
    fields: &syn::Fields,
    struct_name: &syn::Ident,
    attributes: &BlueprintAttributes,
    root: &TokenStream,
) -> syn::Result<TokenStream> {
    let BlueprintAttributes { base, target, .. } = attributes;

    let fields = match fields {
        syn::Fields::Named(fields) => &fields.named,
        syn::Fields::Unnamed(fields) if fields.unnamed.len() > 1 => {
            return Err(syn::Error::new_spanned(
                fields,
                "expected exactly one unnamed field: use named fields instead",
            ));
        }
        syn::Fields::Unnamed(fields) => &fields.unnamed,
        syn::Fields::Unit => {
            let check_keys = check_keys(&[], target, root);
            let result = target.build(quote! { #base }, root);
            return Ok(quote! {
                #check_keys
                #result
            });
        }
    };

    // We'll build:
    // - A list of parameter loaders
    // - A list of setter loaders
    let base_ident = syn::Ident::new("_res", Span::call_site());

    let vars: Vec<Variable> = fields
        .iter()
        .map(|field| Variable::parse(field, struct_name, attributes))
        .collect::<Result<_, _>>()?;

    let (wrapped, loaded): (Vec<_>, Vec<_>) = vars
        .iter()
        .partition(|var| var.is_wrapped && matches!(target, Target::Wrapper { .. }));
    let check_keys = check_keys(&loaded, target, root);
    let loaders: Vec<_> = loaded.iter().map(|var| var.load(root)).collect();
    let wrapped: Vec<_> = wrapped.iter().map(|var| var.receive_view()).collect();
    let consumers: Vec<_> = vars
        .iter()
        .map(|var| var.consume(&base_ident, root))
        .collect();
    let result = target.build(
        quote! {
            #(#wrapped)*

            let mut #base_ident = #base ;

            #(#consumers)*

            #base_ident
        },
        root,
    );

    Ok(quote! {
        #check_keys

        #(#loaders)*

        #result
    })
}

// Direct parsing (with minimal processing) of the attributes from a blueprint.
struct BlueprintAttributes {
    // Base expression to build. Ex: `TextView::new()`.
    // Might rely on variables in base_parameters.
    base: syn::Expr,

    // Set of parameter names we need for the constructor.
    // These might not need to be set separately.
    base_parameters: HashSet<String>,

    // Name for the blueprint.
    name: syn::Ident,

    target: Target,
}

/// Finds the names of the variables that an expression uses.
///
/// This does not know about local variables (`let`), and only reads the macros whose arguments are
/// expressions.
#[derive(Default)]
struct Variables {
    names: HashSet<String>,
}

impl Variables {
    /// Adds the variables in a format string, such as `name` and `width` in `"{name:>width$}"`.
    fn add_format_string(&mut self, format: &str) {
        let is_name = |c: char| c.is_alphanumeric() || c == '_';
        for argument in format.replace("{{", "").split('{').skip(1) {
            let argument = argument.split('}').next().unwrap_or_default();
            let (name, spec) = argument.split_once(':').unwrap_or((argument, ""));
            self.names.insert(name.trim().to_string());

            let mut parameters: Vec<_> = spec.split('$').collect();
            // There is no `$` after the last part.
            parameters.pop();
            for parameter in parameters {
                let name = parameter.rsplit(|c| !is_name(c)).next();
                self.names.extend(name.map(str::to_string));
            }
        }
    }
}

impl<'ast> Visit<'ast> for Variables {
    fn visit_expr_path(&mut self, expr: &'ast syn::ExprPath) {
        if let Some(name) = expr.path.get_ident() {
            self.names.insert(name.unraw().to_string());
        }
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        // `make(value)` calls a function, not a variable.
        if !matches!(*call.func, syn::Expr::Path(_)) {
            self.visit_expr(&call.func);
        }
        for arg in &call.args {
            self.visit_expr(arg);
        }
    }

    fn visit_expr_closure(&mut self, closure: &'ast syn::ExprClosure) {
        let mut arguments = PatternNames::default();
        for input in &closure.inputs {
            arguments.visit_pat(input);
        }
        let mut body = Variables::default();
        body.visit_expr(&closure.body);
        self.names
            .extend(body.names.difference(&arguments.names).cloned());
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        // Reads both `a, b` and `a; b`.
        let tokens = &mac.tokens;
        let Ok(arguments) = syn::parse2::<syn::Expr>(quote! { [#tokens] }) else {
            return;
        };
        let syn::Expr::Array(arguments) = arguments else {
            Variables::visit_expr(self, &arguments);
            return;
        };

        let is_format = mac.path.segments.last().is_some_and(|segment| {
            segment.ident == "format" || segment.ident == "format_args"
        });
        if is_format
            && let Some(syn::Expr::Lit(literal)) = arguments.elems.first()
            && let syn::Lit::Str(format) = &literal.lit
        {
            self.add_format_string(&format.value());
        }
        for argument in &arguments.elems {
            match argument {
                // `format!("{x}", x = value)`
                syn::Expr::Assign(assign) => Variables::visit_expr(self, &assign.right),
                argument => Variables::visit_expr(self, argument),
            }
        }
    }
}

/// Finds the names that a pattern defines.
#[derive(Default)]
struct PatternNames {
    names: HashSet<String>,
}

impl<'ast> Visit<'ast> for PatternNames {
    fn visit_pat_ident(&mut self, pattern: &'ast syn::PatIdent) {
        self.names.insert(pattern.ident.unraw().to_string());
        syn::visit::visit_pat_ident(self, pattern);
    }
}

fn base_default_name(expr: &syn::Expr) -> Option<syn::Ident> {
    // From `TextView::new(content)`, return `TextView`.
    // If the expression is not such a method call, bail.
    let func = match expr {
        syn::Expr::Call(syn::ExprCall { func, .. }) => func,
        _ => return None,
    };

    let path = match &**func {
        syn::Expr::Path(syn::ExprPath { path, .. }) => path,
        _ => return None,
    };

    let struct_name_id = path.segments.len().checked_sub(2)?;
    Some(path.segments[struct_name_id].ident.clone())
}

impl syn::parse::Parse for BlueprintAttributes {
    // Parse attributes for a blueprint. Ex:
    // #[blueprint(TextView::new(content), name="Text")]
    // #[blueprint(with = "panel", Panel::new)]
    // #[blueprint(with = "name", |view| NamedView::new(name, view))]
    fn parse(input: syn::parse::ParseStream<'_>) -> syn::Result<Self> {
        let wrapper_name = if input.peek(syn::Ident) && input.peek2(syn::Token![=]) {
            let path: syn::Path = input.parse()?;
            if !path.is_ident("with") {
                return Err(syn::Error::new_spanned(
                    path,
                    "expected `with`, or an expression that builds the view",
                ));
            }
            let _equal: syn::Token![=] = input.parse()?;
            let name = parse_name(input)?;
            if input.is_empty() {
                return Err(syn::Error::new(
                    name.span(),
                    "expected a function after the name, such as `with = \"panel\", Panel::new`",
                ));
            }
            let _comma: syn::Token![,] = input.parse()?;
            Some(name)
        } else {
            None
        };

        let (base, target) = match wrapper_name {
            Some(_) => parse_wrapper(input)?,
            None => (input.parse()?, Target::View),
        };

        let mut variables = Variables::default();
        variables.visit_expr(&base);
        let base_parameters = variables.names;

        // Compute name and parameters from the expression.
        let mut name = base_default_name(&base);

        // We can't parse this as a regular nested meta.
        // Parse it as a list of `key = value` items.
        // So far only `name = "Name"` is supported.
        while input.peek(syn::Token![,]) {
            let _comma: syn::Token![,] = input.parse()?;
            let path: syn::Path = input.parse()?;
            if path.is_ident("with") {
                return Err(syn::Error::new_spanned(
                    path,
                    "`with` must be on the field for the wrapped view, or be the first argument",
                ));
            }
            if !path.is_ident("name") {
                return Err(syn::Error::new_spanned(
                    path,
                    "unknown key: expected `name`",
                ));
            }
            if wrapper_name.is_some() {
                return Err(syn::Error::new_spanned(
                    path,
                    "`with` already gives the name of this wrapper",
                ));
            }
            let _equal: syn::Token![=] = input.parse()?;
            name = Some(parse_name(input)?);
        }

        let name = wrapper_name.or(name);

        let name = name.ok_or_else(|| {
            syn::Error::new_spanned(
                &base,
                "cannot find a name for this blueprint: add `, name = \"...\"`",
            )
        })?;

        Ok(BlueprintAttributes {
            base,
            base_parameters,
            name,
            target,
        })
    }
}

/// Parses the function of a wrapper: `Panel::new`, or a closure such as `|view| Panel::new(view)`.
fn parse_wrapper(input: syn::parse::ParseStream<'_>) -> syn::Result<(syn::Expr, Target)> {
    let expr: syn::Expr = input.parse()?;
    if let syn::Expr::Closure(closure) = &expr
        && closure.inputs.len() == 1
        && let syn::Pat::Ident(view) = &closure.inputs[0]
    {
        let view = view.clone();
        return Ok(((*closure.body).clone(), Target::Wrapper { view }));
    }
    if let syn::Expr::Path(function) = &expr {
        let view = wrapped_view(Span::call_site());
        let base = syn::parse_quote! { #function(#view) };
        return Ok((base, Target::Wrapper { view }));
    }
    Err(syn::Error::new_spanned(
        expr,
        "expected a function that wraps a view, such as `Panel::new` or `|view| Panel::new(view)`, without types",
    ))
}

/// Returns the name of the wrapped view when the user does not give one.
///
/// It must not be the name of a field.
fn wrapped_view(span: Span) -> syn::PatIdent {
    syn::PatIdent {
        attrs: Vec::new(),
        by_ref: None,
        mutability: None,
        ident: syn::Ident::new("_wrapped_view", span.resolved_at(Span::call_site())),
        subpat: None,
    }
}

/// Returns the name in the `with = "name"` of a field, if any.
fn field_wrapper(fields: &syn::Fields) -> syn::Result<Option<syn::Ident>> {
    let mut wrapper = None;
    for field in fields {
        if let Some(name) = VariableSpecs::parse(field)?.with
            && let Some(previous) = wrapper.replace(name)
        {
            return Err(syn::Error::new(
                previous.span(),
                "only one field can be the wrapped view",
            ));
        }
    }
    Ok(wrapper)
}

fn parse_name(input: syn::parse::ParseStream<'_>) -> syn::Result<syn::Ident> {
    let value: syn::LitStr = input.parse()?;
    value
        .parse_with(syn::Ident::parse_any)
        .map_err(|_| syn::Error::new_spanned(&value, "the name of a blueprint must be an identifier"))
}

pub fn blueprint(attrs: TokenStream, item: TokenStream) -> TokenStream {
    expand(attrs, item).unwrap_or_else(syn::Error::into_compile_error)
}

fn check_not_generic(generics: &syn::Generics) -> syn::Result<()> {
    if generics.params.is_empty() {
        return Ok(());
    }
    Err(syn::Error::new_spanned(
        generics,
        "a blueprint cannot be generic",
    ))
}

/// Returns the path of the crate that has the `builder` module.
///
/// Either cursive or cursive_core are good roots.
/// Only look for actual dependencies here: `FoundCrate::Itself` means we are building the crate
/// itself (or one of its examples/tests), and there `::cursive` would not resolve.
/// If we can't find any, assume it's building cursive_core itself.
///
/// Look for `cursive_core` first: this also finds the dev-dependencies, which a library cannot use.
/// A library of views usually depends on `cursive_core`, and only its examples need `cursive`.
pub(super) fn cursive_root() -> TokenStream {
    match ["cursive_core", "cursive-core", "cursive"]
        .into_iter()
        .find_map(|name| match proc_macro_crate::crate_name(name) {
            Ok(proc_macro_crate::FoundCrate::Name(name)) => Some(name),
            _ => None,
        }) {
        Some(name) => {
            let root = syn::Ident::new(&name, Span::call_site());
            quote! { ::#root }
        }
        None => {
            quote! { crate }
        }
    }
}

fn expand(attrs: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let input: syn::Item = syn::parse2(item)?;

    // Parse the initial things given to the #[blueprint(...)] macro.
    // We expect:
    // Positional, first argument: an expression.
    // Optional, named arguments:
    // name = "BlueprintName"
    let attributes: BlueprintAttributes = syn::parse2(attrs)?;

    let root = cursive_root();

    // Then, from the body, we can get:
    // * A list of setter variables
    // * A way to check each setter variable and each parameter.

    match &input {
        syn::Item::Enum(item) => {
            check_not_generic(&item.generics)?;

            // Option A.1: enums are named after a data type (eg: String, Array, Object)
            // Option A.2: enums are using disjoint data types
            // If we can, build a mapping of config types to consumers
            // if let Some(map) = make_map() {
            //     //
            //     let mut cases = Vec::new();

            //     quote! {
            //         match config {
            //             #(#cases),*
            //         }
            //     }
            // } else {
            //     // Plan B: try enums one by one until one works
            //     unimplemented!();
            // }
            let builder = parse_enum(item, &attributes, &root)?;
            Ok(register(&attributes, builder, &root))
        }
        syn::Item::Struct(item) => {
            check_not_generic(&item.generics)?;

            let wrapper_name = field_wrapper(&item.fields)?;
            let builder = parse_struct(&item.fields, &item.ident, &attributes, &root)?;
            let blueprint = register(&attributes, builder, &root);
            let Some(name) = wrapper_name else {
                return Ok(blueprint);
            };

            if let Target::Wrapper { .. } = attributes.target {
                return Err(syn::Error::new(
                    name.span(),
                    "this blueprint is already a wrapper",
                ));
            }
            let view = wrapped_view(Span::call_site());
            let wrapper = BlueprintAttributes {
                name,
                target: Target::Wrapper { view },
                ..attributes
            };
            let builder = parse_struct(&item.fields, &item.ident, &wrapper, &root)?;
            let wrapper = register(&wrapper, builder, &root);
            Ok(quote! { #blueprint #wrapper })
        }
        _ => Err(syn::Error::new_spanned(
            input,
            "expected a struct or an enum",
        )),
    }
}

/// Returns the code that registers a blueprint.
fn register(
    attributes: &BlueprintAttributes,
    builder: TokenStream,
    root: &TokenStream,
) -> TokenStream {
    let name = &attributes.name;
    let with = match attributes.target {
        Target::View => None,
        Target::Wrapper { .. } => Some(quote! { with }),
    };
    quote! {
        #root::manual_blueprint!(#with #name, |config, context| {
            Ok({ #builder })
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{Variables, expand};
    use crate::builder::testing::{Diagnostic, diagnostic, tokens};
    use proc_macro2::{Span, TokenStream, TokenTree};
    use syn::visit::Visit;

    fn error(attrs: &str, item: &str) -> Diagnostic {
        diagnostic(expand(tokens(attrs), tokens(item)))
    }

    fn field_error(attribute: &str) -> Diagnostic {
        let item = format!("struct B {{ #[blueprint({attribute})] a: u64 }}");
        error("V::new()", &item)
    }

    #[test]
    fn a_setter_has_the_location_of_its_field() {
        fn find(tokens: TokenStream, name: &str) -> Option<Span> {
            tokens.into_iter().find_map(|token| match token {
                TokenTree::Group(group) => find(group.stream(), name),
                TokenTree::Ident(ident) if ident == name => Some(ident.span()),
                _ => None,
            })
        }

        for (item, setter, field) in [
            ("struct B { first: u64 }", "set_first", "first"),
            ("struct B { r#type: u64 }", "set_type", "r#type"),
            ("struct B { on_a: Option<_> }", "set_on_a_cb", "on_a"),
            ("enum B { Content(String) }", "set_content", "Content"),
            ("enum B { Type(String) }", "set_type", "Type"),
            ("enum B { Super(String) }", "set_super", "Super"),
        ] {
            let output = expand(tokens("V::new()"), tokens(item)).unwrap();
            let span = find(output, setter).unwrap();
            assert_eq!(span.source_text().as_deref(), Some(field));
        }
    }

    #[test]
    fn finds_the_variables_of_an_expression() {
        for (code, expected) in [
            ("V::new(a, &b, [c], d.e, f.g(h))", "a b c d f h"),
            ("V::new(1..a).with(..b).c(d + e)", "a b d e"),
            ("{ a as u8; V { b: c, d }.e(!f); }", "a c d f"),
            ("V::new((a, b[c]), if d { e } else { f })", "a b c d e f"),
            ("make(a::B, c::d(r#type), e != f)", "e f type"),
            // The arguments of a closure are not fields.
            ("V::new(a).with(move |b, (c, _)| b.d = c + e)", "a e"),
            ("V::new(vec![a; b], vec![c, d])", "a b c d"),
            // Only a format string can contain names.
            ("V::new(\"{a}\", vec![\"{b}\"], format!(\"\", \"{c}\"))", ""),
            ("format!(\"{a} {b:?} {{c}} {d:>e$.f$}\", x = g)", "a b d e f g"),
        ] {
            let expr = syn::parse_str(code).unwrap();
            let mut variables = Variables::default();
            variables.visit_expr(&expr);
            let mut names: Vec<_> = variables.names.into_iter().collect();
            names.sort();
            assert_eq!(names.join(" "), expected, "{code}");
        }
    }

    #[test]
    fn errors_point_at_the_mistake() {
        for (attribute, code, message) in [
            ("seter = add", "seter", "unknown key"),
            ("config = 3", "3", "expected boolean literal"),
            ("setter = |x| x", "|x| x", "expected a method"),
            ("setter = V::add", "V::add", "expected a method"),
            ("foreach = V::add(a)", "V::add(a)", "expected a method"),
            ("setter = set_a, foreach = add", "add", "`foreach` cannot"),
            ("callback = true, setter = add", "add", "`callback = true`"),
            ("on_err = 3", "3", "expected string literal"),
        ] {
            field_error(attribute).check(code, message);
        }

        for (attributes, code, message) in [
            ("V::new(), nmae = \"X\"", "nmae", "unknown key"),
            (
                "V::new(), name = \"My View\"",
                "\"My View\"",
                "must be an identifier",
            ),
            ("make()", "make()", "cannot find a name"),
            ("name = \"X\", V::new()", "name", "expected `with`"),
            ("with = \"my view\", |view| V::new(view)", "\"my view\"", "must be an identifier"),
            ("with = \"v\", V::new(view)", "V::new(view)", "expected a function"),
            ("with = \"v\"", "\"v\"", "expected a function"),
            ("V::new(view), with = \"v\"", "with", "must be on the field"),
            ("with = \"v\", |a, b| V::new(a)", "|a, b| V::new(a)", "expected a function"),
            ("with = \"v\", |view| V::new(view), name = \"X\"", "name", "`with` already"),
        ] {
            error(attributes, "struct B { a: u64 }").check(code, message);
        }

        for (attributes, item, code, message) in [
            (
                "with = \"v\", |view| V::new(view)",
                "struct B { view: u64 }",
                "view",
                "already the wrapped view",
            ),
            (
                "with = \"v\", |view| V::new(view)",
                "struct B { #[blueprint(on_err = \"no\")] a: u64 }",
                "\"no\"",
                "cannot use `on_err`",
            ),
            (
                "V::new(a)",
                "struct B { #[blueprint(on_err = \"no\")] a: u64 }",
                "\"no\"",
                "needs a setter",
            ),
            (
                "V::new(a)",
                "struct B { #[blueprint(with = \"a b\")] a: u64 }",
                "\"a b\"",
                "must be an identifier",
            ),
            (
                "V::new(a, b)",
                "struct B { #[blueprint(with = \"v\")] a: u64, #[blueprint(with = \"w\")] b: u64 }",
                "\"v\"",
                "only one field",
            ),
            (
                "V::new(a)",
                "enum B { A { #[blueprint(with = \"v\")] a: u64 } }",
                "\"v\"",
                "a field of a struct",
            ),
            (
                "with = \"v\", |view| V::new(view)",
                "struct B { #[blueprint(with = \"w\")] a: u64 }",
                "\"w\"",
                "already a wrapper",
            ),
        ] {
            error(attributes, item).check(code, message);
        }

        for (item, code, message) in [
            ("struct B(u64, u64);", "(u64, u64)", "exactly one unnamed field"),
            ("struct B<T> { a: T }", "<T>", "cannot be generic"),
            ("enum B<T> { A(T) }", "<T>", "cannot be generic"),
            (
                "enum B { A(u64, u64) }",
                "(u64, u64)",
                "exactly one unnamed field",
            ),
            ("fn foo() {}", "fn foo() {}", "expected a struct or an enum"),
        ] {
            error("V::new()", item).check(code, message);
        }
    }
}
