use cursive::traits::{Resizable, Scrollable};
use cursive::utils::markup::markdown;
use cursive::views::{Dialog, TextView};

const CONTENT: &str = "# Markdown

Cursive can render *Markdown* text in a `TextView`, with **bold** and
*italic* text.

## Lists

* Bullet lists
* Numbered lists:
  1. one
  2. two

## Quotes and code

> Quotes are shown
> in italics.

```
fn main() {
    println!(\"Code blocks keep their lines.\");
}
```

Links show their URL: [cursive](https://github.com/gyscos/cursive).
";

fn main() {
    let styled = markdown::parse(CONTENT);

    let mut siv = cursive::default();
    siv.add_layer(
        Dialog::around(TextView::new(styled).scrollable())
            .button("Quit", |s| s.quit())
            .max_width(60),
    );
    siv.run();
}
