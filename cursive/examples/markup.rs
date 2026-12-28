use cursive::cursup;
use cursive::views::{Dialog, TextView};

fn main() {
    let mut siv = cursive::default();

    // This creates a `StyledString`. It can also include values, like `format!`.
    let styled = cursup!("Isn't /red{that} /light_blue+bold{cool?}");

    // TextView can natively accept StyledString.
    siv.add_layer(Dialog::around(TextView::new(styled)).button("Hell yeah!", |s| s.quit()));

    siv.run();
}
