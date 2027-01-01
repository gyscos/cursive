use cursive_core::{
    Printer, Vec2, buffer::PrintBuffer, style::BaseColor, theme::Theme,
    utils::markup::StyledString, view::View, views::Button,
};
use std::cell::RefCell;

#[test]
fn set_label_keeps_the_style() {
    // A highlighted shortcut letter, then plain text.
    let mut label = StyledString::styled("S", BaseColor::Green.light());
    label.append_plain("ave");

    let mut button = Button::new("Quit", |_| ());
    button.set_label(label);
    assert_eq!(button.label(), "<Save>");

    let size = button.required_size(Vec2::new(20, 1));
    assert_eq!(size, Vec2::new(6, 1));

    let theme = Theme::default();
    let buffer = RefCell::new(PrintBuffer::new());
    buffer.borrow_mut().resize(size);
    button.layout(size);
    button.draw(&Printer::new(size, &theme, &buffer));

    let buffer = buffer.borrow();
    let front = |x| buffer.cell_style(Vec2::new(x, 0)).unwrap().color.front;
    assert_eq!(buffer.cell_text(Vec2::new(1, 0)), Some("S"));
    assert_eq!(front(1), BaseColor::Green.light());
    assert_ne!(front(2), BaseColor::Green.light());
}

#[test]
fn set_label_still_takes_any_string() {
    fn rename<S: Into<String>>(button: &mut Button, label: S) {
        button.set_label(label);
    }

    let mut button = Button::new("Quit", |_| ());
    rename(&mut button, "Save");
    assert_eq!(button.label(), "<Save>");
    rename(&mut button, String::from("Cancel"));
    assert_eq!(button.label(), "<Cancel>");
}
