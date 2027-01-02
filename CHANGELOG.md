# Changelog

## Unreleased

- Fix a leftover character or an unpainted cell next to a view that covers only the left half of a wide
  character, such as a dialog over Japanese text.
- Fix an empty row in a `TextArea` after a word, or a part of it, that takes the entire width. Up could
  not move past this row.
- Fix the `TextArea` cursor: Up, Down, Page Up, Page Down and clicks could select the wrong row of a
  wrapped line.
- `ListView` measures its rows with the width that remains after the labels. Rows with wrapped text
  were too short.
- The popup of a `SelectView` shows the styles of its labels, instead of their source text.
- `LinearLayout`, `ListView` and `TextArea` log their layout, drawing and editing details at the `trace`
  level instead of `debug`.
- Fix mouse clicks in a `SelectView` that is taller than its list and has a center or bottom alignment.
  They selected the wrong row. A `ScrollView` also keeps the selected row of such a list visible.
- `Button::set_label` accepts styled text, like `Button::new` and `set_label_raw`.
- Skip disabled `EnableableView` children when moving keyboard focus.
- Fix `StyledString::simplify` panicking on generated Markdown text such as headings.

- `SliderView` no longer has to be drawn one cell per step: `SliderView::length` takes a
  `SizeConstraint` (`Fixed(n)`, `Full`...), and spreads the steps evenly over the cells. With more
  steps than cells, the arrow keys still move one step at a time and a click picks the closest
  value. Also `length` in the slider blueprint.
- Add `SliderView::with_range` for values in a range such as `3..11`, with `set_range` and
  `get_range`, and `min_value` in the slider blueprint.
- Blueprint constructors can use fields in all expressions, such as `min_value..max_value` or `width + 2`.
- Errors from `builder::Context` show where the problem is, such as
  `LinearLayout > children[1] > Button > label: missing value`. `builder::Error` and
  `builder::ConfigError` implement `Display` and `std::error::Error`.
- Breaking change: these mistakes in the config of a view are now errors. They were silently ignored.
  - Unknown keys in a view, a wrapper, or an item of a list, tab, stack or heatmap view.
  - An object with more than one view, wrapper or dialog button.
  - A `with` that is not a list.
  - A variable that does not exist, in a text. Write `$$` for a text that starts with `$`.
  - Any other value for a view or a wrapper that needs an object, such as `Checkbox: true`.
  - Unknown keys in a theme, and a color that cannot be read in its palette.
  - Unknown keys in `$EditView.with_content`. It no longer panics when its `EditView` does not exist.
- Fix panics for gradients without colors, and for gradient points without a color, in a config.
- A text in a config can use a variable that holds a number, a boolean or a `char`.
- Add `Context::resolve_field`, `Context::resolve_field_or` and `builder::check_keys`, to get the same
  errors in manual blueprints.
- `#[blueprint]` can define wrappers for the `with` list of a config: `#[blueprint(with = "name")]` on
  the field for the wrapped view, or `#[blueprint(with = "name", Wrapper::new)]` for only a wrapper.
- An optional field of a blueprint can be an argument of the constructor, for all types.
- Add `#[derive(Resolvable)]`, for a struct that is a field of a blueprint, such as the items of a list.
- The docs have a page for each view, wrapper and function that a config can use, in the module
  `blueprints`. Use `document_blueprints!` to add the same module to another crate.
- `SelectView` accepts `on_submit` in a config. Store the callback with `SelectView::on_submit_cb`.
- `title` is optional in the config of a `Dialog`, and can be a variable with a `StyledString`.
- `padding` accepts only some sides in a config, such as `{left: 1}`. The other sides are 0, and an
  unknown side is now an error.
- `#[blueprint(on_err = "message")]` on a field allows a setter that returns a `Result`.
- Breaking change: the arguments of a template use the variables of the config that uses the template.
  A config in an argument, such as `{$concat: [$title]}`, used the other arguments of the template. If
  it used its own name, it was an infinite loop. A config from `Context::store_config` also cannot use the arguments of a template.
- The wrappers `circular_focus` and `scroll` accept a variable, such as the parameter of a template.
  The key `tab` of `circular_focus` is optional.
- `#[blueprint]` works on enums outside of `cursive_core`, and on fields with names such as `r#type`.
  Fix `config = false`, also together with `default`.
- `#[blueprint]` works in a library that only has `cursive` as a dev-dependency. If a library uses
  `cursive`, and `cursive_core` as a dev-dependency or an optional dependency, `cursive_core` must now
  be a normal dependency.
- `fn_blueprint!` does not need `serde_json` in the crate that uses it.
- `wrap_impl!` supports enums, with a `match` that gives the inner view of each variant.
- `GradientView::local`, `GradientView::global` and `SelectView::with_inactive_highlight` are now
  `#[must_use]`.
- `inner_getters!` supports tuple structs, like `wrap_impl!`.
- Callbacks from `immut1!`, `immut2!` and `immut3!` run again after a panic in the callback.
- `#[callback_helpers]` works on functions with `impl Fn()` callbacks, and with `mut` arguments.
- The errors of `#[blueprint]` and `#[callback_helpers]` say what is wrong, and point at the field or
  the argument instead of the whole attribute.
