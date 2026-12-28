//! A crate of views, with the same dependencies as the ones on crates.io.
//!
//! It checks that the macros work outside of `cursive_core`.

use cursive_core::{
    View,
    view::ViewWrapper,
    views::{BoxedView, TextView},
};

/// Shows a view.
pub struct Frame<T>(T);

impl<T: View> Frame<T> {
    /// Wraps the given view.
    pub fn new(view: T) -> Self {
        Frame(view)
    }

    cursive_core::inner_getters!(self.0: T);
}

impl<T: View> ViewWrapper for Frame<T> {
    cursive_core::wrap_impl!(self.0: T);
}

#[cursive_core::blueprint(Frame::new(view))]
struct FrameBlueprint {
    #[blueprint(with = "frame")]
    view: BoxedView,
}

cursive_core::manual_blueprint!(Title, |config, context| {
    let title: String = context.resolve(config)?;
    Ok(TextView::new(title))
});

cursive_core::fn_blueprint!("ViewCrate.shout", |config, context| {
    let text: String = context.resolve(config)?;
    Ok(text.to_uppercase())
});

#[cfg(test)]
mod tests {
    use super::*;
    use cursive::reexports::serde_json::json;

    #[test]
    fn builds_the_views() {
        let context = cursive::builder::Context::new();
        for config in [
            json!({"Frame": {"view": {"Title": "a"}}}),
            json!({"Title": {"$ViewCrate.shout": "a"}}),
            json!({"TextView": {"content": "a", "with": ["frame"]}}),
        ] {
            if let Err(error) = context.build(&config) {
                panic!("{config}: {error}");
            }
        }
    }
}
