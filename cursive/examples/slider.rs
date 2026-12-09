use cursive::Cursive;
use cursive::direction::Orientation;
use cursive::traits::*;
use cursive::view::SizeConstraint;
use cursive::views::{Dialog, SliderView};

fn main() {
    let mut siv = cursive::default();

    siv.add_global_callback('q', |s| s.quit());

    // Let's add a simple slider in a dialog.
    // Moving the slider will update the dialog's title.
    // And pressing "Enter" will show a new dialog.
    siv.add_layer(
        Dialog::around(
            // Values from 1 to 10: the end of the range is excluded.
            SliderView::with_range(Orientation::Horizontal, 1..11)
                // Spreads the 10 steps over 28 cells.
                .length(SizeConstraint::Fixed(28))
                // Sets the initial value
                .value(7)
                .on_change(|s, v| {
                    let title = format!("{v: ^5}");
                    s.call_on_name("dialog", |view: &mut Dialog| view.set_title(title));
                })
                .on_enter(|s, v| {
                    s.pop_layer();
                    s.add_layer(
                        Dialog::text(format!("Lucky number {v}!")).button("Ok", Cursive::quit),
                    );
                }),
        )
        .title("  7  ")
        .with_name("dialog"),
    );

    siv.run();
}