- `Dialog` can put its buttons in a column to the right of the content, with
  `Dialog::button_orientation(Orientation::Vertical)` (also `button_orientation` in blueprints).
  Add `set_button_orientation` and `get_button_orientation`, and `v_align` and `get_v_align` to
  align that column.
- Improve Markdown rendering: headings are bold, quotes are italic with `> ` on each line, lists
  show their bullets and numbers, and links show their URL after their text. Blocks are separated by
  a blank line, the output no longer starts or ends with blank lines, and lines in a paragraph are
  joined like in Markdown. Fix a panic on some indented HTML and code blocks. Add a `markdown`
  example.
- Add the `cursup!` macro, to create a `StyledString` with styles and values, such as
  `cursup!("/bold{{name}}: /red{{errors} errors}")`. It checks the markup at compile time, and never
  parses the values as markup.
- Colors accept `light_red` and `dark_red`, so cursup markup can use light colors.
- Add `IndexedCow::try_from_str`.
- Fix Esc not closing an empty `MenuPopup`, such as the popup of an empty menubar subtree.
- `MenuPopup` skips disabled items and delimiters when opening and navigating. Right no longer
  opens a disabled submenu.
- Termion backend: support the arrow keys with Shift, Alt or Ctrl, Ctrl+Home, Ctrl+End and F12. They
  were reported as unknown events.
- Mouse wheel events no longer move focus. The view under the cursor receives the
  wheel, and a parent `ScrollView` scrolls when that view does not use it. This
  stops form controls such as `Checkbox` and `EditView` from taking focus and
  swallowing the scroll. A wheel over the menubar row no longer selects the menubar,
  and a wheel over an empty part of a layout no longer reaches its focused child.
- Add `view::ViewName`, a name that knows the type of its view. `with_name`, `call_on_name`,
  `call_on_all_named` and `find_name` accept it, and still accept strings. Two kinds of names now need
  `.as_str()` or `&*name` in the last three functions: a reference to a type that is not
  `AsRef<str>`, such as `&LazyLock<String>`, and a conversion that needs the type, such as
  `name.as_ref()`.
- Add `MouseEvent::is_wheel`.
- Add `TextArea::set_style` and `TextArea::style` to customize the text style.
- Support tuple structs in `wrap_impl!`.
- `Cursive::cb_sink` now returns a `CbSink` instead of a reference to one.
- Fix `ProgressBar` to inherit the background color instead of hard-coding it.
- Fix the style `italic` in cursup markup, configs and themes: it was read as a hexadecimal color. A
  hexadecimal color with other characters, such as `#12345z`, is now an error.
- Fix a panic when parsing some non-ASCII strings as a color, for example in a theme.
- Replace the generic `From<S>` impl for `BorderStyle` with `FromStr`.
- Bump MSRV requirements: all crates need Rust 1.88. The latest versions of `parking_lot` and `enum-map`
  need Rust 1.95, so older versions of them are also accepted.
- Fix keys moving the focus twice when `View::take_focus` returns `Ok(EventResult::Ignored)`. When
  such a view takes the focus from a key that `CircularFocus` wraps, such as Tab in a layer, that
  key no longer reaches the parent view or the global callbacks.
- Fix `LinearLayout` not sending `Event::FocusLost` to the previous child when the focus wraps
  around, such as with Tab on the last view of a layer.
- `LinearLayout` only sends `Event::FocusLost` to a child that took the focus. A child that replaces
  the focused one now takes the focus during the next layout, so callbacks such as
  `FocusTracker::on_focus` run for it. The callbacks that it returns run with the next event that the
  layout uses.
- `FixedLayout`, `ListView`, `ScrollView` and `Dialog` only send `Event::FocusLost` to a child that took the focus. In
  `FixedLayout` and `Dialog`, a child that replaces the focused one also takes the focus during the
  next layout.
- Focusing a view by its name, for example with `Cursive::focus_name`, now calls its `take_focus`, so
  `FocusTracker::on_focus` runs. It also runs when a view inside of the tracker is focused this way.
- `EnableableView` and `HideableView` forward `Event::FocusLost` while disabled or hidden.
- The callbacks of the first `take_focus` of a layer now run. They were dropped.
- `Dialog::set_focus` gives the focus to the content when it moves there from a button.
- `ListView` sends `Event::FocusLost` to the rows that PageUp and PageDown pass over. Home and End no
  longer give the focus to the rows between. An event such as `Event::Refresh` no longer gives the
  focus to a row when the list does not have it.
- `Dialog::remove_button` keeps the same button focused. Fix a panic when the focused button was the
  last one and was removed.
- Fix `LinearLayout::insert_child` and `swap_children` moving the focus to another view, when a child
  is inserted before the focused one or when the focused one is swapped.
- `Cursive::focus` and `Cursive::focus_name` return the callbacks of the focus change, such as the
  `FocusLost` callback of the previous view. `StackView` used to drop them.
- Fix `Dialog::important_area` to point at the focused button, so scroll views can reach it.
- Add `FromStr` and `Display` for `Key` and `Event` (`"ctrl+c"`, `"alt+shift+up"`, `"F5"`...), with a
  new `ParseEventError`. Mouse and unknown events do not round-trip.
- `Key`, `Event` and `EventTrigger` (from one event string or an array of them) can be resolved in
  blueprints.
