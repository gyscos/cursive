//! Checks that views get matching focus events: one or more `take_focus`, then one `FocusLost`.

use crate::{
    Cursive, Rect, Vec2,
    direction::Direction,
    event::{Event, EventResult, Key, MouseButton, MouseEvent},
    view::{CannotFocus, Nameable, Resizable, Selector, View},
    views::{
        Button, Canvas, CircularFocus, Dialog, EnableableView, FixedLayout, FocusTracker,
        HideableView, LayerPosition, LinearLayout, ListView, ScreensView, ScrollView, StackView,
        TabView, stack_view::Modeless,
    },
};
use parking_lot::Mutex;
use std::sync::Arc;

/// The focus events of several views, in order.
pub(crate) type FocusLog = Arc<Mutex<Vec<String>>>;

/// A view that logs `+name` when it takes the focus, and `-name` when it loses it. It uses `x`.
pub(crate) fn logged(name: impl Into<String>, log: &FocusLog) -> Canvas<()> {
    let name = name.into();
    let taken = (format!("+{name}"), log.clone());
    let lost = (format!("-{name}"), log.clone());
    Canvas::new(())
        .with_required_size(|_, _| Vec2::new(1, 1))
        .with_take_focus(move |_, _| {
            taken.1.lock().push(taken.0.clone());
            Ok(EventResult::consumed())
        })
        .with_on_event(move |_, event| match event {
            Event::FocusLost => {
                lost.1.lock().push(lost.0.clone());
                EventResult::Ignored
            }
            Event::Char('x') => EventResult::consumed(),
            _ => EventResult::Ignored,
        })
}

const SIZE: Vec2 = Vec2 { x: 20, y: 6 };

type Container = fn(&FocusLog) -> Box<dyn View>;

/// Containers with the views `a` and `b`. `b` has a name.
const CONTAINERS: [(&str, Container); 11] = [
    ("LinearLayout", |log| {
        Box::new(
            LinearLayout::vertical()
                .child(logged("a", log))
                .child(logged("b", log).with_name("b")),
        )
    }),
    ("FixedLayout", |log| {
        Box::new(
            FixedLayout::new()
                .child(Rect::from_size((0, 0), (1, 1)), logged("a", log))
                .child(
                    Rect::from_size((0, 1), (1, 1)),
                    logged("b", log).with_name("b"),
                ),
        )
    }),
    ("ListView", |log| {
        Box::new(
            ListView::new()
                .child("", logged("a", log))
                .child("", logged("b", log).with_name("b")),
        )
    }),
    ("Dialog", |log| {
        Box::new(Dialog::around(logged("b", log).with_name("b")).button("Ok", |_| ()))
    }),
    ("TabView", |log| {
        Box::new(
            TabView::new()
                .tab("A", logged("a", log))
                .tab("B", logged("b", log).with_name("b")),
        )
    }),
    ("nested ListView", |log| {
        let list = ListView::new()
            .child("", logged("a", log))
            .child("", logged("b", log).with_name("b"));
        Box::new(LinearLayout::vertical().child(list).child(logged("c", log)))
    }),
    ("nested Dialog", |log| {
        let dialog = Dialog::around(logged("b", log).with_name("b")).button("Ok", |_| ());
        let layout = FixedLayout::new()
            .child(Rect::from_size((0, 0), (20, 5)), dialog)
            .child(Rect::from_size((0, 5), (1, 1)), logged("a", log));
        Box::new(CircularFocus::new(layout).wrap_tab())
    }),
    ("ListView with a nested layout", |log| {
        let layout = LinearLayout::horizontal()
            .child(logged("a", log))
            .child(logged("b", log).with_name("b"));
        Box::new(
            ListView::new()
                .child("", layout)
                .child("", logged("c", log))
                .child("", logged("d", log)),
        )
    }),
    ("ListView with a nested Dialog", |log| {
        let dialog = Dialog::around(logged("b", log).with_name("b")).button("Ok", |_| ());
        Box::new(
            ListView::new()
                .child("", dialog)
                .child("", logged("c", log)),
        )
    }),
    ("ScrollView", |log| {
        let list = ListView::new()
            .child("", logged("a", log))
            .child("", logged("b", log).with_name("b"));
        Box::new(ScrollView::new(list))
    }),
    ("ScrollView with a view that refuses the focus", |log| {
        let text = logged("a", log)
            .with_take_focus(|_, _| Err(CannotFocus))
            .fixed_height(20);
        Box::new(
            LinearLayout::vertical()
                .child(ScrollView::new(text))
                .child(logged("b", log).with_name("b")),
        )
    }),
];

