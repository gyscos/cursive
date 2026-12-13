//! Views that share their state with a `Shared` value follow it, and change it, and any view
//! can follow a value through a `BoundView`.

use crate::{
    Cursive, Printer, Vec2,
    buffer::PrintBuffer,
    direction::{Direction, Orientation},
    event::{Event, EventResult, Key},
    style::GlyphSet,
    theme::Theme,
    utils::shared::Shared,
    view::{Bindable, Nameable, View},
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
fn narrowing_the_range_of_a_slider_moves_its_shared_value_into_it() {
    let width = Shared::new(15);
    let mut slider =
        SliderView::with_range(Orientation::Horizontal, 5..21).shared_value(width.clone());
    slider.set_range(5..11);
    assert_eq!(*width.get(), 10);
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
}

#[test]
fn the_arrow_keys_step_past_the_values_that_a_lens_stores_back() {
    // 21 steps over a volume kept in tenths: odd steps are stored as the next even one.
    let volume = Shared::new(0.6_f32);
    let mut slider = SliderView::horizontal(21).shared_value(volume.lens(
        |volume| (volume * 20.0).round() as usize,
        |volume, step| *volume = (step as f32 / 2.0).round() / 10.0,
    ));

    slider.on_event(Event::Key(Key::Left));
    assert_eq!(*volume.get(), 0.5);
    while slider.on_event(Event::Key(Key::Left)).is_consumed() {}
    assert_eq!(*volume.get(), 0.0);
}

#[test]
fn clicking_the_handle_of_a_slider_out_of_its_range_leaves_the_value() {
    use crate::event::{MouseButton, MouseEvent};

    let width = Shared::new(100);
    let mut slider =
        SliderView::with_range(Orientation::Horizontal, 0..10).shared_value(width.clone());
    let size = slider.required_size(Vec2::new(40, 1));
    slider.layout(size);
    // The handle shows 9, in the last cell.
    slider.on_event(Event::Mouse {
        event: MouseEvent::Press(MouseButton::Left),
        position: Vec2::new(size.x - 1, 0),
        offset: Vec2::zero(),
    });
    assert_eq!(*width.get(), 100);
}

#[test]
fn resizing_a_slider_keeps_a_value_written_from_another_thread_meanwhile() {
    use std::sync::{Arc, Mutex, mpsc};
    use std::thread::JoinHandle;
    use std::time::Duration;
    // How long reading the value waits for the other thread: the slider may hold the value
    // locked, and then the other thread writes after it.
    const WAIT: Duration = Duration::from_millis(100);
    // Runs the next time that the slider reads the value.
    type Hook = Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>;

    let hook: Hook = Arc::default();
    let volume = Shared::new(3_usize);
    let mut slider = SliderView::horizontal(10).shared_value(volume.lens(
        {
            let hook = Arc::clone(&hook);
            move |volume| {
                if let Some(hook) = hook.lock().unwrap().take() {
                    hook();
                }
                *volume
            }
        },
        |volume, value| *volume = value,
    ));
    slider.get_value();
    let writer: Arc<Mutex<Option<JoinHandle<()>>>> = Arc::default();
    *hook.lock().unwrap() = Some(Box::new({
        let (volume, writer) = (volume.clone(), Arc::clone(&writer));
        move || {
            let (done, written) = mpsc::channel();
            *writer.lock().unwrap() = Some(std::thread::spawn(move || {
                volume.set(5);
                let _ = done.send(());
            }));
            let _ = written.recv_timeout(WAIT);
        }
    }));
    // Read again.
    volume.set(3);

    slider.set_range(0..9);
    writer.lock().unwrap().take().unwrap().join().unwrap();
    assert_eq!(*volume.get(), 5);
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
fn an_outside_change_selects_the_first_item_with_the_value() {
    let size = Shared::new(3);
    let mut select = SelectView::new()
        .with_all([("Small", 1), ("Large", 3), ("Default", 1)])
        .shared_selection(&size);
    select.set_selection(2);
    assert_eq!(*size.get(), 1);
    assert_eq!(select.selected_id(), Some(2));

    // No item has it: the selection stays.
    size.set(5);
    assert_eq!(select.selected_id(), Some(2));
    size.set(1);
    assert_eq!(select.selected_id(), Some(0));
}

#[test]
fn a_bound_list_lets_the_selected_item_change() {
    let city = Shared::new(String::from("a"));
    let mut select = SelectView::new()
        .with_all_str(["a", "b"])
        .shared_selection(&city);
    select.set_selection(1);
    assert!(select.get_item_mut(1).is_some());
}

#[test]
fn removing_the_selected_first_item_runs_on_select() {
    let city = Shared::new(String::from("a"));
    let selected = Shared::new(String::new());
    let mut select = SelectView::new()
        .with_all_str(["a", "b"])
        .shared_selection(&city)
        .on_select({
            let selected = selected.clone();
            move |_, city: &String| selected.set(city.clone())
        });
    let callback = select.remove_item(0);
    callback(&mut Cursive::new());
    assert_eq!(*city.get(), "b");
    assert_eq!(*selected.get(), "b");
}

#[derive(Clone)]
struct Order {
    size: u32,
    note: String,
}

#[test]
fn a_change_to_another_part_of_a_value_keeps_the_selected_item() {
    let order = Shared::new(Order {
        size: 3,
        note: String::new(),
    });
    let mut select = SelectView::new()
        .with_all([("Small", 1), ("Large", 3), ("Default", 1)])
        .shared_selection(order.lens(|order| order.size, |order, size| order.size = size));
    select.on_event(Event::Key(Key::Down));
    assert_eq!(select.selected_id(), Some(2));

    order.update(|order| order.note.push('x'));
    assert_eq!(select.selected_id(), Some(2));
}

#[test]
fn sorting_a_bound_list_keeps_the_selected_item_among_equal_values() {
    let size = Shared::new(1);
    let mut select = SelectView::new()
        .with_all([("B", 1), ("A", 1)])
        .shared_selection(&size);
    select.set_selection(1);

    select.sort_by_label();
    assert_eq!(select.selected_id(), Some(0));
}

#[test]
fn removing_the_selected_item_keeps_a_selection_made_meanwhile() {
    use std::sync::{Arc, Mutex, mpsc};
    use std::thread::JoinHandle;
    use std::time::Duration;
    // How long a comparison waits for the other thread: the view may hold the value locked, and
    // then the other thread writes after it.
    const WAIT: Duration = Duration::from_millis(100);
    // The comparisons until the one that tells whether the removed item had the shared value.
    const CHECK: usize = 3;

    // Compared by name, and runs the hook at the `CHECK`th comparison.
    #[derive(Clone)]
    struct City {
        name: &'static str,
        hook: Arc<Mutex<Hook>>,
    }

    #[derive(Default)]
    struct Hook {
        comparisons: usize,
        run: Option<Box<dyn FnOnce() + Send>>,
    }

    impl PartialEq for City {
        fn eq(&self, other: &City) -> bool {
            let run = {
                let mut hook = self.hook.lock().unwrap();
                hook.comparisons += 1;
                if hook.comparisons == CHECK {
                    hook.run.take()
                } else {
                    None
                }
            };
            if let Some(run) = run {
                run();
            }
            self.name == other.name
        }
    }

    let hook: Arc<Mutex<Hook>> = Arc::default();
    let city = |name| City {
        name,
        hook: Arc::clone(&hook),
    };
    let selected = Shared::new(city("A"));
    let mut select = SelectView::new()
        .with_all([("A", city("A")), ("B", city("B")), ("C", city("C"))])
        .shared_selection(&selected);
    select.selected_id();
    let writer: Arc<Mutex<Option<JoinHandle<()>>>> = Arc::default();
    *hook.lock().unwrap() = Hook {
        comparisons: 0,
        run: Some(Box::new({
            let (selected, writer, c) = (selected.clone(), Arc::clone(&writer), city("C"));
            move || {
                let (done, written) = mpsc::channel();
                *writer.lock().unwrap() = Some(std::thread::spawn(move || {
                    selected.set(c);
                    let _ = done.send(());
                }));
                let _ = written.recv_timeout(WAIT);
            }
        })),
    };

    select.remove_item(0);
    writer.lock().unwrap().take().unwrap().join().unwrap();
    assert_eq!(selected.get().name, "C");
}

#[test]
fn a_selection_replaced_by_a_list_can_read_it_when_dropped() {
    use std::sync::Arc;
    type Slot = Arc<parking_lot::Mutex<Option<Shared<City>>>>;

    // Compared by name, and reads the selection that holds it, when dropped.
    #[derive(Clone)]
    struct City(&'static str, Slot);

    impl PartialEq for City {
        fn eq(&self, other: &City) -> bool {
            self.0 == other.0
        }
    }

    impl Drop for City {
        fn drop(&mut self) {
            if let Some(selected) = self.1.lock().as_ref() {
                selected.version();
            }
        }
    }

    let slot = Slot::default();
    let selected = Shared::new(City("a", Arc::clone(&slot)));
    *slot.lock() = Some(selected.clone());
    let mut select = SelectView::new()
        .with_all([
            ("a", City("a", Arc::clone(&slot))),
            ("b", City("b", Arc::clone(&slot))),
        ])
        .shared_selection(&selected);
    select.set_selection(1);
    assert_eq!(selected.get().0, "b");
    slot.lock().take();
}

#[test]
fn enter_submits_the_highlighted_item_that_a_lens_stores_as_another() {
    // At least one guest: no guest is stored as one.
    let guests = Shared::new(5_u32);
    let submitted = Shared::new(None);
    let mut select = SelectView::new()
        .with_all([("None", 0_u32), ("One", 1), ("Two", 2)])
        .shared_selection(guests.lens(|guests| *guests, |guests, n| *guests = n.max(1)))
        .on_submit({
            let submitted = submitted.clone();
            move |_, guests: &u32| submitted.set(Some(*guests))
        });

    // No item has 5: the first one is highlighted.
    if let EventResult::Consumed(Some(callback)) = select.on_event(Event::Key(Key::Enter)) {
        callback(&mut Cursive::new());
    }
    assert_eq!(*guests.get(), 1);
    assert_eq!(*submitted.get(), Some(0));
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
fn jumping_to_an_item_by_its_first_letter_selects_it_once() {
    // Counts its changes, and keeps the city in capitals.
    #[derive(Clone)]
    struct Form {
        city: String,
        changes: usize,
    }

    let form = Shared::new(Form {
        city: String::from("PARIS"),
        changes: 0,
    });
    let mut select = SelectView::new()
        .with_all_str(["Paris", "Lyon", "Nice"])
        .autojump()
        .shared_selection(form.lens(
            |form| form.city.clone(),
            |form, city: String| {
                form.city = city.to_uppercase();
                form.changes += 1;
            },
        ));
    select.on_event(Event::Char('n'));
    assert_eq!(form.get().city, "NICE");
    assert_eq!(form.get().changes, 1);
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
fn an_open_popup_changes_the_current_shared_selection() {
    let city = Shared::new(String::from("Paris"));
    let mut siv = Cursive::new();
    siv.add_layer(
        SelectView::new()
            .with_all_str(["Paris", "Lyon"])
            .popup()
            .shared_selection(city.clone())
            .with_name("city"),
    );
    siv.layout(Vec2::new(20, 10));

    siv.on_event(Event::Key(Key::Enter));
    // While the popup is open.
    let other = Shared::new(String::from("Paris"));
    siv.call_on_name("city", |select: &mut SelectView| {
        select.set_shared_selection(&other);
    });
    for key in [Key::Down, Key::Enter] {
        siv.on_event(Event::Key(key));
    }
    assert_eq!(*city.get(), "Paris");
    assert_eq!(*other.get(), "Lyon");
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
fn drawing_radio_buttons_finds_the_selected_one_once() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    // Counts the comparisons of sizes.
    #[derive(Clone)]
    struct Size {
        value: usize,
        comparisons: Arc<AtomicUsize>,
    }

    impl PartialEq for Size {
        fn eq(&self, other: &Self) -> bool {
            self.comparisons.fetch_add(1, Ordering::Relaxed);
            self.value == other.value
        }
    }

    const BUTTONS: usize = 100;
    let comparisons = Arc::new(AtomicUsize::new(0));
    let size = |value| Size {
        value,
        comparisons: Arc::clone(&comparisons),
    };
    // The last button.
    let shared = Shared::new(size(BUTTONS - 1));
    let mut group = RadioGroup::new().shared_selection(&shared);
    let mut buttons: Vec<_> = (0..BUTTONS)
        .map(|value| group.button(size(value), ""))
        .collect();

    comparisons.store(0, Ordering::Relaxed);
    for button in &mut buttons {
        render(button);
    }
    assert!(comparisons.load(Ordering::Relaxed) <= BUTTONS + 1);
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
fn a_bound_text_view_is_laid_out_once_per_change() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    // A live closure runs once per layout pass.
    let passes = Arc::new(AtomicUsize::new(0));
    let title = Shared::new(String::from("ab"));
    let mut siv = Cursive::new();
    siv.add_fullscreen_layer(
        LinearLayout::vertical()
            .child(TextView::live({
                let passes = Arc::clone(&passes);
                move || {
                    passes.fetch_add(1, Ordering::Relaxed);
                    String::new()
                }
            }))
            .child(TextView::empty().bound(&title, |view, title| view.set_content(title.as_str()))),
    );
    let size = Vec2::new(20, 5);
    siv.layout(size);
    let first = passes.swap(0, Ordering::Relaxed);
    siv.layout(size);
    let unchanged = passes.swap(0, Ordering::Relaxed);
    title.set(String::from("abcd"));
    siv.layout(size);
    let changed = passes.swap(0, Ordering::Relaxed);
    assert_eq!((first, unchanged, changed), (1, 1, 1));
}

#[test]
fn an_edit_view_changed_while_it_is_measured_is_measured_again() {
    use crate::view::ViewWrapper;
    use crate::views::EditView;
    use std::sync::Mutex;

    // Changes the text right after the parent reads the key, as another thread could.
    struct Racing {
        inner: EditView,
        text: Shared<String>,
        next: Mutex<Option<String>>,
    }

    impl ViewWrapper for Racing {
        crate::wrap_impl!(self.inner: EditView);

        fn wrap_layout_key(&self) -> u64 {
            let key = self.inner.layout_key();
            if let Some(next) = self.next.lock().unwrap().take() {
                self.text.set(next);
            }
            key
        }
    }

    let text = Shared::new(String::from("ab"));
    let mut layout = LinearLayout::horizontal().child(Racing {
        inner: EditView::new().shared_content(&text),
        text: text.clone(),
        next: Mutex::new(Some(String::from("abcdefgh"))),
    });
    let constraint = Vec2::new(50, 1);
    assert_eq!(layout.required_size(constraint), Vec2::new(9, 1));

    // As wide as the text that the key was read from.
    text.set(String::from("xy"));
    assert_eq!(layout.required_size(constraint), Vec2::new(3, 1));
}