- `Printer::on_window` no longer panics when the output window does not fit the backend buffer: the
  closure now gets the part that fits, which can be empty. This fixes a panic in off-screen
  `GradientView`s.
- Fix text losing its style when it changes between bold and dim in the crossterm and termion
  backends.
- The `ansi` parser now uses `vte` instead of `ansi-parser`. Graphics sequences with more than 5
  parameters (like `ESC[48;5;22;38;5;231m`) and colon sub-parameters (like `ESC[4:3m`) are
  applied, and other, invalid or cancelled escape sequences (like `ESC[0K`) are no longer shown as
  text.
- Fix the `ansi` parser applying effects relative to the surrounding style: SGR `1` in a bold
  view turned bold off, and SGR `22` in one kept it on. Effects are now absolute, as in a
  terminal, and bold and dim can be on at the same time. SGR `0` still returns to the style of the
  view.
- The `ansi` parser returns to the colors of the view after SGR `39` and `49` (default colors). It
  used the default colors of the terminal, which look wrong in a view with another background.
- Fix a panic in a `TextArea` that is too narrow for a wide character, when the cursor is on this
  character.
- `Cursive::find_name` and `Finder::find_name` return `None` instead of hanging when a `ViewRef` to
  the same view is still alive, and `NamedView::get_mut` panics in that case, as documented.
- Fix the arrow keys in `FixedLayout` moving the focus in the opposite direction, and Shift+Tab not
  moving it to the previous child. Entering a `FixedLayout` from the right or from the bottom now
  focuses the closest child.
- Add `NamedView::try_get_mut`, which returns `None` when a `ViewRef` to the view is still alive.

### Breaking changes

- `SliderView::set_value` and `set_max_value` keep the value in the range, and a slider given less
  room than it asked for spreads its steps over the cells it got instead of being cut off.
- `SliderView::important_area` is now the handle: a scroll view around a slider follows the handle.
- `SliderView` only calls `on_change` on clicks and drags that change the value.
- `MouseEvent::grabs_focus` is now false for wheel events: containers that use it to focus the
  child under the pointer no longer do so on a wheel.
- `reexports::ansi_parser` was removed, since the `ansi` feature no longer uses `ansi-parser`.
- `Theme` has a new public field `glyphs`: struct literals need to set it.
- `ColorType`, `StyleType` and `BorderStyle` have new variants (`Custom`, `Custom` and `Rounded`):
  exhaustive matches on them need a new arm.
- `Palette::set_color` and `Palette::custom` treat dots in a name as namespace separators:
  `set_color("a.b", ..)` now stores `b` in the namespace `a`.
- TOML themes: a dot in a key is a namespace separator at any depth (also in quoted keys inside
  a table), and an empty table no longer creates a namespace.
- `ProgressBar` centers its label by display width instead of bytes: labels with non-ASCII
  characters move.
- `buffer::Window::viewport` returns an `Option<Rect>`, `None` when the window is empty.
- `Printer` holds its `PrintBuffer` in a `RefCell` instead of an `RwLock`: `Printer::new` takes a
  `&RefCell<PrintBuffer>`, and `Printer` is no longer `Send`. Re-entrant printing now panics
  instead of deadlocking.
- `StackView` and `ScreensView` move the focus when the top layer or the active screen changes. The
  previous one receives `Event::FocusLost`, and the new one `take_focus`. For example, opening a
  dialog or a menu runs the `FocusTracker::on_focus_lost` callback of the view behind it, and closing
  it runs `on_focus` again. A layer keeps the focus while it can receive keys, such as behind a
  `Modeless` layer. The focus moves during the next layout, and `Cursive` runs the callbacks after
  the draw. If `focus_name` finds a view in a layer that does not have the focus, the next layout
  gives the focus to this layer again, so `on_focus` can run twice. A covered layer that calls
  `Cursive::pop_layer` on `Event::FocusLost` removes the layer above it. This includes
  `Dialog::dismiss_on(Event::FocusLost)`, and `OnEventView` with
  `EventTrigger::any()`.

### Theming

- Add `GlyphSet` and `Theme::glyphs` (`glyphs = "unicode"` in TOML and blueprints) to switch the
  decorations of the standard form widgets (checkmarks, button brackets, fillers, slider and
  scrollbar tracks...) between ASCII (the default) and Unicode glyphs. Both sets have the same
  widths, so layouts do not change.
- Add custom colors and styles: `ColorKey` and `StyleKey` are named palette entries with a
  fallback, usable wherever a color or a style is expected (`ColorType::Custom`,
  `StyleType::Custom`). A key named like a standard palette entry reads that entry.
- Custom styles nest in namespaces like custom colors (`Palette::set_style`,
  `Palette::custom_style`, `StyleNode`), in code, in TOML (`[styles.a.b]`) and in blueprints.
  `Palette::merge` now carries styles too.
- TOML styles can use custom colors with `front = { custom = "name" }`.
- Add `ThemeOverlay`, a view wrapper that changes the theme inherited by its content and follows
  later changes of that parent theme. Its blueprint (`theme_overlay`) can take colors from the
  parent theme with `{parent: name}`.
- Add `BorderStyle::Rounded`.
- Add the `border` and `border_focused` palette colors (`style::BORDER`, `style::BORDER_FOCUSED`)
  for boxes, dialogs and popup frames. Without them, borders look as before.
