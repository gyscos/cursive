use cursive_core::{
    Printer, Vec2,
    buffer::PrintBuffer,
    event::Event,
    theme::Theme,
    view::View,
    views::{LinearLayout, ListView, TextArea},
};
use log::{LevelFilter, Log, Metadata, Record};
use std::{cell::RefCell, sync::Mutex};

struct Capture(Mutex<Vec<String>>);

impl Log for Capture {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &Record<'_>) {
        let message = format!("{}: {}", record.target(), record.args());
        self.0.lock().unwrap().push(message);
    }

    fn flush(&self) {}
}

static LOG: Capture = Capture(Mutex::new(Vec::new()));

// This needs its own test binary, as it sets the global logger.
#[test]
fn layout_draw_and_typing_do_not_log_at_debug() {
    log::set_logger(&LOG).unwrap();
    log::set_max_level(LevelFilter::Debug);

    let size = Vec2::new(30, 8);
    let theme = Theme::default();
    let buffer = RefCell::new(PrintBuffer::new());
    buffer.borrow_mut().resize(size);

    let mut layout = LinearLayout::vertical()
        .child(TextArea::new().content("Write a note\non two lines"))
        .child(ListView::new().child("Name", TextArea::new().content("Alice")));
    layout.required_size(size);
    layout.layout(size);
    layout.draw(&Printer::new(size, &theme, &buffer));
    layout.on_event(Event::Char('x'));

    assert_eq!(*LOG.0.lock().unwrap(), Vec::<String>::new());
}
