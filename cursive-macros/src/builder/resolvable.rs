use proc_macro2::TokenStream;
use quote::quote;
use syn::ext::IdentExt;

use super::blueprint::{Loader, cursive_root};

pub fn derive_resolvable(item: TokenStream) -> TokenStream {
    expand(item).unwrap_or_else(syn::Error::into_compile_error)
}

fn expand(item: TokenStream) -> syn::Result<TokenStream> {
    let input: syn::DeriveInput = syn::parse2(item)?;
    let fields = match &input.data {
        syn::Data::Struct(syn::DataStruct {
            fields: syn::Fields::Named(fields),
            ..
        }) => &fields.named,
        _ => {
            return Err(syn::Error::new_spanned(
                &input.ident,
                "`Resolvable` can only be derived for a struct with named fields",
            ));
        }
    };

    let root = cursive_root();
    let loaders: Vec<_> = fields.iter().map(parse_field).collect::<Result<_, _>>()?;
    for (index, (field, loader)) in fields.iter().zip(&loaders).enumerate() {
        let is_same = |other: &Loader| other.config_name == loader.config_name;
        if loaders[..index].iter().any(is_same) {
            return Err(syn::Error::new_spanned(
                &field.ident,
                "another field already uses this key",
            ));
        }
    }
    let keys = loaders.iter().map(|loader| &loader.config_name);
    let names = fields.iter().map(|field| &field.ident);
    let values = loaders.iter().map(|loader| loader.value(&root));

    let name = &input.ident;
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();
    Ok(quote! {
        #[automatically_derived]
        impl #impl_generics #root::builder::Resolvable for #name #ty_generics #where_clause {
            fn from_config(
                config: &#root::builder::Config,
                context: &#root::builder::Context,
            ) -> ::std::result::Result<Self, #root::builder::Error> {
                #root::builder::check_keys(config, &[#(#keys),*])?;
                ::std::result::Result::Ok(Self {
                    #(#names: #values,)*
                })
            }
        }
    })
}

// #[resolvable(config = false, config_name = "foo", default = Foo::default())]
pub(super) fn parse_field(field: &syn::Field) -> syn::Result<Loader> {
    let mut loader = Loader {
        no_config: false,
        config_name: field.ident.as_ref().map(|name| name.unraw().to_string()),
        ty: field.ty.clone(),
        default: None,
    };
    for attr in &field.attrs {
        if !attr.path().is_ident("resolvable") {
            continue;
        }
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("config") {
                let config: syn::LitBool = meta.value()?.parse()?;
                loader.no_config = !config.value();
            } else if meta.path.is_ident("config_name") {
                let name: syn::LitStr = meta.value()?.parse()?;
                loader.config_name = Some(name.value());
            } else if meta.path.is_ident("default") {
                loader.default = Some(meta.value()?.parse()?);
            } else {
                return Err(
                    meta.error("unknown key: expected `config`, `config_name` or `default`")
                );
            }
            Ok(())
        })?;
    }
    Ok(loader)
}

#[cfg(test)]
mod tests {
    use super::expand;
    use crate::builder::testing::{diagnostic, tokens};

    #[test]
    fn errors_point_at_the_mistake() {
        for (item, code, message) in [
            ("struct A(u8);", "A", "a struct with named fields"),
            ("enum A { B }", "A", "a struct with named fields"),
            (
                "struct A { #[resolvable(setter = b)] a: u8 }",
                "setter",
                "expected `config`, `config_name` or `default`",
            ),
            (
                "struct A { a: u8, #[resolvable(config_name = \"a\")] b: u8 }",
                "b",
                "another field already uses this key",
            ),
        ] {
            diagnostic(expand(tokens(item))).check(code, message);
        }
    }
}