- Add `Panel::title_delimiters` and `Dialog::title_delimiters` to draw a title without `┤` and `├`.
- `Theme` implements `PartialEq`; `gradient::Linear` implements `Clone`, `Debug` and `PartialEq`.
- Add `From<Rgb>` for `ColorType` and `ColorStyle`, and `Color::to_rgb`.

### New views

- Add `TabView`: tabs with a bar on any side, keyboard and mouse switching, live titles
  (`tab_live`) and a title formatter (`title_format`). `TabView::detached_bar` returns a `TabBar`
  to place the titles elsewhere in the layout.
- Add `Row`: a label (text or any view) and a value on one line.
- Add data views reading shared `Series`: `Chart` (line and area plots), `Sparkline`, `Heatmap`
  and `Gauge`, with `ValueRange` to pick the range of values shown, and `style::chart::Fill` to
  color them with a color, a gradient or thresholds. Their default colors are the `chart.axis`
  and `chart.series.N` palette entries.
- Add `TextView::live` and `TextView::set_source`: the content comes from a closure, evaluated
  once per refresh. Layouts are only invalidated when the text changes. Setting the content by
  hand removes the closure.
- `ProgressBar`: add `BarStyle` (solid, line, block; shared with `Gauge`), `LabelPosition`, a
  track color and a `Fill`. The default look is unchanged.
- Add blueprints for the new views and types.

### Drawing

- `Printer`: add `print_hbar`, `print_vbar` and their `_with` and `_filled` variants (bars with a
  precision of an eighth of a cell), `print_aligned`, `print_styled_aligned`, `print_filled` and
  `resolve_color`.
- Add `utils::DotGrid` to draw with braille dots or half-blocks, and `utils::format_compact` for
  short numbers (`1.5k`).

### Other

- `Dialog::dismiss_on` closes the dialog on the given event (for example Esc).
- Add `Cursive::play_events` to replay a scripted sequence of events, for demos and tests.
- `ListView`: keep the focus consistent when rows are removed or replaced (including through
  `row_mut`), call `on_select` once when the focus is repaired, and keep forwarding mouse events
  when no row can take the focus.
- `Menubar`: keep the selection on the same item when items are inserted or removed, and skip
  disabled items. A menubar that was never activated starts on its leftmost enabled item.
- Fix `ProgressBar` panicking on an empty range (`min == max`).
- Add a `showcase` example.

## cursive-core 0.4.7

- Implement `Debug` for `EventResult` and `EventTrigger`.
- Add `ListView::try_remove` and some other missing functions.
- Fix markdown newlines around headind and code blcoks.
- Correctly implement missing `EditView::required_size`.
- Fix scrollview layout when scrollbars are hidden.
- Allow call expressions with multiple args in builder `#[blueprint]`.

## Next (cursive 0.22.0)

### Breaking Changes

- Update crossterm to 0.29

### Bugfixes

- Fix a bug where using black on black color would not properly apply to the
  start of the screen.

## cursive-core 0.4.6

- Remove serde_yaml dependency (moved to dev-dependency)

## cursive-core 0.4.5

- Implement Resolvable for more types in the style module

## cursive-core 0.4.4

- Implement more standalone blueprints
- Panel and PaddedView blueprints now use `view` instead of `child`
- Implement Debug for `builder::Context`

## cursive-core 0.4.3

- Implement `Resolvable` for more types.
- Relax `Sync` bound on FnMut and FnOnce callbacks.

## cursive-core 0.4.2

- Raise `enumset` version in dependency to make sure `EnumSet::empty()` is const fn.

## cursive-core 0.4.1

- Add missing `Sync` bound on `View`
- Doc fixes

## cursive 0.21

### Breaking Changes

- Defaults to crossterm backend (instead of ncurses)
- Updates termion to 4.0
- Updates crossterm to 0.28.1
- Updates cursive-core to 0.4.0
- Updates ncurses to 6.0.1

### Improvements

- Removed unused (and unmaintainted) `term_size` dependency.
- Added a `status_bar` example.

### Bugfixes

- Crossterm backend: properly reset the color when de-initializing.

## cursive-core 0.4.0

### Breaking Changes

- The `View` now requires `Send + Sync`, to allow accessing or moving views between threads.
  This prevents using `Rc`/`RefCell`, and may require using `Arc`/`Mutex` instead.
  This should eventually open the way for more multi-threaded processing of the view tree.
- `theme::Style::effects` is now a map from `Effect` to `EffectStatus`.
- The `Backend` trait was changed:
    - `print_at` was split into `move_to` and `print`.
    - `print_at_rep` was removed.
- Some dependencies were updated:
    - toml was bumped from 0.5 to 0.8

### API updates

- The new experimental `builder` module (enabled via the `builder` feature) enables config-based view instanciation.
  View trees can be described in config files (yaml/json/...), and resolved, using parameters for interpolation.
- Added the `EditableText` family of palette styles.
- Added `Cursive::clear_all_global_callbacks()`.
- Improved `CursiveLogger`
- Added `Event::char(&self) -> Option<char>`
- Some functions are now callable in const context.
- Most of `cursive::theme` has moved to a new `cursive::style` module, with a re-export from `cursive::theme` for backward compatibility.
- Added `cursive::style::{Rgb, gradient}` for better gradient support.
- Added `GradientView`.
- Added `cursive::utils::markup::cursup` for a simple cursive-focused markup parser.
- Added `cursive::utils::markup::gradient` to decorate text with gradients.
- Made `cursive::theme::Theme::load_toml` public.
- `SelectView` can now use different decorators instead of `< >`.

