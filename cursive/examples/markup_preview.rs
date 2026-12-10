use cursive::traits::*;
use cursive::utils::markup::cursup;
use cursive::utils::shared::Shared;
use cursive::views::{Dialog, DummyView, EditView, LinearLayout, TextView};

// This example shows an editor for cursup markup, with a live preview.
//
// The `EditView` and the `TextView`s share a value: typing changes it, the preview and the
// character count are computed from it, and the "Clear" button changes it, which the editor
// shows. No view needs a name, and no callback looks one up.

fn main() {
    let mut siv = cursive::default();

    let markup = Shared::new(String::from("Hello /red+bold{world}!"));

    // Computed from `markup` when the screen refreshes, only if it changed.
    let preview = markup.map(|markup| cursup::parse(markup.as_str()));
    let length = markup.map(|markup| format!("{} characters", markup.chars().count()));

    siv.add_layer(
        Dialog::around(
            LinearLayout::vertical()
                .child(TextView::new(
                    "Type some markup, like /blue{blue} or /underline{this}:",
                ))
                .child(EditView::new().shared_content(markup.clone()))
                .child(DummyView)
                .child(TextView::live(preview).min_height(2))
                .child(TextView::live(length))
                .fixed_width(50),
        )
        .title("Markup preview")
        .button("Clear", move |_| markup.set(String::new()))
        .button("Quit", |s| s.quit()),
    );

    siv.run();
}
