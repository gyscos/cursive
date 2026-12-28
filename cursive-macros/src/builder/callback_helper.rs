use proc_macro2::{Span, TokenStream, TokenTree};
use quote::{ToTokens, format_ident, quote};

use std::collections::HashSet;
use syn::ext::IdentExt;

/// The callback parameter of a function.
struct CallbackParam<'a> {
    /// Such as `Fn(&mut Cursive)`.
    bound: syn::TraitBound,

    /// The name of the argument.
    arg_name: &'a syn::Ident,

    /// The generic type of the argument. There is none for `impl Fn()`.
    type_name: Option<&'a syn::Ident>,
}

fn arg_name(arg: &syn::PatType) -> syn::Result<&syn::Ident> {
    match arg.pat.as_ref() {
        syn::Pat::Ident(pat) => Ok(&pat.ident),
        pat => Err(syn::Error::new_spanned(
            pat,
            "the callback argument must be a plain name",
        )),
    }
}

fn typed_args(signature: &syn::Signature) -> impl Iterator<Item = &syn::PatType> {
    signature.inputs.iter().filter_map(|arg| match arg {
        syn::FnArg::Typed(arg) => Some(arg),
        syn::FnArg::Receiver(_) => None,
    })
}

fn find_arg_name<'a>(
    signature: &'a syn::Signature,
    type_name: &syn::Ident,
) -> syn::Result<&'a syn::Ident> {
    typed_args(signature)
        .find(|arg| matches!(arg.ty.as_ref(), syn::Type::Path(ty) if ty.path.is_ident(type_name)))
        .ok_or_else(|| {
            syn::Error::new_spanned(
                type_name,
                format!("cannot find an argument of type `{type_name}`"),
            )
        })
        .and_then(arg_name)
}

/// Finds the first `Fn`, `FnMut` or `FnOnce` bound.
fn find_fn_bound<'a>(
    bounds: impl IntoIterator<Item = &'a syn::TypeParamBound>,
) -> Option<&'a syn::TraitBound> {
    bounds.into_iter().find_map(|bound| match bound {
        syn::TypeParamBound::Trait(bound) => {
            let name = &bound.path.segments.last()?.ident;
            (name == "Fn" || name == "FnMut" || name == "FnOnce").then_some(bound)
        }
        _ => None,
    })
}

fn find_callback(signature: &syn::Signature) -> syn::Result<CallbackParam<'_>> {
    // Option A: fn foo<F: Fn()>(f: F)
    for param in signature.generics.type_params() {
        if let Some(bound) = find_fn_bound(&param.bounds) {
            return Ok(CallbackParam {
                bound: bound.clone(),
                arg_name: find_arg_name(signature, &param.ident)?,
                type_name: Some(&param.ident),
            });
        }
    }

    // Option B: fn foo<F>(f: F) where F: Fn()
    let where_clause = signature.generics.where_clause.as_ref();
    for predicate in where_clause.iter().flat_map(|clause| &clause.predicates) {
        if let syn::WherePredicate::Type(predicate) = predicate
            && let Some(bound) = find_fn_bound(&predicate.bounds)
        {
            let type_name = match &predicate.bounded_ty {
                syn::Type::Path(path) => path.path.get_ident(),
                _ => None,
            };
            let type_name = type_name.ok_or_else(|| {
                syn::Error::new_spanned(
                    &predicate.bounded_ty,
                    "the type of the callback must be a generic parameter",
                )
            })?;
            let mut bound = bound.clone();
            if bound.lifetimes.is_none() {
                // From `for<'a> F: Fn(&'a str)`.
                bound.lifetimes = predicate.lifetimes.clone();
            }
            return Ok(CallbackParam {
                bound,
                arg_name: find_arg_name(signature, type_name)?,
                type_name: Some(type_name),
            });
        }
    }

    // Option C: fn foo(f: impl Fn())
    for arg in typed_args(signature) {
        if let syn::Type::ImplTrait(impl_trait) = arg.ty.as_ref()
            && let Some(bound) = find_fn_bound(&impl_trait.bounds)
        {
            return Ok(CallbackParam {
                bound: bound.clone(),
                arg_name: arg_name(arg)?,
                type_name: None,
            });
        }
    }

    Err(syn::Error::new_spanned(
        signature,
        "cannot find a callback argument, such as `callback: F` with `F: Fn(&mut Cursive)`",
    ))
}

