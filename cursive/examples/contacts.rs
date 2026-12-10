use cursive::traits::*;
use cursive::utils::shared::Shared;
use cursive::view::ScrollAnchor;
use cursive::views::{Dialog, EditView, LinearLayout, SelectView, TextView};
use std::sync::Arc;
use std::time::Duration;

// This example shows a directory of 20000 contacts: a search box filters them, a button changes
// their order, and Enter shows the selected one. A thread adds a contact every few seconds.
//
// The list follows a value computed from the contacts, the search and the order. Each contact
// has an id: whatever the list does (filtering, sorting, contacts added above), the selected
// contact stays selected.
//
// Contacts are shared (`Arc<Contact>`): searching, sorting and rebuilding the list copy pointers
// rather than names.

const CONTACTS: u32 = 20_000;
const FIRST_NAMES: [&str; 8] = [
    "Ada", "Alan", "Barbara", "Edsger", "Grace", "Ken", "Margaret", "Niklaus",
];
const LAST_NAMES: [&str; 5] = ["Hopper", "Knuth", "Liskov", "Ritchie", "Wirth"];
const CITIES: [&str; 4] = ["Lyon", "Osaka", "Quito", "Tromsø"];

struct Contact {
    id: u32,
    name: String,
    city: &'static str,
}

fn contact(id: u32) -> Arc<Contact> {
    let i = id as usize;
    Arc::new(Contact {
        id,
        name: format!(
            "{} {} {id}",
            FIRST_NAMES[i % FIRST_NAMES.len()],
            LAST_NAMES[i / FIRST_NAMES.len() % LAST_NAMES.len()]
        ),
        city: CITIES[i % CITIES.len()],
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Order {
    ByName,
    ById,
}

// The contacts whose name contains `query`.
fn search(contacts: &[Arc<Contact>], query: &str) -> Vec<Arc<Contact>> {
    let query = query.to_lowercase();
    contacts
        .iter()
        .filter(|c| c.name.to_lowercase().contains(&query))
        .cloned()
        .collect()
}

fn sorted(contacts: &[Arc<Contact>], order: Order) -> Vec<Arc<Contact>> {
    let mut sorted = contacts.to_vec();
    match order {
        Order::ByName => sorted.sort_by(|a, b| a.name.cmp(&b.name)),
        Order::ById => sorted.sort_by_key(|c| c.id),
    }
    sorted
}

fn main() {
    let mut siv = cursive::default();

    let contacts = Shared::new((0..CONTACTS).map(contact).collect::<Vec<_>>());
    let query = Shared::new(String::new());
    let order = Shared::new(Order::ByName);

    // Computed when the screen refreshes, and only if the contacts, the query or the order
    // changed: changing the order doesn't search again.
    let found = contacts
        .map2(&query, |contacts, query| search(contacts, query))
        .map2(&order, |found, order| sorted(found, *order));
    let count = found.map(|found| format!("{} contacts", found.len()));

    let list = SelectView::new()
        .items_source(&found, |c| c.id, |c| c.name.clone())
        .on_submit(|siv, c: &Arc<Contact>| {
            siv.add_layer(Dialog::info(format!(
                "{}\n\nId: {}\nCity: {}",
                c.name, c.id, c.city
            )))
        })
        .scrollable()
        // The selected contact stays on its row when the list changes.
        .scroll_anchor(ScrollAnchor::ImportantArea)
        .fixed_size((30, 15));

    siv.add_layer(
        Dialog::around(
            LinearLayout::vertical()
                .child(EditView::new().on_edit(move |_, text, _| query.set(text.to_owned())))
                .child(TextView::live(count))
                .child(list),
        )
        .title("Contacts")
        .button("Change order", move |_| {
            order.update(|o| {
                *o = match o {
                    Order::ByName => Order::ById,
                    Order::ById => Order::ByName,
                }
            })
        })
        .button("Quit", |s| s.quit()),
    );

    // A sync adding contacts: the list follows, and keeps the selection.
    std::thread::spawn(move || {
        for id in CONTACTS..u32::MAX {
            std::thread::sleep(Duration::from_secs(3));
            contacts.update(|c| c.push(contact(id)));
        }
    });

    siv.run();
}