## Bugfixes

- Fix shift+tab handling on termion.
- Fix possible panics with empty `MenuPopup`.

## Improvements

- The menubar now properly supports styled entries.
- The output to the backend is now buffered and delta-patched, resulting in improved performance for most backends.
- `owning_ref` was replaced with `parking_lot`
- `pulldown_cmark` was updated to 0.10
- `ansi-parser` was updated to 0.9
- Scrollable pages now scroll an entire page on left/right key presses.
- Fixed example links in Readme.md.

## cursive-core 0.3.7

### API updates

- Added "inactive highlight" property to SelectView.
- Added `{Theme, Palette}::{retro, terminal_default}()`.
- Added convenient method to create `Style`, similar to `ColorStyle`.
- Added `{ColorStyle, Style}::view()` with Primary/View colors.
- Added methods to create `RadioButton` using a key `&str`,
  rather than relying on shared `RadioGroup`.
- Many views now support using `StyledString` instead of just plain `String`.
    - Menu entries
    - Buttons
    - Dialog titles and buttons
    - Panel title
    - Radio button labels

### Bugfixes

- Fixed a focus update in `SelectView` that could result in no entry being selected.
- Fixed endless loop in `MenuPopup` (from the menubar for example) when all entries are disabled.

### Other Changes

- `Style::{highlight, highlight_inactive}` now rely on `Effect::Reverse`.
- Most styles have been changed to use `InheritParent` for their background.
    - `Layer` now explicitly uses `PaletteColor::View`.
- `Printer::print_styled` now takes `S: Into<SpannedStr>` rather than a `SpannedStr` directly.
  This lets it directly takes `&StyledString` as input.

## cursive-core 0.3.6

### API updates

- Add `ColorStyle::{map, zip_map}`
- Add `ColorStyle::invert`
- Add `impl From<BaseColor> for ColorType`

### Improvements

- Added more doc and doc tests to `ColorStyle`.
- Add a Minimum Supported Rust Version to Cargo.toml for a better error
  message on old toolchains.

### Bugfixes

- Fix the `immut3!` macro.
- Reset the running state when using non-default runners.
- Fix `ListView` behaviour with delimiters.
- Reset focus field when clearing `LinearLayout`.
- Fix scroll operation using outdated size if the child view was modified.

## cursive 0.20.0

### Breaking Changes

- Updates crossterm to 0.25.0

## cursive-syntect 0.1.0

- First release

## cursive-core 0.3.5

### Bugfixes

- Termion backend: properly revert terminal to blocking when exiting
  application.

### Improvements

- Added an ANSI color code parser
- Added some examples:
    - `advanced_user_data`
    - `ansi`
    - `theme_editor`
- Improved documentation for Printer

## cursive 0.19.0

### Breaking Changes

- Updates crossterm to 0.24.0

## cursive-core 0.3.4

### Improvements

- SelectView now caches its required size for improved performance.

### Bugfixes

- Fix focused state in `FixedLayoutView`.

## cursive-core 0.3.3

### Bugfixes

- Fix layout size inside `ScrollView`.

## cursive 0.18.0

### Breaking Changes

- Updated crossterm to 0.23.0

## cursive-core 0.3.2

### Bugfixes

- Fix focus for `SelectView::insert_item`.
- Fix scroll offset before the first layout call.
- Fix ResizedView to never give a larger size than available.

## cursive-core 0.3.1

### Bugfixes

- Fix title layout for Panel when the space is limited

## cursive-core 0.3.0, cursive 0.17.0

### API updates

- Add getters & other utility methods to Dialog
- Add enabled state to menu items
- Add a `reexports` module with re-exports of crates used in public API
- Add `ThemedView`
- Replace `Rect: From<T: Into<Vec2>>` with `Rect::from_point`
- Add `HideableView::visible`
- Add more control to focus changes, including `Event::FocusLost`
- Add `EventResult::with_cb_once`
- Add `Effect::Dim` (supported on some backends)
- Add `LinearLayout::clear`
- Add `backends::try_default`
- Add `StackView::layer_offset` and deprecate `StackView::offset`
- Add `Cursive::set_window_title` to change the terminal window title

### Breaking Changes

- Dependencies update:
    - Replaced `wasmer_enumset` with `enumset`
    - Replaced `chrono` with `time` for logger
- Removed a bunch of deprecated methods and types:
    - All `_id` methods that were replaced with `_name` equivalent
    - `BoxView`, `ViewBox`, `SizedView`, `Identifiable`, `Boxable`, `IdView`, `Selector::Id`
- Added `set_title` to the `Backend` trait
- Update dependencies:
    - crossterm to 0.22.1
    - pancurses to 0.17.0

### Bugfixes

- Fix an issue with focus for Dialog
- Fix `important_area` for ListView
- Do not shrink panels under the size required for the title
- Include wheel down event on legacy pancurses systems
- Use non-blocking IO on termion backend
- Fix `Align::bot_right`
- Fix delimiter handling in `ListView`
- Fix input handling in crossterm backend
- Fix focus issue with SelectView when in popup mode
- Updated internal dependencies:
    - enum-map to 2.0
    - pulldown-cmark to 0.9