/// The name of a generic parameter. Lifetimes start with `'`.
fn param_name(param: &syn::GenericParam) -> String {
    match param {
        syn::GenericParam::Type(param) => param.ident.to_string(),
        syn::GenericParam::Const(param) => param.ident.to_string(),
        syn::GenericParam::Lifetime(param) => param.lifetime.to_string(),
    }
}

/// Returns the names in this code that can be generic parameters. Lifetimes start with `'`.
///
/// This does not include the `Item` of `Iterator<Item = T>`. It includes the `Item` of `T::Item`, but not
/// inside of a type such as `dyn Trait` or `fn()`, or in the length of an array. Changing this would
/// change the generics of the generated functions.
fn names(code: impl ToTokens) -> HashSet<String> {
    fn is_punct(token: Option<&TokenTree>, expected: char) -> bool {
        matches!(token, Some(TokenTree::Punct(punct)) if punct.as_char() == expected)
    }

    fn visit(tokens: TokenStream, is_nested: bool, names: &mut HashSet<String>) {
        let tokens: Vec<_> = tokens.into_iter().collect();
        let is_punct_at =
            |i: Option<usize>, expected| is_punct(i.and_then(|i| tokens.get(i)), expected);

        // How many `<` are open.
        let mut depth = 0;
        // The depth where a type such as `dyn Trait` started, if we are in one.
        let mut other_type = None;
        for (i, token) in tokens.iter().enumerate() {
            let previous = i.checked_sub(1);
            let in_other_type = is_nested || other_type.is_some();
            match token {
                TokenTree::Group(group) => visit(group.stream(), in_other_type, names),
                TokenTree::Punct(punct) => match punct.as_char() {
                    '<' => depth += 1,
                    '>' if !is_punct_at(previous, '-') => {
                        depth -= 1;
                        other_type = other_type.filter(|start| *start <= depth);
                    }
                    ',' => other_type = other_type.filter(|start| *start < depth),
                    // A pointer, or the length of an array.
                    '*' | ';' => other_type = other_type.or(Some(depth)),
                    _ => (),
                },
                TokenTree::Ident(ident) if ident == "dyn" || ident == "fn" || ident == "impl" => {
                    other_type = other_type.or(Some(depth));
                }
                TokenTree::Ident(ident) => {
                    let is_in_path =
                        is_punct_at(previous, ':') && is_punct_at(i.checked_sub(2), ':');
                    let is_assoc_type = is_punct_at(Some(i + 1), '=');
                    if !(in_other_type && is_in_path) && !is_assoc_type {
                        let is_lifetime = is_punct_at(previous, '\'');
                        let prefix = if is_lifetime { "'" } else { "" };
                        names.insert(format!("{prefix}{ident}"));
                    }
                }
                TokenTree::Literal(_) => (),
            }
        }
    }

    let mut result = HashSet::new();
    visit(code.into_token_stream(), false, &mut result);
    result
}

