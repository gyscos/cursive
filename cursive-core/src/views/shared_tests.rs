//! Views that share their state with a `Shared` value follow it, and change it, and any view
//! can follow a value through a `BoundView`.

use crate::{
    Cursive, Printer, Vec2,
    buffer::PrintBuffer,
    direction::{Direction, Orientation},
    event::{Event, EventResult, Key},
    style::GlyphSet,
    theme::Theme,
    utils::shared::{Derived, Shared, Writable},
    view::{Bindable, View},
    views::{
        Checkbox, Dialog, LinearLayout, RadioGroup, SelectView, SliderView, TextContent, TextView,
    },
};
use std::cell::RefCell;

/// Lays out and draws the screen of `siv`, returning its rows.
fn screen(siv: &mut Cursive, size: Vec2) -> Vec<String> {
    siv.layout(size);
    let mut buffer = PrintBuffer::new();
    buffer.resize(size);
    let buffer = RefCell::new(buffer);
    siv.draw(&buffer);
    let buffer = buffer.borrow();
    (0..size.y)
        .map(|y| {
            let row: String = (0..size.x)
                .map(|x| match buffer.cell_text(Vec2::new(x, y)) {
                    None | Some("") => " ",
                    Some(text) => text,
                })
                .collect();
            row.trim_end().to_string()
        })
        .collect()
}

/// Refreshes the screen of `siv` after a change, and again as long as it asks for a refresh, as
/// the event loop does. Returns its rows.
fn settle(siv: &mut Cursive, size: Vec2) -> Vec<String> {
    const MAX_FRAMES: usize = 10;
    // The change that this refresh is for.
    siv.take_shared_changes();
    for _ in 0..MAX_FRAMES {
        let rows = screen(siv, size);
        if !siv.take_shared_changes() {
            return rows;
        }
    }
    panic!("still asking for a refresh after {MAX_FRAMES} frames");
}

/// A slider on `own`, bound to follow `from` plus one.
fn follower(own: impl Into<Writable<usize>>, from: impl Into<Derived<usize>>) -> impl View {
    SliderView::horizontal(100)
        .shared_value(own)
        .bound(from, |slider, from| {
            slider.set_value(*from + 1);
        })
}

/// Lays out a view at the size it asks for and draws it, returning its first row.
fn render(view: &mut dyn View) -> String {
    let size = view.required_size(Vec2::new(40, 10));
    view.layout(size);
    let mut buffer = PrintBuffer::new();
    buffer.resize(size);
    let buffer = RefCell::new(buffer);
    let mut theme = Theme::retro();
    theme.glyphs = GlyphSet::Ascii;
    view.draw(&Printer::new(size, &theme, &buffer));
    let buffer = buffer.borrow();
    (0..size.x)
        .map(|x| match buffer.cell_text(Vec2::new(x, 0)) {
            None | Some("") => " ",
            Some(text) => text,
        })
        .collect()
}

#[test]
fn a_checkbox_shows_a_reset_made_from_code() {
    let agreed = Shared::new(true);
    let mut checkbox = Checkbox::new().shared_checked(agreed.clone());
    assert_eq!(render(&mut checkbox), "[X]");

    agreed.set(false);
    assert_eq!(render(&mut checkbox), "[ ]");

    checkbox.on_event(Event::Char(' '));
    assert!(*agreed.get());
}

#[test]
fn a_slider_shares_its_value_in_the_units_of_its_range() {
    let width = Shared::new(9);
    let mut slider =
        SliderView::with_range(Orientation::Horizontal, 5..21).shared_value(width.clone());
    assert_eq!(slider.get_value(), 9);

    slider.on_event(Event::Key(Key::Right));
    assert_eq!(*width.get(), 10);

    // Out of the range: shown at the closest end, and left as it is.
    width.set(100);
    assert_eq!(slider.get_value(), 20);
    assert_eq!(*width.get(), 100);
}

#[test]
fn a_toggle_that_the_value_refuses_does_not_run_on_change() {
    // The terms can't be unchecked.
    let terms = Shared::new(true);
    let mut checkbox = Checkbox::new()
        .shared_checked(terms.lens(|terms| *terms, |terms, _| *terms = true))
        .on_change(|_, _| ());
    let result = checkbox.toggle();
    assert!(checkbox.is_checked());
    assert!(matches!(result, EventResult::Consumed(None)));
}

#[test]
fn a_slider_reports_the_value_that_was_stored() {
    // 21 steps over a volume kept in tenths.
    let volume = Shared::new(0.5_f32);
    let reported = Shared::new(0);
    let mut slider = SliderView::horizontal(21)
        .shared_value(volume.lens(
            |volume| (volume * 20.0).round() as usize,
            |volume, step| *volume = (step as f32 / 2.0).round() / 10.0,
        ))
        .on_change({
            let reported = reported.clone();
            move |_, value| reported.set(value)
        });
    let mut siv = Cursive::new();
    let mut press = |slider: &mut SliderView, key: Key| {
        reported.set(0);
        if let EventResult::Consumed(Some(callback)) = slider.on_event(Event::Key(key)) {
            callback(&mut siv);
        }
        *reported.get()
    };

    // Step 11 is stored as step 12.
    assert_eq!(press(&mut slider, Key::Right), 12);
    assert_eq!(slider.get_value(), 12);
    // Step 11 again, stored as 12: no change.
    assert_eq!(press(&mut slider, Key::Left), 0);
}

