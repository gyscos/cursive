use proc_macro2::TokenStream;

// When the builder feature is disabled, just remove the entire thing.
pub fn blueprint(_: TokenStream, _: TokenStream) -> TokenStream {
    TokenStream::new()
}

// Just return the annotated function unchanged.
pub fn callback_helpers(item: TokenStream) -> TokenStream {
    item
}

// The trait is only useful with the feature.
pub fn derive_resolvable(_: TokenStream) -> TokenStream {
    TokenStream::new()
}

// Without the feature, there is no blueprint to document.
pub fn document_blueprints(_: TokenStream) -> TokenStream {
    TokenStream::new()
}