## cursive 0.16.3

### API updates

- Implement `Borrow<Cursive>` for `CursiveRunnable`

## cursive-core 0.2.2, cursive 0.16.2

### API updates

- Add methods to turn a CursiveRunnable into a CursiveRunner.

## cursive 0.16.1

### Bugfixes

- Fix mouse input with crossterm backend.

## cursive-core 0.2.1

### Bugfixes

- Fix colors in menubar.

## cursive-core 0.2.0, cursive 0.16

### Breaking Changes

- Backends are now initialized when starting the event loop rather than when creating Cursive.
    - As a result initialization and runner functions have changed.
- `ColorStyle::color` is no longer an optional. Use `ColorType::InheritParent` if needed.
- Replaced `()` error types with some custom zero-sized types.

### API updates

- Add `ProgressBar::set_{min,max,range,counter,label}` for non-chained API.
- Derive Clone, Copy, Debug, PartialEq, Hash for more types.
- Add backend initializers using other files than /dev/tty for ncurses and termion.
- Add `CursiveRunner` to handle an event loop.
- `XY<T>` now implements `Default` for `T: Default`.
- `Style` now implements `FromIterator<&Style>` to merge multiple styles.
- `XY::stack_{horizontal,vertical}` are now `must_use`.
- `SpannedString` now implements `FromIterator<SpannedString>`.
- `view::ScrollBase` is now deprecated in favor of the `view::scroll` module.
- Add `Finder::call_on_all` and `Cursive::call_on_all_named` to call the same closure of
  several views with the same type and name.
- Add `SpannedString::remove_spans` to remove spans from a StyledString.
- Add `SpannedString::compact` to compact the source to only include span content.
- Add `SpannedString::trim(_{start, end})` to remove the unused prefix, suffix or both of the source.
- Add `SpannedString::spans(_raw)_attr_mut` to give mutable access to the attribute of the spans.
- Add `TextContent::with_content` to give mutable access to the `StyledString` of a `TextView`.
- Add `ColotyType::InheritParent` to carry over the front or back color from the parent.
- Add `Effect::Blink`.
- Add `Margins::zeros()`.
- Add `TextView::set_style`.
- Add `SpannedString`-shrinking methods.

### Improvements

- `ListView` now supports children taller than 1 row.
- Added an `autocomplete` example.
- Added a `stopwatch` example.
- `SpannedString` iterators are now double-ended and exact-sized.

### Bugfixes

- Fix scroll module when inner view size is close to available size.
- Fix text alignment for wrapped lines.
- Fix focus change with ScrollView.
- Fix possible crash with the BearLibTerminal backend.
- Dispatch `call_on_*` methods to all screens.
- Fix potential issue with `setlocale` in ncurses backend on BSD.
- Fix handling of multi-bytes newlines characters.

### Doc

- Improve documentation for themes.

## cursive-core 0.1.1

### API updates

- Add `Dialog::into_content`.
- Add `Callback::from_fn_once` and `once1!` macro to wrap a `FnOnce` in a `FnMut`.
- Add `FixedLayoutView` with manual placement of child views.
- Add `OnLayoutView` to override `View::Layout`
- Add `Cursive::{dump, restore}` to save and load the global state.
- Add `NamedView::{name, set_name}` to retrieve or replace the given name.
- Add `LinearLayout::find_child_with_name`.
- Add `ScrollView::on_scroll` callback.
- Add `once1!` macro to turn a `FnOnce` into `FnMut`.
- Implement `Default` for some wrapper views where the child is `Default`.

### Bugfixes

- More hygienic `wrap_impl!` macro using fully-qualified paths.
- Fixed `LinearLayout` giving children incorrect sizes.
- More accurate "important area" for `ShadowView` and `PaddedView`.
- Fix potential panic when calling `TextArea::set_cursor` before its first layout phase.
- Disabled views no longer accept input if they are still in focus.

## 0.15.0

### Breaking changes

- Split library into a backend-agnostic `cursive-core` and a user-facing `cursive`.
- `Cursive::default` now needs the `cursive::CursiveExt` trait to be in scope.
- Update dependencies:
    - crossterm to 0.17.
    - enumset to 1.0
    - ahash to 0.3
    - pulldown-cmark to 0.7
- Add `PaletteColor::HighlightText`
- `AnyCb` now takes a `&mut dyn View` rather than a `&mut dyn Any`.

### API updates

- Added `cursive::{default,ncurses,pancurses,termion,crossterm,blt,dummy}` functions.
- Add `Cursive::debug_name`
- Add `ScreensView` to move some code away from the `Cursive` root
    - Reworked global callbacks configuration
    - Ctrl-C can be rewired to no longer exit the application
- Add `SelectView::(try_)iter_mut()`
- `Dialog::{test, info}` now accept `StyledString` as input
- Add missing functions to Checkbox re: enabled state

### Bugfixes

- Fix Ctrl-Z binding for ncurses
- Fix potential crash with empty `SelectView`
- Add `toml` and `markdown` features to docs.rs

## 0.14.0

### Breaking changes

- `cursive::event::AnyCb` changed from `Box<...>` to `&mut ...`, so users of
  `View::call_on_any` no longer need to box their closures.