#[test]
fn a_select_view_follows_its_shared_selection_and_changes_it() {
    let city = Shared::new(String::from("Lyon"));
    let mut select = SelectView::new()
        .with_all_str(["Paris", "Lyon", "Nice"])
        .shared_selection(city.clone());
    assert_eq!(select.selected_id(), Some(1));

    select.on_event(Event::Key(Key::Down));
    assert_eq!(*city.get(), "Nice");

    city.set(String::from("Paris"));
    assert_eq!(select.selected_id(), Some(0));

    // No item has the value yet: the selection stays, until one does.
    city.set(String::from("Lille"));
    assert_eq!(select.selected_id(), Some(0));
    select.add_item_str("Lille");
    assert_eq!(select.selected_id(), Some(3));
}

#[test]
fn a_shared_selection_that_no_item_has_stays_until_an_item_is_submitted() {
    let city = Shared::new(String::from("c"));
    let mut select = SelectView::new()
        .with_all_str(["a", "b", "c", "d"])
        .shared_selection(&city)
        .on_submit(|_, _: &String| ());
    // The list will have it later.
    city.set(String::from("Berlin"));

    // Whichever item is highlighted: here "c", then "b", then "a".
    for id in [2, 1, 0] {
        select.remove_item(id);
        assert_eq!(*city.get(), "Berlin");
    }

    select.on_event(Event::Key(Key::Enter));
    assert_eq!(*city.get(), "d");

    // Without `on_submit`, Enter selects it too.
    let mut select = SelectView::new()
        .with_all_str(["a", "b"])
        .shared_selection(&city);
    city.set(String::from("Berlin"));
    select.on_event(Event::Key(Key::Enter));
    assert_eq!(*city.get(), "a");
}

#[test]
fn enter_submits_a_shared_selection_changed_since_the_last_draw() {
    let city = Shared::new(String::from("a"));
    let submitted = Shared::new(String::new());
    let mut select = SelectView::new()
        .with_all_str(["a", "b", "c"])
        .shared_selection(&city)
        .on_submit({
            let submitted = submitted.clone();
            move |_, city: &String| submitted.set(city.clone())
        });
    render(&mut select);
    city.set(String::from("c"));

    let mut siv = Cursive::new();
    if let EventResult::Consumed(Some(callback)) = select.on_event(Event::Key(Key::Enter)) {
        callback(&mut siv);
    }
    assert_eq!(*city.get(), "c");
    assert_eq!(*submitted.get(), "c");
}

#[test]
fn a_shared_selection_stays_on_its_item_when_the_items_change() {
    let city = Shared::new(String::from("c"));
    let mut select = SelectView::new()
        .with_all_str(["a", "b", "c", "d"])
        .shared_selection(&city);
    let selection = |select: &SelectView| select.selection().map(|city| city.to_string());

    select.remove_item(0);
    assert_eq!(selection(&select).as_deref(), Some("c"));
    select.insert_item_str(0, "x");
    assert_eq!(selection(&select).as_deref(), Some("c"));
    select.sort();
    assert_eq!(selection(&select).as_deref(), Some("c"));
    // Entering the view from below would select the last item.
    select.take_focus(Direction::up()).unwrap();
    assert_eq!(selection(&select).as_deref(), Some("c"));
    assert_eq!(*city.get(), "c");

    // Removing it selects the one before it, and the shared selection follows.
    select.remove_item(select.selected_id().unwrap());
    assert_eq!(*city.get(), "b");
}

#[test]
fn choosing_in_a_popup_select_view_changes_its_shared_selection() {
    let city = Shared::new(String::from("Paris"));
    let mut siv = Cursive::new();
    siv.add_layer(
        SelectView::new()
            .with_all_str(["Paris", "Lyon"])
            .popup()
            .shared_selection(city.clone()),
    );
    siv.layout(Vec2::new(20, 10));

    // Opens the popup, then picks the second item.
    for key in [Key::Enter, Key::Down, Key::Enter] {
        siv.on_event(Event::Key(key));
    }
    assert_eq!(*city.get(), "Lyon");
}

#[test]
fn a_radio_group_follows_its_shared_selection_and_changes_it() {
    let size = Shared::new(2);
    let mut group = RadioGroup::new().shared_selection(size.clone());
    let mut small = group.button(1, "S");
    let mut large = group.button(2, "L");
    assert_eq!(render(&mut large), "(X) L");
    assert_eq!(render(&mut small), "( ) S");

    size.set(1);
    assert_eq!(render(&mut small), "(X) S");
    assert_eq!(group.selected_id(), 0);

    large.on_event(Event::Char(' '));
    assert_eq!(*size.get(), 2);
}

