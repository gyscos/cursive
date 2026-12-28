//! Helpers to test the errors of the macros.

use proc_macro2::TokenStream;

/// An error, and the source code that it points at.
#[derive(Debug)]
pub struct Diagnostic {
    code: String,
    message: String,
}

impl Diagnostic {
    /// Checks the exact code, and a part of the message.
    #[track_caller]
    pub fn check(&self, code: &str, message: &str) {
        assert_eq!(self.code, code, "{self:?}");
        assert!(self.message.contains(message), "{self:?}");
    }
}

pub fn tokens(source: &str) -> TokenStream {
    source.parse().unwrap()
}

/// Returns the error of a macro that must fail.
#[track_caller]
pub fn diagnostic(result: syn::Result<TokenStream>) -> Diagnostic {
    let error = result.expect_err("the macro accepted invalid code");
    Diagnostic {
        code: error.span().source_text().unwrap_or_default(),
        message: error.to_string(),
    }
}