fn bound_to_dyn(bound: &syn::TraitBound) -> TokenStream {
    quote!(::std::sync::Arc<dyn #bound + Send + Sync>)
}

fn get_arity(bound: &syn::TraitBound) -> syn::Result<usize> {
    match bound.path.segments.last().map(|segment| &segment.arguments) {
        Some(syn::PathArguments::Parenthesized(args)) => Ok(args.inputs.len()),
        _ => Err(syn::Error::new_spanned(
            bound,
            "expected the arguments of the callback, such as `Fn(&mut Cursive)`",
        )),
    }
}

/// Generate two helper functions to help working with callbacks in cursive blueprints.
///
/// # Problem to solve
///
/// When writing cursive blueprints, it is often necessary to load parameters or variables.
///
/// Some of these have simple types like `u64` or `String`, but in some cases we need to load a
/// callback. Most of the time, the existing setter function will take a generic `<F: Fn(...)>`.
///
/// In this case, the blueprint loading the variable and the user storing the variable need
/// to use the exact same type (otherwise, downcasting will not work). This is made complicated by Rust's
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
/// Most importantly, it increases the chances of the two sides not using _exactly_ the same type,
/// leading to failures when attempting to load the variable for the blueprint.
///
/// # Solution
///
/// This is where this macro comes into play: from an original function that requires a closure, it
/// generates two helper functions:
/// * A _maker_ function, to be used when storing variables. This function takes a generic type
///   implementing the same `Fn` trait as the desired callback, and returns it wrapped in the
///   correct trait object. It will be named `{name}_cb`, where `{name}` is the name of the
///   original function this macro is attached to.
/// * A _setter_ function, to be used when writing blueprints. This function wraps the original
///   function, but takes a trait-object instead of a generic `Fn` type, and unwraps it
///   internally. It will be named `{name}_with_cb`, where `{name}` is the name of the original
///   function this macro is attached to.
///
/// # Notes
///
/// * The wrapped function doesn't even have to take `self`, it can be a "static" constructor
///   method.
/// * The `maker` function always takes a `Fn`, not a `FnMut` or `FnOnce`. Use the
///   `cursive::immut1!` (and others) macros to wrap a `FnMut` into a `Fn` if you need it.
///
/// # Examples
///
/// ```rust,ignore
/// struct Foo {
///     callback: Box<dyn Fn(&mut Cursive) + Send + Sync>,
/// }
///
/// impl Foo {
///     // This will generate 2 extra functions:
///     // * `new_cb` to wrap a closure into the proper "shareable" type.
///     // * `new_with_cb` that takes the "shareable" type instead of `F`, and internally calls
///     //   `new` itself.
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
/// cursive::blueprint!(Foo, |config, context| {
///     // In a blueprint, we use `new_with_cb` to resolve the proper callback type.
///     let foo =
///         Foo::new_with_cb(context.resolve(config["callback"])?);
///
///     Ok(foo)
/// });
///
/// // Elsewhere
/// fn foo() {
///     let mut context = cursive::builder::Context::new();
///
///     // When storing the callback, we use `new_cb` to wrap it into a shareable type.
///     context.store("callback", Foo::new_cb(|s| s.quit()));
/// }
/// ```
pub fn callback_helpers(item: TokenStream) -> TokenStream {
    // Keep the function after an error, or each call to it would cause another one.
    expand(&item).unwrap_or_else(|error| {
        let error = error.into_compile_error();
        quote! { #item #error }
    })
}

fn expand(item: &TokenStream) -> syn::Result<TokenStream> {
    // Read the tokens. Should be a function.
    let input: syn::ImplItemFn = syn::parse2(item.clone())?;
    let signature = &input.sig;

    // TODO: use attrs to customize the setter/maker names
    // * Set the wrapper name
    // * Set the setter name
    // * Specify the generic parameter to wrap.

    // The wrapped function should have (at least) one generic type parameter.
    // This type parameter should include a function bound.
    // It could be specified in many ways: impl Fn, <F: Fn>, where F: Fn...
    let callback = find_callback(signature)?;
    let cb_arg_name = callback.arg_name;

    // Fn-ify the function bound
    let mut fn_bound = callback.bound;
    if let Some(segment) = fn_bound.path.segments.last_mut() {
        segment.ident = syn::Ident::new("Fn", Span::call_site());
    }

    // We will deduce a dyn-able type from this bound (a Arc<dyn Fn(Input) -> Output)
    let dyn_type = bound_to_dyn(&fn_bound);

    // set_on_foo | new
    let fn_ident = &signature.ident;
    let fn_name = fn_ident.unraw().to_string();

    // on_foo | new
    let (maker_name, setter_name) = match fn_name.strip_prefix("set_") {
        Some(base) => (format!("{base}_cb"), format!("{fn_name}_cb")),
        None => (format!("{fn_name}_cb"), format!("{fn_name}_with_cb")),
    };

    // We will then append to the function 2 helper functions:
    // * A callback-maker function: takes the same function type, return the dyn-able type.
    // on_foo_cb | new_cb
    let maker_ident = syn::Ident::new(&maker_name, Span::call_site());

    // The maker only has the generics that the callback mentions: the caller could not infer others.
    //
    // It does not have the `where` clause, which can mention these others. If the callback needs a
    // bound, such as `T: Iterator` for `Fn(T::Item)`, it must be with the generic itself.
    let type_name = callback.type_name.map(|name| name.to_string());
    let mentioned = names(&fn_bound);
    let (lifetimes, generics): (Vec<_>, Vec<_>) = signature
        .generics
        .params
        .iter()
        .filter(|param| mentioned.contains(&param_name(param)))
        .filter(|param| Some(param_name(param)) != type_name)
        .partition(|param| matches!(param, syn::GenericParam::Lifetime(_)));
    let is_f_used = generics.iter().any(|param| param_name(param) == "F");
    let maker_type = format_ident!("{}", if is_f_used { "Callback" } else { "F" });

    let maker_doc = format!(
        r#"Helper method to store a callback of the correct type for [`Self::{fn_ident}`].

This is mostly useful when using this view in a template."#
    );
    let maker_fn = quote! {
        #[doc = #maker_doc]
        pub fn #maker_ident
            <#(#lifetimes,)* #maker_type: #fn_bound + 'static + Send + Sync, #(#generics),*>
            ( #cb_arg_name: #maker_type ) -> #dyn_type
        {
            ::std::sync::Arc::new(#cb_arg_name)
        }
    };

    // * A callback-setter function: takes the dyn-able type (and maybe other vars), and call the

    // set_on_foo_cb | new_with_cb
    let setter_ident = syn::Ident::new(&setter_name, Span::call_site());

    let return_type = &signature.output;

    // The setter only forwards its arguments: leave out `mut` and `ref`.
    let args_signature = signature.inputs.iter().cloned().map(|mut arg| {
        match &mut arg {
            syn::FnArg::Receiver(receiver) => receiver.mutability = None,
            syn::FnArg::Typed(arg) => {
                if let syn::Pat::Ident(pat) = arg.pat.as_mut() {
                    if &pat.ident == cb_arg_name {
                        return quote! { #cb_arg_name: #dyn_type };
                    }
                    pat.mutability = None;
                    pat.by_ref = None;
                }
            }
        }
        quote! { #arg }
    });

    // a,b,c... for as many arguments as the function takes.
    let cb_args: Vec<_> = (0..get_arity(&fn_bound)?)
        .map(|i| format_ident!("a{i}"))
        .collect();
    let cb_args = quote! {
        #(#cb_args),*
    };

    let args_call = signature.inputs.iter().map(|arg| match arg {
        syn::FnArg::Receiver(_) => quote! { self },
        syn::FnArg::Typed(arg) => match arg.pat.as_ref() {
            syn::Pat::Ident(pat) if &pat.ident == cb_arg_name => quote! {
                move |#cb_args| { (*#cb_arg_name)(#cb_args) }
            },
            syn::Pat::Ident(pat) => pat.ident.to_token_stream(),
            pat => pat.to_token_stream(),
        },
    });

    // The setter has all generics, except for the type of the callback.
    let generics = signature
        .generics
        .params
        .iter()
        .filter(|param| Some(param_name(param)) != type_name);
    let where_clause = signature
        .generics
        .where_clause
        .iter()
        .flat_map(|where_clause| &where_clause.predicates)
        .filter(|predicate| match predicate {
            syn::WherePredicate::Type(syn::PredicateType {
                bounded_ty: syn::Type::Path(path),
                ..
            }) => {
                // `F`, or a path such as `F::Output`.
                let first = path.path.segments.first();
                first.map(|segment| &segment.ident) != callback.type_name
            }
            // The arguments of the function usually imply these ones, such as `'a: 'b`.
            _ => false,
        });

    // TODO: omit the Function's trait bound when we forward it
    // TODO: decide:
    // - should we just take a Arc<dyn Fn> instead of impl Fn?
    // - or should we take (config, context) and parse there instead? And maybe do nothing on null?
    let setter_doc = format!(
        r#"Helper method to call [`Self::{fn_ident}`] with a variable from a config.

This is mostly useful when writing a cursive blueprint for this view."#
    );
    let setter_fn = quote! {
        #[doc = #setter_doc]
        pub fn #setter_ident < #(#generics),* > (#(#args_signature),*) #return_type
        where
            #(#where_clause,)*
        {

            Self::#fn_ident(#(#args_call),*)

        }
    };

    // main wrapped function.
    Ok(quote! {
        #input

        #maker_fn

        #setter_fn
    })
}

#[cfg(test)]
mod tests {
    use super::{callback_helpers, expand};
    use crate::builder::testing::{diagnostic, tokens};

    #[test]
    fn names_are_possible_generics() {
        let cases = [
            ("Fn(&mut A, B) -> C", "A B C Fn mut"),
            ("Fn(&'a T) -> [u8; N]", "'a Fn N T u8"),
            ("Fn(T::Item)", "Fn Item T"),
            ("Fn(&dyn Iterator<Item = T>)", "Fn Iterator T"),
            ("Fn(&dyn a::T, B::Item)", "B Fn Item a"),
            ("Fn(&dyn A<u8, b::T>)", "A Fn b u8"),
            ("Fn(Box<dyn a::T>, B::Item)", "B Box Fn Item a"),
            ("Fn(X<Box<dyn a::T>, B::Item>)", "B Box Fn Item X a"),
            ("Fn(fn(x: T, a::U) -> b::V, B::Item)", "B Fn Item T a b x"),
            ("Fn(*const a::T)", "Fn a const"),
            ("Fn([u8; a::N])", "Fn a u8"),
        ];
        for (bound, expected) in cases {
            let mut names: Vec<_> = super::names(tokens(bound)).into_iter().collect();
            names.sort();
            assert_eq!(names.join(" "), expected, "{bound}");
        }
    }

    #[test]
    fn errors_point_at_the_mistake() {
        for (item, code, message) in [
            (
                "fn set_a(&mut self, a: u64) {}",
                "fn set_a(&mut self, a: u64)",
                "cannot find a callback argument",
            ),
            (
                "fn set_a<F: Fn()>(&mut self, a: Vec<F>) {}",
                "F",
                "cannot find an argument of type `F`",
            ),
            (
                "fn set_a(&mut self, (a, b): impl Fn()) {}",
                "(a, b)",
                "must be a plain name",
            ),
            (
                "fn set_a<F>(&mut self, a: F) where Vec<F>: Fn() {}",
                "Vec<F>",
                "must be a generic parameter",
            ),
            ("struct A;", "struct", "expected `fn`"),
        ] {
            diagnostic(expand(&tokens(item))).check(code, message);
        }
    }

    #[test]
    fn the_function_stays_after_an_error() {
        let item = "fn set_a (& mut self , a : u64) { }";
        let output = callback_helpers(tokens(item)).to_string();
        assert!(output.starts_with(&tokens(item).to_string()), "{output}");
        assert!(output.contains("compile_error"), "{output}");
    }
}