- Remove `BoxView::squishable`.
- Update crossterm to 0.14.
- Removed `From` implementations for `Margins`. Use `Margins::lrtb` and the like instead.
    - Or `Dialog::padding_lrtb`.
- Renamed multiple types (old names are still re-exported, but deprecated):
    - `BoxView` -> `ResizedView`
    - `ViewBox` -> `BoxedView`
    - `SizedView` -> `LastSizeView`
    - `Identifiable` -> `Nameable`
    - `Boxable` -> `Resizable`
    - `IdView` -> `NamedView`
    - `Selector::Id` -> `Selector::Name`
    - `with_id` -> `with_name`
    - `call_on_id` -> `call_on_name`
    - `find_id` -> `find_name`
    - `focus_id` -> `focus_name`

### API updates

- `SelectView::{item, with_all}` now accept `S: Into<StyledString>` for colored labels.
- Add `ScrollView::scroll_to_important_area`.
- Add `LinearLayout::set_focus_index`.
- Add `XY::{sum, product}`.
- `view::scroll` is now a public module.
- Add `Cursive::process_events` and `Cursive::post_events`.
    - This gives users finer control than `Cursive::step`.
- `Layer` now has a `color` option.
- `LinearLayout` can now directly add boxed views without re-boxing.
- Add inner getters to `EnableableView`.
- Add `PaddedView::get_inner(_mut)`.
- Add a bunch of constructors for `Margins`.
- Add `Dialog::padding_lrtb`
- Add `Dialog::set_padding*`
- Add `PaddedView::lrtb`

### Improvements

- Changed the default color for `TitleSecondary` from yellow to light blue.
- Changed the default color for `Tertiary` from grey to white.
- Reduced dependencies (`toml` is now optional, removed `hashbrown`).
- `Cursive::default()` now fallbacks do dummy backend if no other is available.

### Bugfixes

- Fixed `ScrollView::show_scrollbars()`.
- Correctly update the offset for `ScrollView` after focus change.
- Fixed layout for `BoxView` with some size constraints.
- On Windows, do not print unix-specific character during initialization.
- Fix out-of-bounds access for some mouse events in `MenuPopup`

## 0.13.0

### Breaking changes

- Update `enum-map` from 0.5 to 0.6

### API updates

- Add `Effect::Strikethrough` (not supported on ncurses)
- Add `ListView::remove_child`
- Replace `xursive::CbFunc` with `Box<FnOnce>`
- Add `ScrollView::{inner_size, is_as_{bottom, top, left, right} }`
- Add getters for current value in `SliderView`
- More fields made public in `cursive::logger`
- Add a "puppet" backend for testing and instrumentation

### Improvements

- Performance improvements for the crossterm backend

### Bugfixes

- Fix a possible panic when a TextView is updated asynchronously while it's
  being laid out.
- Fixed weird behaviour of `SizeConstraint::Full` with `ScrollView`.

## 0.12.0

### Breaking changes

- Updated `enumset` from 0.3 to 0.4

### API updates

- Add `Cursive::take_user_data`, replaces the current user data with `()`.
- Add `SliderView::{get_value, get_max_value}`.

### Improvements

- `DebugConsole` now has horizontal scrolling enabled.
- `pancurses` backend now correctly recognizes the "Enter" key from the numpad
  as "Enter".

## 0.11.2

### API updates

- Bring back `Cursive::set_fps` for <30Hz refresh rates.
- Add `Cursive::backend_name` to get the name of the current backend.
- Add a new backend based on the crossterm library.
- Add direct downcast methods to `dyn AnyView`
- Add sort methods to `SelectView`

### Improvements

- Improved printer performance with styled spans.

## 0.11.1

### API updates

- Added manual scrolling methods to `view::scroll::Core`:
    - `keep_in_view`, `scroll_to`, `scroll_to_x`, `scroll_to_y`
    Note: the `view::scroll` module is hidden behind an experimental
    feature `unstable_scroll`.

### Improvements

- Improved printer performance (thanks to @chrisvest).

### Bugfixes

- Fixed `MenuPopup` borders near delimiters.

## 0.11.0

### Breaking changes

- `Cursive::{ncurses, pancurses, termion}` now return
  `io::Result<Self>` instead of panicking. `Cursive::default()` still unwraps.
  - Also added `Cursive::try_new` for failible backends.
- Replaced `set_fps(i32)` with `set_autorefresh(bool)`
- `Finder::find_id()` is renamed to `call_on_id()`, and a proper
  `find_id()` was added instead.
- Updated the Backend trait for a simpler input system
- Updated to Rust 2018 edition (now requires rustc > 1.31)
- `Cursive::clear()` now takes `&mut self`

### API updates

- Add a logging implementation (`logger::init()`) and a `DebugConsole`
  (`cursive::toggle_debug_console()`)
- Add user-data to Cursive.
    - `Cursive::set_user_data()` can store some user-defined data structure.
    - `Cursive::user_data()` and `Cursive::with_user_data()` can be used to
      access the data.
- Add `StackView::remove_layer()`
- Add `CircularFocus` view (and bring proper circular focus to dialogs)
- Add `HideableView::is_visible()`
- Add `type CbSink = Sender<Box<CbFunc>>` as an alias for the return type of
  `Cursive::cb_sink()`
- Add `LinearLayout::{insert_child, swap_children, set_weight}` for more
  in-place modifications.