fn click(view: &mut dyn View, position: Vec2) {
    drop(view.on_event(Event::Mouse {
        offset: Vec2::zero(),
        position,
        event: MouseEvent::Press(MouseButton::Left),
    }));
}

type Operation = fn(&mut dyn View);

const OPS: [(&str, Operation); 18] = [
    ("take none", |view| drop(view.take_focus(Direction::none()))),
    ("take front", |view| {
        drop(view.take_focus(Direction::front()))
    }),
    ("take back", |view| drop(view.take_focus(Direction::back()))),
    ("lost", |view| drop(view.on_event(Event::FocusLost))),
    ("Tab", |view| drop(view.on_event(Event::Key(Key::Tab)))),
    ("Shift+Tab", |view| {
        drop(view.on_event(Event::Shift(Key::Tab)))
    }),
    ("Down", |view| drop(view.on_event(Event::Key(Key::Down)))),
    ("Up", |view| drop(view.on_event(Event::Key(Key::Up)))),
    ("x", |view| drop(view.on_event(Event::Char('x')))),
    ("q", |view| drop(view.on_event(Event::Char('q')))),
    ("PageDown", |view| {
        drop(view.on_event(Event::Key(Key::PageDown)))
    }),
    ("Home", |view| drop(view.on_event(Event::Key(Key::Home)))),
    ("End", |view| drop(view.on_event(Event::Key(Key::End)))),
    ("Refresh", |view| drop(view.on_event(Event::Refresh))),
    ("click 0", |view| click(view, Vec2::new(0, 0))),
    ("click 1", |view| click(view, Vec2::new(2, 1))),
    ("layout", |view| view.layout(SIZE)),
    ("focus b", |view| {
        drop(view.focus_view(&Selector::Name("b")))
    }),
];

#[test]
fn focus_events_match_in_every_container() {
    const LEN: u32 = 3;

    for (name, container) in CONTAINERS {
        for sequence in 0..OPS.len().pow(LEN) {
            let ops: Vec<_> = (0..LEN)
                .map(|i| OPS[sequence / OPS.len().pow(i) % OPS.len()])
                .collect();
            let log = FocusLog::default();
            let mut view = container(&log);
            view.required_size(SIZE);
            view.layout(SIZE);
            for (_, op) in &ops {
                op(&mut *view);
            }
            let ops: Vec<_> = ops.iter().map(|(name, _)| name).collect();
            view.on_event(Event::FocusLost);

            let entries = log.lock();
            let mut open = Vec::new();
            for entry in &*entries {
                let (sign, child) = entry.split_at(1);
                let was_open = open.contains(&child);
                open.retain(|name| *name != child);
                if sign == "+" {
                    open.push(child);
                } else {
                    assert!(was_open, "{name}, {ops:?}: extra FocusLost in {entries:?}");
                }
            }
            assert!(
                open.is_empty(),
                "{name}, {ops:?}: no FocusLost in {entries:?}"
            );
        }
    }
}

#[test]
fn a_disabled_or_hidden_view_loses_the_focus() {
    let log = FocusLog::default();
    let mut view = EnableableView::new(logged("a", &log));
    view.take_focus(Direction::none()).unwrap();
    view.disable();
    view.on_event(Event::FocusLost);

    let mut view = HideableView::new(logged("b", &log));
    view.take_focus(Direction::none()).unwrap();
    view.hide();
    view.on_event(Event::FocusLost);
    assert_eq!(*log.lock(), ["+a", "-a", "+b", "-b"]);
}

