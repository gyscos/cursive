use cursive::direction::Orientation;
use cursive::traits::*;
use cursive::utils::shared::Shared;
use cursive::view::SizeConstraint;
use cursive::views::{
    Checkbox, Dialog, DummyView, EditView, LinearLayout, ListView, RadioGroup, SelectView,
    SliderView, TextView,
};

// This example shows a form kept in a single `Shared` value.
//
// Each input shares one field of the form, through a lens: typing, checking or selecting changes
// the form, and the "Reset" button changes the form, which every input shows. The summary and
// the "Submit" button follow values computed from the form, and an observer opens a dialog when
// the plan changes to "Team".

const MIN_AGE: usize = 13;
const MAX_AGE: usize = 99;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Plan {
    Free,
    Pro,
    Team,
}

#[derive(Clone, Debug, PartialEq)]
struct Signup {
    name: String,
    age: usize,
    country: String,
    plan: Plan,
    newsletter: bool,
    accepted_terms: bool,
}

impl Default for Signup {
    fn default() -> Self {
        Signup {
            name: String::new(),
            age: 30,
            country: String::from("France"),
            plan: Plan::Free,
            newsletter: false,
            accepted_terms: false,
        }
    }
}

impl Signup {
    // What is missing before the form can be submitted.
    fn missing(&self) -> Option<&'static str> {
        if self.name.trim().is_empty() {
            Some("a name")
        } else if !self.accepted_terms {
            Some("accepting the terms")
        } else {
            None
        }
    }

    fn summary(&self) -> String {
        let name = match self.name.trim() {
            "" => "Someone",
            name => name,
        };
        format!(
            "{}, {} years old, from {}, on the {:?} plan{}.",
            name,
            self.age,
            self.country,
            self.plan,
            if self.newsletter {
                ", with the newsletter"
            } else {
                ""
            }
        )
    }
}

fn main() {
    let mut siv = cursive::default();

    let signup = Shared::new(Signup::default());

    let plan = signup.lens(|s| s.plan, |s, plan| s.plan = plan);
    let mut plans = RadioGroup::new().shared_selection(&plan);

    let form = ListView::new()
        .child(
            "Name",
            EditView::new()
                .shared_content(signup.lens(|s| s.name.clone(), |s, name| s.name = name))
                .fixed_width(20),
        )
        .child(
            "Age",
            LinearLayout::horizontal()
                .child(
                    SliderView::with_range(Orientation::Horizontal, MIN_AGE..MAX_AGE + 1)
                        .length(SizeConstraint::Fixed(20))
                        .shared_value(signup.lens(|s| s.age, |s, age| s.age = age)),
                )
                .child(TextView::live(signup.map(|s| format!(" {}", s.age)))),
        )
        .child(
            "Country",
            SelectView::new()
                .with_all_str(["France", "Germany", "Japan", "Brazil"])
                .popup()
                .shared_selection(signup.lens(|s| s.country.clone(), |s, c| s.country = c)),
        )
        .child(
            "Plan",
            LinearLayout::vertical()
                .child(plans.button(Plan::Free, "Free"))
                .child(plans.button(Plan::Pro, "Pro"))
                .child(plans.button(Plan::Team, "Team")),
        )
        .child(
            "Newsletter",
            Checkbox::new()
                .shared_checked(signup.lens(|s| s.newsletter, |s, on| s.newsletter = on)),
        )
        .child(
            "I accept the terms",
            Checkbox::new()
                .shared_checked(signup.lens(|s| s.accepted_terms, |s, on| s.accepted_terms = on)),
        );

    // `None` when the form can be submitted.
    let missing = signup.map(Signup::missing);

    siv.add_layer(
        Dialog::around(
            LinearLayout::vertical()
                .child(form)
                .child(DummyView)
                .child(TextView::live(signup.map(Signup::summary)))
                .child(TextView::live(missing.map(|missing| match missing {
                    Some(missing) => format!("Missing: {missing}"),
                    None => String::from("Ready."),
                })))
                .fixed_width(50),
        )
        .button("Submit", {
            let signup = signup.clone();
            move |s| {
                s.add_layer(Dialog::info(format!("Welcome, {}", signup.get().summary())));
            }
        })
        .button("Reset", {
            let signup = signup.clone();
            move |_| signup.set(Signup::default())
        })
        .button("Quit", |s| s.quit())
        // The first button, "Submit", is only enabled when the form is complete.
        .bound(&missing, |dialog, missing| {
            if let Some(submit) = dialog.buttons_mut().next() {
                submit.set_enabled(missing.is_none());
            }
        }),
    );

    // Not something a view shows: a side effect of the change, on the UI thread.
    //
    // `plan` is part of the form, so it gets a new version whenever any field changes: compare
    // with the previous plan to only react to a change of plan.
    let mut previous = signup.get().plan;
    siv.observe(&plan, move |s, plan| {
        if *plan == Plan::Team && previous != Plan::Team {
            s.add_layer(Dialog::info("A team plan comes with 5 seats."));
        }
        previous = *plan;
    });

    siv.run();
}