- Add `Printer::{cropped_centered,shrinked_centered}`

### Improvements

- Updated termion backend to use direct /dev/tty access for improved performance.
- Enabled raw mode for ncurses and pancurses. Among other improvements, this
  lets applications receive Ctrl+S and Ctrl+Q events.

### Bugfixes

- Fixed overflow check for titles in `Dialog` and `Panel`

## 0.10.0

### New features

- Add `EventTrigger` and update `OnEventView` to use it.
    - Breaking change: "inner" callbacks for OnEventView now take the event as
      extra argument.
- Add `Printer::enabled` and `EnableableView` to disable whole subtrees.
- Add `RadioGroup::on_change` to set a callback on selection change.
- `SelectView` now uses `StyledString` to display colored text.
- Add `PaddedView` to add padding to any view.
- Update dependencies
    - Breaking change: crossbeam-channel was updated, and using `send()` now
      returns a `Result`.

### Bugfixes

- Fix mouse events on Ubuntu

### Doc

- Added examples to most utility types (`XY`, `Vec2`, ...)

## 0.9.2

### New features

- Add an optional title to `Panel`
- Add `immut1!`, `immut2!` and `immut3!` macros to wrap a `FnMut` in `Fn`
- SelectView: autojump is now opt-in (jump to an element after a letter is pressed)

### Bugfixes

- Fix possible crash with `ListView` and `SelectView` in very small spaces
- Fix termion backend compilation on non-unix platforms

## 0.9.1

### New features

- Add `Cursive::on_event` to send simulated events.
- Add `EventResult::and` to combine callbacks.
- Allow custom color in `ProgressBar`.

### Bugfixes

- LinearLayout:
    - Better geometry computation with constrained size
    - Fixed cache invalidation
    - Fix possible panic when removing children
- ScrollView:
    - Fix possible panic with full-height scrollbar
    - Fix possible panic with empty content
    - Fix cache
- Fix menubar focus after action

## Doc

- Fix Readme and examples with `Cursive::default()`

## 0.9.0

### New features

- Cursive now supports third-party backends
- Add generic `ScrollView` wrapper. Removes internal scrolling behaviour from
  `TextView`.
- Callbacks sent through `Cursive::cb_sink()` are now processed instantly,
  without the need for `set_fps`.
- Make backend a dynamic choice
    - User must select a backend in `Cursive::new`
    - 3rd party libraries do not need to play with backend features anymore
- Move from `chan` and `chan-signals` to `crossbeam-channel` and `signal-hook`
- Batch-process events for higher performance
- Add `StackView::find_layer_from_id`
- Add `SelectView::insert_item`
- Add `TextArea::{enable, disable}`
- Reworked `AnyView`
- `SelectView`: Fix mouse events
- Return callbacks from manual control methods
    - `SelectView::{set_selection, select_up, select_down, remove_item}`
    - `EditView::{set_content, insert, remove}`
- Add `rect::Rect`
- Add `HideableView`

### Changes

- Replaced `Cursive::new()` with `Cursive::default()`
- Renamed `Vec4` to `Margins`
- `Callbacks` cannot be created from functions that return a value
    - The returned value used to be completely ignored
- `AnyView` does not extend `View` anymore (instead, `View` extends `AnyView`)
    - If you were using `AnyView` before, you probably need to replace it with `View`
- Scrolling is now added to a view with `.scrollable()`
- `cb_sink` is now a `crossbeam_channel::Sender` instead of `chan::Sender`
- `SelectView::selection` now returns an `Option<Rc<T>>` instead of just `Rc<T>`.
   It will return `None` if the `SelectView` is empty.


## 0.8.1

### New features

- Add `Cursive::clear_global_callbacks`

### Bugfixes

- Fix non-ASCII input with pancurses backend
- Fix `StackView::move_layer`
- Fix layout computation for `SelectView`
- Remove unused `maplit` dependency for termion and blt backends

## 0.8.0

### New features

- Style (breaking change):
    - Added support for bold/italic/underlined text
    - Added `StyledString` for markup text
    - Refactored line-break module
- Colors (breaking change):
    - Added ColorStyle and PaletteColor for more flexible colored text
- Buttons:
    - Added `Dialog::buttons` to iterate on buttons
    - Added `Button::set_label` and `Button::label`
- TextView:
    - Added TextContent, a way to separate model and view for TextView
    - Added manual scrolling methods
- Allow multiple global callbacks per event
- Allow buttons and delimiters in top-level menubar
- StackView:
    - Added `StackView::move_layer` to re-order layers
    - `StackView::pop_layer` now returns the pop'ed view
    - Added `StackView::reposition_layer` to move a layer around
- Dialog: added `Dialog::focus(&self)`
- SelectView: added `SelectView::selected`
- `Cursive::cb_sink` now accepts `FnOnce` (previously `Fn` only)

### Bugfixes

- Fix a bug in `TextArea::set_content`
- Fix `Color::from_256colors` for grayscale colors
- Fix resize detection on windows
- Fix possible panic with weird input on pancurses
- Fix possible panic in ListView layout

### Doc

- Add per-distributions instructions to install ncurses
- Improved comments in examples
- Improve doc for `Cursive::find_id`
- Improve doc for `Identifiable::with_id`
- Include Changelog
