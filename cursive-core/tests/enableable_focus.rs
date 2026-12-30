use cursive_core::{
    direction::Direction,
    event::{Event, Key},
    view::View,
    views::{Button, EnableableView, LinearLayout},
};

#[test]
fn tab_skips_a_disabled_wrapper() {
    let mut layout = LinearLayout::horizontal()
        .child(Button::new("First", |_| {}))
        .child(EnableableView::new(Button::new("Disabled", |_| {})).disabled())
        .child(Button::new("Last", |_| {}));
    layout.layout((40, 1).into());
    layout.take_focus(Direction::front()).unwrap();
    layout.on_event(Event::Key(Key::Tab));
    println!("Tab from First: focus index {}", layout.get_focus_index());
    assert_eq!(layout.get_focus_index(), 2);
    layout.on_event(Event::Shift(Key::Tab));
    assert_eq!(layout.get_focus_index(), 0);
}

#[test]
fn enabling_the_wrapper_restores_focus() {
    let mut view = EnableableView::new(Button::new("Button", |_| {}));
    assert!(view.take_focus(Direction::none()).is_ok());
    view.disable();
    assert!(view.take_focus(Direction::none()).is_err());
    view.enable();
    assert!(view.take_focus(Direction::none()).is_ok());
}