#[test]
fn tab_skips_a_disabled_wrapper() {
    let mut layout = LinearLayout::horizontal()
        .child(Button::new("First", |_| {}))
        .child(EnableableView::new(Button::new("Disabled", |_| {})).disabled())
        .child(Button::new("Last", |_| {}));
    layout.layout((40, 1).into());
    layout.take_focus(Direction::front()).unwrap();
    layout.on_event(Event::Key(Key::Tab));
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

#[test]
fn a_child_that_replaces_the_focused_one_takes_the_focus() {
    let log = FocusLog::default();
    let area = Rect::from_size((0, 0), (1, 1));
    let mut layout = FixedLayout::new().child(area, logged("old", &log));
    layout.take_focus(Direction::none()).unwrap();
    layout.remove_child(0);
    layout.add_child(area, logged("new", &log));
    layout.layout(SIZE);
    layout.on_event(Event::FocusLost);
    assert_eq!(*log.lock(), ["+old", "+new", "-new"]);
}

#[test]
fn a_list_does_not_focus_a_row_without_having_the_focus() {
    let log = FocusLog::default();
    let area = Rect::from_size((0, 0), (1, 1));
    let mut layout = FixedLayout::new().child(area, ListView::new());
    layout.take_focus(Direction::none()).unwrap_err();
    let list = layout.get_child_mut(0).unwrap();
    let list = list.downcast_mut::<ListView>().unwrap();
    list.add_child("", logged("row", &log));
    layout.on_event(Event::Refresh);
    assert!(log.lock().is_empty());

    layout.on_event(Event::Char('x'));
    layout.on_event(Event::FocusLost);
    assert_eq!(log.lock().last().unwrap(), "-row");
}

#[test]
fn a_tracker_around_a_named_view_sees_the_focus() {
    let log = FocusLog::default();
    let push = |entry: &'static str| {
        let log = log.clone();
        move |_: &mut _| {
            log.lock().push(entry.to_string());
            EventResult::Ignored
        }
    };
    let silent = Canvas::new(()).with_take_focus(|_, _| Ok(EventResult::consumed()));
    let tracker = FocusTracker::new(silent.with_name("tracked"))
        .on_focus(push("+tracked"))
        .on_focus_lost(push("-tracked"));
    let mut layout = LinearLayout::vertical()
        .child(logged("a", &log))
        .child(tracker);
    layout.take_focus(Direction::none()).unwrap();
    layout.focus_view(&Selector::Name("tracked")).unwrap();
    layout.on_event(Event::FocusLost);
    assert_eq!(*log.lock(), ["+a", "+tracked", "-a", "-tracked"]);
}

#[test]
fn a_changed_list_does_not_take_the_focus_of_another_view() {
    let log = FocusLog::default();
    let mut layout = LinearLayout::vertical()
        .child(ListView::new().child("", logged("row", &log)))
        .child(logged("b", &log).with_name("b"));
    layout.take_focus(Direction::none()).unwrap();
    layout.set_focus_index(1).unwrap();
    let list = layout.get_child_mut(0).unwrap();
    list.downcast_mut::<ListView>().unwrap().row_mut(0);
    log.lock().clear();
    layout.focus_view(&Selector::Name("b")).unwrap();
    assert_eq!(*log.lock(), ["+b"]);
}

#[test]
fn rows_that_a_list_passes_over_return_their_callbacks() {
    let log = FocusLog::default();
    let row = |name: &str| {
        let push = |entry: String| {
            let log = log.clone();
            move |_: &mut _| {
                let (entry, log) = (entry.clone(), log.clone());
                EventResult::with_cb(move |_| log.lock().push(entry.clone()))
            }
        };
        FocusTracker::new(logged(name, &FocusLog::default()))
            .on_focus(push(format!("+{name}")))
            .on_focus_lost(push(format!("-{name}")))
    };
    let mut list = ListView::new()
        .child("", row("a"))
        .child("", row("b"))
        .child("", row("c"));
    drop(list.take_focus(Direction::none()));
    list.on_event(Event::Key(Key::PageDown))
        .process(&mut crate::Cursive::new());
    assert_eq!(*log.lock(), ["+b", "-b", "+c", "-a"]);
}

#[test]
fn home_and_end_do_not_focus_the_rows_between() {
    let log = FocusLog::default();
    let mut list = ListView::new()
        .child("", logged("a", &log))
        .child("", logged("b", &log))
        .child("", logged("c", &log));
    list.take_focus(Direction::none()).unwrap();
    list.on_event(Event::Key(Key::End));
    assert_eq!(list.focus(), 2);
    list.on_event(Event::Key(Key::Home));
    assert_eq!(list.focus(), 0);
    assert_eq!(*log.lock(), ["+a", "+c", "-a", "+a", "-c"]);
}

