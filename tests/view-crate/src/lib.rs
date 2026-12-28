//! A crate of views, with the same dependencies as the ones on crates.io.
//!
//! It checks that the macros work outside of `cursive_core`.

use cursive_core::{
    Cursive, View,
    builder::Resolvable,
    immut1,
    view::ViewWrapper,
    views::{BoxedView, Button, LinearLayout, TextView},
};

/// The blueprints of this crate.
pub mod blueprints {
    cursive_core::document_blueprints!(crate);
}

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

impl Frame<Button> {
    /// Creates a button that calls `on_press`.
    #[cursive_core::callback_helpers]
    pub fn action<F>(on_press: F) -> Self
    where
        F: Fn(&mut Cursive) + Send + Sync + 'static,
    {
        Frame(Button::new("Action", on_press))
    }

    /// Creates a button that quits after `presses`.
    pub fn quit_after(mut presses: usize) -> Self {
        Self::action(immut1!(move |siv: &mut Cursive| {
            presses = presses.saturating_sub(1);
            if presses == 0 {
                siv.quit();
            }
        }))
    }
}

cursive_core::manual_blueprint!(Action, |config, context| {
    Ok(Frame::action_with_cb(context.resolve(config)?))
});

cursive_core::manual_blueprint!(Title, |config, context| {
    let title: String = context.resolve(config)?;
    Ok(TextView::new(title))
});

cursive_core::manual_blueprint!(Notice from {
    cursive_core::reexports::serde_json::json!({"Frame": {"view": {"Title": "$."}}})
});

cursive_core::manual_blueprint!(with framed_twice, |_config, _context| {
    Ok(|view| Frame::new(Frame::new(view)))
});

cursive_core::fn_blueprint!(
    /// Changes a text to upper case.
    "ViewCrate.shout",
    |config, context| {
        let text: String = context.resolve(config)?;
        Ok(text.to_uppercase())
    }
);

#[derive(Resolvable)]
struct Line {
    text: String,
}

#[cursive_core::blueprint(LinearLayout::vertical(), name = "Lines")]
struct LinesBlueprint {
    #[blueprint(foreach = add_child(TextView::new(lines.text)))]
    lines: Vec<Line>,
}

#[cfg(test)]
mod tests {
    use cursive::reexports::serde_json::json;

    #[test]
    fn builds_the_views() {
        let mut context = cursive::builder::Context::new();
        context.store("quit", crate::Frame::action_cb(|siv| siv.quit()));
        for config in [
            json!({"Frame": {"view": {"Title": "a"}}}),
            json!({"Title": {"$ViewCrate.shout": "a"}}),
            json!({"TextView": {"content": "a", "with": ["frame", "framed_twice"]}}),
            json!({"Notice": "a"}),
            json!({"Lines": {"lines": [{"text": "a"}, {"text": "b"}]}}),
            json!({"Action": "$Cursive.quit"}),
            json!({"Action": "$quit"}),
        ] {
            if let Err(error) = context.build(&config) {
                panic!("{config}: {error}");
            }
        }
    }

    #[test]
    fn each_blueprint_has_a_page() {
        // This only has to compile.
        #[allow(unused_imports)]
        use crate::blueprints::{
            functions::ViewCrate_shout,
            views::{Action, Frame, Lines, Notice, Title},
            wrappers::{frame, framed_twice},
        };
    }
}
