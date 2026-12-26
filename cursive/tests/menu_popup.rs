use cursive::backends::puppet::Backend;
use cursive::event::{Event, Key};
use cursive::menu::{Item, Tree};
use cursive::views::TextView;
use cursive::{Cursive, Vec2};

#[test]
fn right_skips_a_disabled_subtree_and_opens_an_enabled_one() {
    let backend = Backend::init(Some(Vec2::new(50, 6)));
    let screens = backend.stream();
    let input = backend.input();
    let mut siv = Cursive::new().into_runner(backend);
    let disabled =
        Item::subtree("Unavailable", Tree::new().leaf("Wrong action", |_| ())).disabled();
    siv.menubar()
        .add_subtree("File", Tree::new().item(disabled.clone()))
        .add_subtree(
            "Edit",
            Tree::new()
                .item(disabled.clone())
                .item(disabled.clone())
                .item(disabled)
                .delimiter()
                .subtree(
                    "Paste",
                    Tree::new().leaf("Plain text", |s| {
                        s.add_layer(TextView::new("Pasted"));
                    }),
                ),
        );
    siv.select_menubar();

    // File has no enabled items, so Right should switch menus, not open Unavailable.
    for key in [Key::Down, Key::Right] {
        input.send(Some(Event::Key(key))).unwrap();
        siv.step();
    }
    let screen = screens.try_iter().last().unwrap();
    assert_eq!(screen.find_occurences("Paste").len(), 1);

    // The first enabled item in Edit should be visible and ready to open.
    for key in [Key::Right, Key::Enter] {
        input.send(Some(Event::Key(key))).unwrap();
        siv.step();
    }
    let screen = screens.try_iter().last().unwrap();
    assert_eq!(screen.find_occurences("Pasted").len(), 1);
}