#[test]
fn removing_children_keeps_the_focus_events_in_pairs() {
    let log = FocusLog::default();
    let mut list = ListView::new()
        .child("", logged("a", &log))
        .child("", logged("b", &log));
    list.take_focus(Direction::none()).unwrap();
    list.remove_child(0);
    list.on_event(Event::Char('x'));
    list.on_event(Event::FocusLost);
    assert_eq!(std::mem::take(&mut *log.lock()), ["+a", "+b", "-b"]);

    let area = |y| Rect::from_size((0, y), (1, 1));
    let mut layout = FixedLayout::new()
        .child(area(0), logged("a", &log))
        .child(area(1), logged("b", &log));
    layout.set_focus_index(1).unwrap();
    layout.remove_child(0);
    layout.layout(SIZE);
    layout.on_event(Event::FocusLost);
    assert_eq!(*log.lock(), ["+b", "-b"]);
}

/// The layers that a `StackView` must have, from back to front.
#[derive(Default)]
struct LayerModel {
    layers: Vec<LayerInfo>,
    added: usize,
}

#[derive(Clone)]
struct LayerInfo {
    name: String,
    modal: bool,
}

impl LayerModel {
    fn add(&mut self, stack: &mut StackView, log: &FocusLog, modal: bool) {
        let name = self.added.to_string();
        self.added += 1;
        let view = logged(name.clone(), log).with_name(name.clone());
        if modal {
            stack.add_layer(view);
        } else {
            stack.add_layer(Modeless(view));
        }
        self.layers.push(LayerInfo { name, modal });
    }

    /// The names of the layers that can receive keys.
    fn active(&self) -> Vec<&str> {
        let first = self.layers.iter().rposition(|layer| layer.modal);
        let active = &self.layers[first.unwrap_or(0)..];
        active.iter().map(|layer| layer.name.as_str()).collect()
    }
}

type LayerOperation = fn(&mut StackView, &mut LayerModel, &FocusLog);

const LAYER_OPS: [(&str, LayerOperation); 9] = [
    ("add", |stack, model, log| model.add(stack, log, true)),
    ("add modeless", |stack, model, log| {
        model.add(stack, log, false)
    }),
    ("pop", |stack, model, _| {
        stack.pop_layer();
        model.layers.pop();
    }),
    ("back to front", |stack, model, _| {
        if !model.layers.is_empty() {
            stack.move_to_front(LayerPosition::FromBack(0));
            model.layers.rotate_left(1);
        }
    }),
    ("front modeless", |stack, model, _| {
        if let Some(layer) = model.layers.last_mut() {
            stack.set_modal(LayerPosition::FromFront(0), false);
            layer.modal = false;
        }
    }),
    ("x", |stack, _, _| drop(stack.on_event(Event::Char('x')))),
    ("focus back", |stack, model, _| {
        if let Some(layer) = model.layers.first() {
            stack.focus_view(&Selector::Name(&layer.name)).unwrap();
        }
    }),
    ("lost", |stack, _, _| drop(stack.on_event(Event::FocusLost))),
    ("layout", |stack, _, _| stack.layout(SIZE)),
];

#[test]
fn the_layers_that_can_receive_keys_have_the_focus() {
    const LEN: u32 = 5;

    for sequence in 0..LAYER_OPS.len().pow(LEN) {
        let ops: Vec<_> = (0..LEN)
            .map(|i| LAYER_OPS[sequence / LAYER_OPS.len().pow(i) % LAYER_OPS.len()])
            .collect();
        let log = FocusLog::default();
        let mut stack = StackView::new();
        let mut model = LayerModel::default();
        model.add(&mut stack, &log, true);
        for (_, op) in &ops {
            op(&mut stack, &mut model, &log);
        }
        let ops: Vec<_> = ops.iter().map(|(name, _)| name).collect();
        drop(stack.take_focus(Direction::none()));
        stack.layout(SIZE);

        let mut focused = Vec::new();
        for entry in &*log.lock() {
            let (sign, layer) = entry.split_at(1);
            let is_focused = focused.iter().any(|name| name == layer);
            assert!(
                sign == "+" || is_focused,
                "{ops:?}: extra {entry} in {log:?}"
            );
            focused.retain(|name| name != layer);
            if sign == "+" {
                focused.push(layer.to_string());
            }
        }
        // A removed layer does not lose the focus.
        focused.retain(|name| model.layers.iter().any(|layer| layer.name == *name));
        focused.sort();
        let mut active = model.active();
        active.sort();
        assert_eq!(focused, active, "{ops:?}: {log:?}");
    }
}