#[test]
fn radio_buttons_with_equal_values_show_the_one_selected_last() {
    let size = Shared::new(1);
    let mut group = RadioGroup::new().shared_selection(&size);
    let mut first = group.button(1, "A");
    let mut second = group.button(1, "B");
    assert_eq!(render(&mut first), "(X) A");
    assert_eq!(render(&mut second), "( ) B");

    second.on_event(Event::Char(' '));
    assert_eq!(render(&mut first), "( ) A");
    assert_eq!(render(&mut second), "(X) B");
}

#[test]
fn a_bound_view_is_measured_with_the_latest_value() {
    let title = Shared::new(String::from("ab"));
    let mut layout = LinearLayout::vertical()
        .child(TextView::empty().bound(&title, |view, title| view.set_content(title.as_str())));
    let room = Vec2::new(20, 5);
    // Twice: the layout caches the size it computed the second time.
    for _ in 0..2 {
        assert_eq!(layout.required_size(room), Vec2::new(2, 1));
    }

    title.set(String::from("abcd"));
    assert_eq!(layout.required_size(room), Vec2::new(4, 1));
}

#[test]
fn a_view_bound_in_a_layer_behind_the_front_one_follows() {
    let status = Shared::new(String::from("offline"));
    let shown = TextContent::new("");
    let mut siv = Cursive::new();
    siv.add_layer(
        TextView::new_with_content(shown.clone())
            .bound(&status, |view, status| view.set_content(status.as_str())),
    );
    siv.add_layer(Dialog::info("In front"));

    status.set(String::from("online"));
    siv.layout(Vec2::new(30, 10));
    assert_eq!(shown.get_content().source(), "online");
}

#[test]
fn views_reading_a_value_that_a_bound_view_changes_show_it_in_the_same_refresh() {
    // Choosing a country fills the list of cities and selects the first one, which labels above
    // and below the list show.
    let country = Shared::new("fr");
    let city = Shared::new(String::from("Paris"));
    let label = || TextView::live(city.map(|city| format!("City: {city}")));
    let cities = SelectView::new()
        .with_all_str(["Paris", "Lyon"])
        .shared_selection(&city)
        .bound(&country, |cities, country| {
            if *country == "de" {
                cities.clear();
                cities.add_all_str(["Berlin", "Bonn"]);
                cities.set_selection(0);
            }
        });
    let mut siv = Cursive::new();
    siv.add_fullscreen_layer(
        LinearLayout::vertical()
            .child(label())
            .child(cities)
            .child(label()),
    );
    let size = Vec2::new(14, 4);
    assert_eq!(screen(&mut siv, size)[0], "City: Paris");
    siv.take_shared_changes();

    country.set("de");
    assert!(siv.take_shared_changes());
    assert_eq!(
        screen(&mut siv, size),
        ["City: Berlin", "Berlin", "Bonn", "City: Berlin"]
    );
    assert!(!siv.take_shared_changes());
}

#[test]
fn bound_layers_writing_parts_of_one_form_in_a_chain_show_the_last_value() {
    #[derive(Clone, Default)]
    struct Form {
        a: usize,
        b: usize,
    }
    let source = Shared::new(0);
    let form = Shared::new(Form::default());
    let mut siv = Cursive::new();
    // The layers are laid out from the back: each one writes a part that a layer behind it reads.
    siv.add_fullscreen_layer(TextView::live(form.map(|form| format!("b {}", form.b))));
    siv.add_layer(follower(
        form.lens(|form| form.b, |form, b| form.b = b),
        form.map(|form| form.a),
    ));
    siv.add_layer(follower(
        form.lens(|form| form.a, |form, a| form.a = a),
        &source,
    ));
    let size = Vec2::new(30, 10);
    settle(&mut siv, size);

    source.set(10);
    assert_eq!(settle(&mut siv, size)[0], "b 12");
}

#[test]
fn bound_layers_writing_one_value_show_the_last_value() {
    let source = Shared::new(0);
    let value = Shared::new(0_usize);
    let mut siv = Cursive::new();
    siv.add_fullscreen_layer(TextView::live(value.map(|value| format!("v {value}"))));
    // Keeps the value even.
    siv.add_layer(SliderView::horizontal(100).shared_value(&value).bound(
        &value,
        |slider, value| {
            slider.set_value(*value / 2 * 2);
        },
    ));
    siv.add_layer(SliderView::horizontal(100).shared_value(&value).bound(
        &source,
        |slider, source| {
            slider.set_value(*source);
        },
    ));
    let size = Vec2::new(30, 10);
    settle(&mut siv, size);

    source.set(11);
    assert_eq!(settle(&mut siv, size)[0], "v 10");
}