#[test]
fn replacing_a_layer_does_not_focus_the_one_behind() {
    let log = FocusLog::default();
    let mut stack = StackView::new().layer(logged("main", &log));
    stack.layout(SIZE);
    stack.add_layer(logged("first", &log));
    stack.layout(SIZE);
    stack.pop_layer();
    stack.add_layer(logged("second", &log));
    stack.layout(SIZE);
    stack.pop_layer();
    stack.layout(SIZE);
    assert_eq!(
        *log.lock(),
        ["+main", "-main", "+first", "+second", "+main"]
    );
}

#[test]
fn the_focus_follows_the_active_screen() {
    let log = FocusLog::default();
    let mut screens = ScreensView::new();
    screens.add_screen(logged("a", &log).with_name("a"));
    screens.add_screen(logged("b", &log).with_name("b"));
    screens.layout(SIZE);
    assert!(log.lock().is_empty(), "no focus before `take_focus`");

    screens.take_focus(Direction::none()).unwrap();
    screens.set_active_screen(1);
    screens.layout(SIZE);
    screens.set_active_screen(0);
    screens.on_event(Event::Char('x'));
    screens.focus_view(&Selector::Name("b")).unwrap();
    screens.on_event(Event::FocusLost);
    assert_eq!(
        *log.lock(),
        ["+a", "-a", "+b", "-b", "+a", "+b", "-a", "-b"]
    );
}

/// A view with the given name, whose focus callbacks write in the log.
fn tracked(name: &str, log: &FocusLog) -> impl View {
    let push = |entry: String| {
        let log = log.clone();
        move |_: &mut _| {
            let (entry, log) = (entry.clone(), log.clone());
            EventResult::with_cb(move |_| log.lock().push(entry.clone()))
        }
    };
    FocusTracker::new(logged(name, &FocusLog::default()))
        .on_focus(push(format!("+{name}")))
        .on_focus_lost(push(format!("-{name}")))
}

/// Runs a layout and all callbacks, and returns the new entries of the log.
fn update(siv: &mut Cursive, log: &FocusLog) -> Vec<String> {
    siv.layout(SIZE);
    while siv.process_callback() {}
    std::mem::take(&mut *log.lock())
}

#[test]
fn cursive_runs_the_focus_callbacks_of_layers_and_screens() {
    let log = FocusLog::default();
    let mut siv = Cursive::new();
    // A dumped `Cursive` must work like a new one.
    siv.dump();

    siv.add_layer(tracked("main", &log));
    assert_eq!(update(&mut siv, &log), ["+main"]);
    assert!(update(&mut siv, &log).is_empty());

    siv.add_layer(tracked("dialog", &log));
    assert_eq!(update(&mut siv, &log), ["-main", "+dialog"]);
    siv.pop_layer();
    assert_eq!(update(&mut siv, &log), ["+main"]);

    let first = siv.active_screen();
    siv.add_active_screen();
    assert_eq!(update(&mut siv, &log), ["-main"]);
    siv.add_layer(tracked("other", &log));
    assert_eq!(update(&mut siv, &log), ["+other"]);
    siv.set_screen(first);
    assert_eq!(update(&mut siv, &log), ["-other", "+main"]);
}

#[test]
fn focus_callbacks_of_the_layout_run_before_the_next_event() {
    let log = FocusLog::default();
    let mut siv = Cursive::new();
    siv.add_layer(
        LinearLayout::vertical()
            .child(tracked("a", &log))
            .child(tracked("b", &log)),
    );
    siv.layout(SIZE);
    siv.on_event(Event::Key(Key::Down));
    assert_eq!(update(&mut siv, &log), ["+a", "+b", "-a"]);
}

#[test]
fn a_focus_change_without_callback_requests_a_frame() {
    let mut siv = Cursive::new();
    siv.add_layer(logged("main", &FocusLog::default()));
    siv.layout(SIZE);
    assert!(siv.process_callback());
    siv.layout(SIZE);
    assert!(!siv.process_callback());
}

#[test]
fn a_layer_that_refused_the_focus_before_the_first_layout_gets_it() {
    let log = FocusLog::default();
    let scrolling = Canvas::new(false)
        .with_layout(|is_ready, _| *is_ready = true)
        .with_take_focus(|is_ready, _| is_ready.then(EventResult::consumed).ok_or(CannotFocus));
    let tracker = log.clone();
    let view = FocusTracker::new(scrolling).on_focus(move |_| {
        tracker.lock().push("+a".to_string());
        EventResult::consumed()
    });
    let mut stack = StackView::new().layer(view.with_name("a"));
    stack.focus_view(&Selector::Name("a")).unwrap();
    assert!(log.lock().is_empty());
    stack.layout(SIZE);
    assert_eq!(*log.lock(), ["+a"]);
}

#[test]
fn a_stack_asks_its_layer_for_each_take_focus() {
    let accepts = Arc::new(Mutex::new(true));
    let layer_accepts = accepts.clone();
    let layer = Canvas::new(()).with_take_focus(move |_, _| {
        let accepts = *layer_accepts.lock();
        accepts.then(EventResult::consumed).ok_or(CannotFocus)
    });
    let mut stack = StackView::new().layer(layer);
    stack.layout(SIZE);
    assert!(stack.take_focus(Direction::none()).is_ok());
    *accepts.lock() = false;
    assert!(stack.take_focus(Direction::none()).is_err());
}

#[test]
fn a_new_layer_takes_the_focus_once() {
    let log = FocusLog::default();
    let mut siv = Cursive::new();
    siv.add_layer(tracked("main", &log));
    // The layer uses a key before its first layout.
    siv.on_event(Event::Char('x'));
    assert_eq!(update(&mut siv, &log), ["+main"]);

    let first = siv.active_screen();
    siv.add_active_screen();
    assert_eq!(update(&mut siv, &log), ["-main"]);
    siv.set_screen(first);
    siv.on_event(Event::Char('x'));
    assert_eq!(update(&mut siv, &log), ["+main"]);

    siv.add_active_screen();
    assert_eq!(update(&mut siv, &log), ["-main"]);
    siv.set_screen(first);
    siv.add_layer(tracked("dialog", &log));
    assert_eq!(update(&mut siv, &log), ["+dialog"]);
    assert!(update(&mut siv, &log).is_empty());
}

#[test]
fn an_empty_stack_refuses_the_focus() {
    let mut stack = StackView::new().layer(logged("a", &FocusLog::default()));
    stack.layout(SIZE);
    stack.pop_layer();
    assert!(stack.take_focus(Direction::none()).is_err());
}

#[test]
fn a_focus_callback_that_quits_stops_the_event() {
    let mut siv = Cursive::new();
    let view = FocusTracker::new(logged("a", &FocusLog::default()))
        .on_focus(|_| EventResult::with_cb(Cursive::quit));
    siv.add_layer(view);
    siv.add_global_callback('q', |_| panic!("the event was handled after `quit`"));
    siv.layout(SIZE);
    siv.on_event(Event::Char('q'));
    assert!(!siv.is_running());
}

#[test]
fn a_covered_layer_keeps_its_inner_focus() {
    type Layer = fn(LinearLayout) -> Box<dyn View>;
    let layers: [Layer; 3] = [
        |content| Box::new(content),
        |content| Box::new(Dialog::around(content).button("Ok", |_| ())),
        |content| Box::new(ScrollView::new(content)),
    ];
    for (i, layer) in layers.into_iter().enumerate() {
        let log = FocusLog::default();
        let mut siv = Cursive::new();
        siv.add_layer(layer(
            LinearLayout::vertical()
                .child(tracked("a", &log))
                .child(tracked("b", &log)),
        ));
        update(&mut siv, &log);
        siv.on_event(Event::Key(Key::Down));
        assert_eq!(update(&mut siv, &log), ["+b", "-a"], "layer {i}");

        siv.add_layer(Dialog::info("covers the layer"));
        assert_eq!(update(&mut siv, &log), ["-b"], "layer {i}");
        siv.pop_layer();
        assert_eq!(update(&mut siv, &log), ["+b"], "layer {i}");
    }
}
