use crate::{
    Cursive, Printer, Vec2, With,
    direction::Direction,
    event::{Callback, Event, EventResult, Key, MouseEvent},
    rect::Rect,
    style::{PaletteStyle, StyleType},
    utils::lines::simple::{simple_prefix, simple_suffix},
    utils::shared::{Edit, Shared, Version, Writable},
    view::{CannotFocus, View},
};
use std::ops::Range;
use std::sync::{Arc, Mutex};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Closure type for callbacks when the content is modified.
///
/// Arguments are the `Cursive`, current content of the input and cursor
/// position
pub type OnEdit = dyn Fn(&mut Cursive, &str, usize) + Send + Sync;

/// Closure type for callbacks when Enter is pressed.
///
/// Arguments are the `Cursive` and the content of the input.
pub type OnSubmit = dyn Fn(&mut Cursive, &str) + Send + Sync;

/// Input box where the user can enter and edit text.
///
/// # Examples
///
/// From the [edit example][1].
///
/// [1]: https://github.com/gyscos/cursive/blob/main/cursive/examples/edit.rs
///
/// ```rust
/// # use cursive_core::Cursive;
/// # use cursive_core::traits::*;
/// # use cursive_core::views::{Dialog, EditView, TextView};
/// let mut siv = Cursive::new();
///
/// // Create a dialog with an edit text and a button.
/// // The user can either hit the <Ok> button,
/// // or press Enter on the edit text.
/// siv.add_layer(
///     Dialog::new()
///         .title("Enter your name")
///         .padding_lrtb(1, 1, 1, 0)
///         .content(
///             EditView::new()
///                 .on_submit(show_popup)
///                 .with_name("name")
///                 .fixed_width(20),
///         )
///         .button("Ok", |s| {
///             let name = s
///                 .call_on_name("name", |view: &mut EditView| view.get_content())
///                 .unwrap();
///             show_popup(s, &name);
///         }),
/// );
///
/// fn show_popup(s: &mut Cursive, name: &str) {
///     if name.is_empty() {
///         s.add_layer(Dialog::info("Please enter a name!"));
///     } else {
///         let content = format!("Hello {}!", name);
///         s.pop_layer();
///         s.add_layer(Dialog::around(TextView::new(content)).button("Quit", |s| s.quit()));
///     }
/// }
/// ```
///
/// The content can also be shared with the rest of the application through a [`Shared`] value,
/// or a part of one (see [`shared_content`](EditView::shared_content)), instead of reading it
/// from callbacks.
pub struct EditView {
    /// Current content, as of `version` of `shared`.
    ///
    /// The cursor and offset are positions in it.
    #[allow(clippy::rc_buffer)] // Arc::make_mut is what we want here.
    content: Arc<String>,

    /// The content, possibly shared with other code: edits are made there.
    shared: Writable<String>,

    /// The version of `shared` that `content` comes from.
    version: Version,

    /// Cursor position in the content, in bytes.
    cursor: usize,

    /// Number of bytes to skip at the beginning of the content.
    ///
    /// (When the content is too long for the display, we hide part of it)
    offset: usize,

    /// Optional limit to the content width.
    ///
    /// Input will be rejected if it would make the content exceed this width.
    max_content_width: Option<usize>,

    /// Last display length, to know the possible offset range
    last_length: usize,

    /// Callback when the content is modified.
    ///
    /// Will be called with the current content and the cursor position.
    on_edit: Option<Arc<OnEdit>>,

    /// Callback when `<Enter>` is pressed.
    on_submit: Option<Arc<OnSubmit>>,

    /// When `true`, only print `*` instead of the true content.
    secret: bool,

    /// Character to fill empty space
    /// Explicit filler. If unset, the theme's glyph set decides.
    filler: Option<String>,

    enabled: bool,

    regular_style: StyleType,
    inactive_style: StyleType,
    cursor_style: StyleType,
}

new_default!(EditView);

impl EditView {
    impl_enabled!(self.enabled);

    /// Creates a new, empty edit view.
    pub fn new() -> Self {
        let shared = Writable::from(Shared::new(String::new()));
        let snapshot = shared.snapshot();
        EditView {
            version: snapshot.version(),
            content: snapshot.into_value(),
            shared,
            cursor: 0,
            offset: 0,
            last_length: 0, // scrollable: false,
            on_edit: None,
            on_submit: None,
            max_content_width: None,
            secret: false,
            filler: None,
            enabled: true,
            regular_style: PaletteStyle::EditableText.into(),
            inactive_style: PaletteStyle::EditableTextInactive.into(),
            cursor_style: PaletteStyle::EditableTextCursor.into(),
        }
    }

    /// Sets a maximum width for the content.
    ///
    /// Input will be rejected if it would make the content exceed this width.
    ///
    /// Giving `None` means no maximum width is applied.
    pub fn set_max_content_width(&mut self, width: Option<usize>) {
        self.max_content_width = width;
    }

    /// Sets a maximum width for the content.
    ///
    /// Input will be rejected if it would make the content exceed this width.
    ///
    /// Chainable variant.
    #[must_use]
    pub fn max_content_width(self, width: usize) -> Self {
        self.with(|s| s.set_max_content_width(Some(width)))
    }

    /// If `secret` is `true`, the content won't be displayed in clear.
    ///
    /// Only `*` will be shown.
    pub fn set_secret(&mut self, secret: bool) {
        self.secret = secret;
    }

    /// Hides the content of the view.
    ///
    /// Only `*` will be shown.
    #[must_use]
    pub fn secret(self) -> Self {
        self.with(|s| s.set_secret(true))
    }

    /// Sets the character to fill in blank space.
    ///
    /// Defaults to "_" (or whatever the theme's [`GlyphSet`](crate::style::GlyphSet) uses).
    /// Setting it explicitly overrides the theme.
    pub fn set_filler<S: Into<String>>(&mut self, filler: S) {
        self.filler = Some(filler.into());
    }

    /// Sets the character to fill in blank space.
    ///
    /// Chainable variant.
    ///
    /// # Examples
    ///
    /// ```rust
    /// # use cursive_core::views::EditView;
    /// let edit = EditView::new().filler(" ");
    /// ```
    #[must_use]
    pub fn filler<S: Into<String>>(self, filler: S) -> Self {
        self.with(|s| s.set_filler(filler))
    }

    /// Sets the style used for this view.
    ///
    /// When the view is enabled, the style will be reversed.
    ///
    /// Defaults to `ColorStyle::Secondary`.
    pub fn set_style<S: Into<StyleType>>(&mut self, style: S) {
        let style = style.into();
        self.regular_style = style;
        // TODO: Also update cursor and inactive styles?
    }

    /// Sets the style used for this view.
    ///
    /// When the view is enabled, the style will be reversed.
    ///
    /// Chainable variant.
    #[must_use]
    pub fn style<S: Into<StyleType>>(self, style: S) -> Self {
        self.with(|s| s.set_style(style))
    }

    /// Sets a mutable callback to be called whenever the content is modified.
    ///
    /// `callback` will be called with the view
    /// content and the current cursor position.
    ///
    /// *Warning*: this callback cannot be called recursively. If you somehow
    /// trigger this callback again in the given closure, it will be ignored.
    ///
    /// If you don't need a mutable closure but want the possibility of
    /// recursive calls, see [`set_on_edit`](#method.set_on_edit).
    pub fn set_on_edit_mut<F>(&mut self, callback: F)
    where
        F: FnMut(&mut Cursive, &str, usize) + 'static + Send + Sync,
    {
        self.set_on_edit(immut3!(callback));
    }

    /// Sets a callback to be called whenever the content is modified.
    ///
    /// `callback` will be called with the view
    /// content and the current cursor position.
    ///
    /// This callback can safely trigger itself recursively if needed
    /// (for instance if you call `on_event` on this view from the callback).
    ///
    /// If you need a mutable closure and don't care about the recursive
    /// aspect, see [`set_on_edit_mut`](#method.set_on_edit_mut).
    #[crate::callback_helpers]
    pub fn set_on_edit<F>(&mut self, callback: F)
    where
        F: Fn(&mut Cursive, &str, usize) + 'static + Send + Sync,
    {
        self.on_edit = Some(Arc::new(callback));
    }

    /// Sets a mutable callback to be called whenever the content is modified.
    ///
    /// Chainable variant. See [`set_on_edit_mut`](#method.set_on_edit_mut).
    #[must_use]
    pub fn on_edit_mut<F>(self, callback: F) -> Self
    where
        F: FnMut(&mut Cursive, &str, usize) + 'static + Send + Sync,
    {
        self.with(|v| v.set_on_edit_mut(callback))
    }

    /// Sets a callback to be called whenever the content is modified.
    ///
    /// Chainable variant. See [`set_on_edit`](#method.set_on_edit).
    ///
    /// # Examples
    ///
    /// ```
    /// use cursive_core::views::{EditView, TextContent, TextView};
    /// // Keep the length of the text in a separate view.
    /// let mut content = TextContent::new("0");
    /// let text_view = TextView::new_with_content(content.clone());
    ///
    /// let on_edit = EditView::new().on_edit(move |_s, text, _cursor| {
    ///     content.set_content(format!("{}", text.len()));
    /// });
    /// ```
    #[must_use]
    pub fn on_edit<F>(self, callback: F) -> Self
    where
        F: Fn(&mut Cursive, &str, usize) + 'static + Send + Sync,
    {
        self.with(|v| v.set_on_edit(callback))
    }

    /// Sets a mutable callback to be called when `<Enter>` is pressed.
    ///
    /// `callback` will be given the content of the view.
    ///
    /// *Warning*: this callback cannot be called recursively. If you somehow
    /// trigger this callback again in the given closure, it will be ignored.
    ///
    /// If you don't need a mutable closure but want the possibility of
    /// recursive calls, see [`set_on_submit`](#method.set_on_submit).
    pub fn set_on_submit_mut<F>(&mut self, callback: F)
    where
        F: FnMut(&mut Cursive, &str) + 'static + Send + Sync,
    {
        // TODO: don't duplicate all those methods.
        // Instead, have some generic function immutify()
        // or something that wraps a FnMut closure.
        let callback = Mutex::new(callback);
        self.set_on_submit(move |s, text| {
            if let Ok(mut f) = callback.try_lock() {
                (*f)(s, text);
            }
        });
    }

    /// Sets a callback to be called when `<Enter>` is pressed.
    ///
    /// `callback` will be given the content of the view.
    ///
    /// This callback can safely trigger itself recursively if needed
    /// (for instance if you call `on_event` on this view from the callback).
    ///
    /// If you need a mutable closure and don't care about the recursive
    /// aspect, see [`set_on_submit_mut`](#method.set_on_submit_mut).
    #[crate::callback_helpers]
    pub fn set_on_submit<F>(&mut self, callback: F)
    where
        F: Fn(&mut Cursive, &str) + 'static + Send + Sync,
    {
        self.on_submit = Some(Arc::new(callback));
    }

    /// Sets a mutable callback to be called when `<Enter>` is pressed.
    ///
    /// Chainable variant.
    #[must_use]
    pub fn on_submit_mut<F>(self, callback: F) -> Self
    where
        F: FnMut(&mut Cursive, &str) + 'static + Send + Sync,
    {
        self.with(|v| v.set_on_submit_mut(callback))
    }

    /// Sets a callback to be called when `<Enter>` is pressed.
    ///
    /// Chainable variant.
    ///
    /// # Examples
    ///
    /// ```
    /// use cursive_core::views::{Dialog, EditView};
    ///
    /// let edit_view = EditView::new().on_submit(|s, text| {
    ///     s.add_layer(Dialog::info(text));
    /// });
    /// ```
    #[must_use]
    pub fn on_submit<F>(self, callback: F) -> Self
    where
        F: Fn(&mut Cursive, &str) + 'static + Send + Sync,
    {
        self.with(|v| v.set_on_submit(callback))
    }

    /// Replace the entire content of the view with the given one.
    ///
    /// Returns a callback in response to content change.
    ///
    /// You should run this callback with a `&mut Cursive`.
    pub fn set_content<S: Into<String>>(&mut self, content: S) -> Callback {
        let content = Arc::new(content.into());

        self.edit(|view, text| {
            // Setting the content it has is not a change.
            if *text == content {
                return Edit::Unchanged;
            }
            *text = content;
            view.cursor = text.len();
            Edit::Changed
        });
        // The end of what was stored, which can be shorter than `content`.
        self.offset = 0;
        self.set_cursor(self.content.len());

        self.make_edit_cb().unwrap_or_else(Callback::dummy)
    }

    /// Get the current text.
    ///
    /// This is the text that the view shows, which the [cursor](Self::get_cursor) is a position in.
    /// With a [shared content](Self::set_shared_content), a change made elsewhere shows at the
    /// next layout or event: until then, the shared value is ahead of this.
    #[allow(clippy::rc_buffer)]
    pub fn get_content(&self) -> Arc<String> {
        Arc::clone(&self.content)
    }

    /// Shares the content of this view with `content`: a [`Shared`] value, or a part of one
    /// (see [`Shared::lens`]).
    ///
    /// Typing in the view changes `content`, and changes made to `content` from anywhere,
    /// including other threads, show up in the view at the next refresh, which they trigger
    /// (see [`shared`](crate::utils::shared)). The cursor stays where it was, or at the end of the
    /// text if it was there.
    ///
    /// Edits are made on the latest value, under its lock: typing never overwrites a change
    /// made elsewhere. Only edits made from this view run the `on_edit` callback, and only they
    /// are limited by [`max_content_width`](Self::set_max_content_width).
    ///
    /// The current content of the view is dropped, and the cursor moves to the end.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use cursive_core::utils::shared::Shared;
    /// use cursive_core::views::EditView;
    ///
    /// let query = Shared::new(String::new());
    /// let view = EditView::new().shared_content(query.clone());
    ///
    /// // Later, from anywhere.
    /// query.set(String::from("cursive"));
    /// ```
    pub fn set_shared_content<W>(&mut self, content: W)
    where
        W: Into<Writable<String>>,
    {
        let content = content.into();
        let snapshot = content.snapshot();
        self.shared = content;
        self.version = snapshot.version();
        self.content = snapshot.into_value();
        self.offset = 0;
        self.set_cursor(self.content.len());
    }

    /// Shares the content of this view with `content`.
    ///
    /// Chainable variant of [`set_shared_content`](Self::set_shared_content).
    #[must_use]
    pub fn shared_content<W>(self, content: W) -> Self
    where
        W: Into<Writable<String>>,
    {
        self.with(|s| s.set_shared_content(content))
    }

    /// Returns the content of this view, which can be changed from anywhere.
    ///
    /// See [`set_shared_content`](Self::set_shared_content).
    pub fn get_shared_content(&self) -> Writable<String> {
        self.shared.clone()
    }

    // Catches up with changes made to the shared content elsewhere.
    fn pull(&mut self) {
        let snapshot = self.shared.snapshot();
        if snapshot.version() != self.version {
            self.version = snapshot.version();
            self.adopt(snapshot.into_value());
        }
    }

    // Shows `content`, keeping the cursor at the same place if it is still in
    // the text, or at the end if it was there.
    fn adopt(&mut self, content: Arc<String>) {
        if content == self.content {
            self.content = content;
            return;
        }
        let at_end = self.cursor == self.content.len();
        self.content = content;
        self.cursor = if at_end {
            self.content.len()
        } else {
            grapheme_boundary_before(&self.content, self.cursor)
        };
        self.offset = char_boundary_before(&self.content, self.offset.min(self.cursor));
        self.keep_cursor_in_view();
    }

    // Applies `edit` to the latest shared content, under its lock, so that no
    // change made elsewhere is lost.
    //
    // `edit` gets the view, with its cursor in the latest content, and that content. It changes
    // the content (and the cursor), and tells whether it did. Meanwhile the view lets go of its
    // copy of the content: `Arc::make_mut` then changes the text in place, unless someone else
    // holds it. Returns whether the stored content changed.
    fn edit(&mut self, edit: impl FnOnce(&mut Self, &mut Arc<String>) -> Edit) -> Edit {
        // The view before the edit.
        struct Before {
            // Only kept when the content may store something else than what was edited: it
            // makes the edit work on a copy.
            content: Option<Arc<String>>,
            cursor: usize,
        }

        let shared = self.shared.clone();
        let mut outcome = Edit::Unchanged;
        let mut before = None;
        let apply = |value: &mut Arc<String>| {
            self.adopt(Arc::clone(value));
            before = Some(Before {
                content: (!shared.stores_as_given()).then(|| Arc::clone(value)),
                cursor: self.cursor,
            });
            self.content = Arc::default();
            outcome = edit(self, value);
            self.content = Arc::clone(value);
            outcome
        };
        let version = super::shared_write::edit(&shared, apply);
        self.version = version;
        if outcome == Edit::Unchanged {
            self.pull();
            return outcome;
        }
        let before = before.expect("the edit ran");
        let Some(before_content) = before.content else {
            return outcome;
        };
        let stored = self.shared.snapshot();
        if stored.version() != version {
            // Changed elsewhere since the edit: what it stored is gone.
            self.version = stored.version();
            self.adopt(stored.into_value());
            return outcome;
        }
        let stored = stored.into_value();
        if stored == self.content {
            self.content = stored;
            return outcome;
        }
        // A part of a larger value can store something else than what was edited (see
        // `Shared::lens`): show what it stored.
        let is_rejected = stored == before_content;
        let cursor = if is_rejected {
            // The view is back where it was.
            before.cursor
        } else {
            // Normalized: the cursor stays as far from the end as it was.
            let from_end = self.content.len().saturating_sub(self.cursor);
            stored.len().saturating_sub(from_end)
        };
        self.content = stored;
        self.cursor = char_boundary_before(&self.content, cursor);
        self.offset = char_boundary_before(&self.content, self.offset.min(self.cursor));
        self.keep_cursor_in_view();
        if is_rejected {
            Edit::Unchanged
        } else {
            Edit::Changed
        }
    }

    /// Sets the current content to the given value.
    ///
    /// Convenient chainable method.
    ///
    /// Does not run the `on_edit` callback.
    #[must_use]
    pub fn content<S: Into<String>>(mut self, content: S) -> Self {
        self.set_content(content);
        self
    }

    /// Returns the currest cursor position.
    pub fn get_cursor(&self) -> usize {
        self.cursor
    }

    /// Sets the cursor position.
    ///
    /// It is a byte position in the [current content](Self::get_content), moved back to the
    /// previous character boundary if needed.
    pub fn set_cursor(&mut self, cursor: usize) {
        self.cursor = char_boundary_before(&self.content, cursor);

        self.keep_cursor_in_view();
    }

    /// Insert `ch` at the current cursor position.
    ///
    /// Returns a callback in response to content change.
    ///
    /// You should run this callback with a `&mut Cursive`.
    pub fn insert(&mut self, ch: char) -> Callback {
        let outcome = self.edit(|view, text| {
            // First, make sure we can actually insert anything.
            if let Some(width) = view.max_content_width {
                // XXX: we assume here that the widths are linearly additive.
                // Is that true? What about weird combined unicode thingies?
                // Also, say the user copy+paste some content, do we want to
                // stop halfway through a possibly split grapheme?
                if ch.width().unwrap_or(0) + text.width() > width {
                    // ABORT
                    return Edit::Unchanged;
                }
            }

            // `make_mut` applies copy-on-write
            // It means it'll just return a ref if no one else has a ref,
            // and it will clone it otherwise.
            Arc::make_mut(text).insert(view.cursor, ch);
            view.cursor += ch.len_utf8();
            Edit::Changed
        });
        if outcome == Edit::Unchanged {
            return Callback::dummy();
        }

        self.keep_cursor_in_view();

        self.make_edit_cb().unwrap_or_else(Callback::dummy)
    }

    /// Remove the character at the current cursor position.
    ///
    /// Returns a callback in response to content change.
    ///
    /// You should run this callback with a `&mut Cursive`.
    pub fn remove(&mut self, len: usize) -> Callback {
        self.erase(|text, cursor| {
            // The content may have changed elsewhere since `len` was computed.
            cursor..char_boundary_before(text, cursor.saturating_add(len))
        })
    }

    // Removes the text in `range(text, cursor)`, computed on the latest content and the cursor
    // in it, and puts the cursor at its start.
    fn erase(&mut self, range: impl FnOnce(&str, usize) -> Range<usize>) -> Callback {
        let outcome = self.edit(|view, text| {
            let range = range(text, view.cursor);
            if range.is_empty() {
                return Edit::Unchanged;
            }
            view.cursor = range.start;
            Arc::make_mut(text).drain(range);
            Edit::Changed
        });
        if outcome == Edit::Unchanged {
            return Callback::dummy();
        }

        self.keep_cursor_in_view();

        self.make_edit_cb().unwrap_or_else(Callback::dummy)
    }

    fn make_edit_cb(&self) -> Option<Callback> {
        self.on_edit.clone().map(|cb| {
            // Get a new Arc on the content
            let content = Arc::clone(&self.content);
            let cursor = self.cursor;

            Callback::from_fn(move |s| {
                cb(s, &content, cursor);
            })
        })
    }

    fn keep_cursor_in_view(&mut self) {
        // keep cursor in [offset, offset+last_length] by changing offset
        // so keep offset in [last_length-cursor,cursor]
        // Also call this on resize,
        // but right now it is an event like any other
        if self.cursor < self.offset {
            self.offset = self.cursor;
        } else {
            // So we're against the right wall.
            // Let's find how much space will be taken by the selection
            // (either a char, or _)
            let c_len = self.content[self.cursor..]
                .graphemes(true)
                .map(UnicodeWidthStr::width)
                .next()
                .unwrap_or(1);

            // Now, we have to fit self.content[..self.cursor]
            // into self.last_length - c_len.
            let available = match self.last_length.checked_sub(c_len) {
                Some(s) => s,
                // Weird - no available space?
                None => return,
            };
            // Look at the content before the cursor (we will print its tail).
            // From the end, count the length until we reach `available`.
            // Then sum the byte lengths.
            let suffix_length =
                simple_suffix(&self.content[self.offset..self.cursor], available).length;

            assert!(suffix_length <= self.cursor);
            self.offset = self.cursor - suffix_length;
            // Make sure the cursor is in view
            assert!(self.cursor >= self.offset);
        }

        // If we have too much space
        if self.content[self.offset..].width() < self.last_length {
            assert!(self.last_length >= 1);
            let suffix_length = simple_suffix(&self.content, self.last_length - 1).length;

            assert!(self.content.len() >= suffix_length);
            self.offset = self.content.len() - suffix_length;
        }
        // The text shown starts at the cursor at the latest: drawing slices `offset..cursor`.
        self.offset = self.offset.min(self.cursor);
    }
}

/// Returns the last grapheme boundary of `text` at or before `index`.
fn grapheme_boundary_before(text: &str, index: usize) -> usize {
    if index >= text.len() {
        return text.len();
    }
    text.grapheme_indices(true)
        .map(|(start, _)| start)
        .take_while(|start| *start <= index)
        .last()
        .unwrap_or(0)
}

/// Returns the last char boundary of `text` at or before `index`.
fn char_boundary_before(text: &str, index: usize) -> usize {
    let mut index = index.min(text.len());
    while !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

/// Returns a `&str` with `length` characters `*`.
///
/// Only works for small `length` (1 or 2).
/// Best used for single character replacement.
fn make_small_stars(length: usize) -> &'static str {
    // TODO: be able to use any character as hidden mode?
    assert!(
        length <= 4,
        "Can only generate stars for one grapheme at a time."
    );

    &"****"[..length]
}

impl View for EditView {
    fn layout_key(&self) -> u64 {
        // The width of the latest content: `required_size` catches up with it.
        crate::view::combine_layout_key(
            crate::view::layout_key_seed::<Self>(),
            &self.shared.get().width(),
        )
    }

    fn draw(&self, printer: &Printer) {
        assert_eq!(
            printer.size.x, self.last_length,
            "Was promised {}, received {}",
            self.last_length, printer.size.x
        );

        let (style, cursor_style) = if self.enabled && printer.enabled {
            (self.regular_style, self.cursor_style)
        } else {
            (self.inactive_style, self.inactive_style)
        };

        let filler = self
            .filler
            .as_deref()
            .unwrap_or_else(|| printer.theme.glyphs.edit_filler());
        let width = self.content.width();
        printer.with_style(style, |printer| {
            if width < self.last_length {
                // No problem, everything fits.
                assert!(printer.size.x >= width);
                if self.secret {
                    printer.print_hline((0, 0), width, "*");
                } else {
                    printer.print((0, 0), &self.content);
                }
                let filler_len = (printer.size.x - width) / filler.width();
                printer.print_hline((width, 0), filler_len, filler);
            } else {
                let content = &self.content[self.offset..];
                let display_bytes = content
                    .graphemes(true)
                    .scan(0, |w, g| {
                        *w += g.width();
                        if *w > self.last_length { None } else { Some(g) }
                    })
                    .map(str::len)
                    .sum();

                let content = &content[..display_bytes];
                let width = content.width();

                if self.secret {
                    printer.print_hline((0, 0), width, "*");
                } else {
                    printer.print((0, 0), content);
                }

                if width < self.last_length {
                    let filler_len = (self.last_length - width) / filler.width();
                    printer.print_hline((width, 0), filler_len, filler);
                }
            }
        });

        // Now print cursor
        if printer.focused {
            let c: &str = if self.cursor == self.content.len() {
                filler
            } else {
                // Get the char from the string... Is it so hard?
                let selected = self.content[self.cursor..]
                    .graphemes(true)
                    .next()
                    .unwrap_or_else(|| {
                        panic!(
                            "Found no char at cursor {} in {}",
                            self.cursor, self.content
                        )
                    });
                if self.secret {
                    make_small_stars(selected.width())
                } else {
                    selected
                }
            };
            let offset = self.content[self.offset..self.cursor].width();
            printer.with_style(cursor_style, |printer| {
                printer.print((offset, 0), c);
            });
        }
    }

    fn required_size(&mut self, constraint: Vec2) -> Vec2 {
        self.pull();
        let content_width = self.content.width();
        constraint.or_min((content_width + 1, 1))
    }

    fn layout(&mut self, size: Vec2) {
        self.pull();
        self.last_length = size.x;
        self.keep_cursor_in_view();
    }

    fn take_focus(&mut self, _: Direction) -> Result<EventResult, CannotFocus> {
        self.enabled.then(EventResult::consumed).ok_or(CannotFocus)
    }

    fn on_event(&mut self, event: Event) -> EventResult {
        if !self.enabled {
            return EventResult::Ignored;
        }
        self.pull();
        match event {
            Event::Char(ch) => {
                return EventResult::Consumed(Some(self.insert(ch)));
            }
            // The ranges to remove are computed on the latest content, under its lock.
            Event::CtrlChar('u') => {
                // kill-to-front
                return EventResult::Consumed(Some(self.erase(|_, cursor| 0..cursor)));
            }
            Event::CtrlChar('k') => {
                // kill-to-end
                return EventResult::Consumed(Some(self.erase(|text, cursor| cursor..text.len())));
            }
            Event::Key(Key::Home) | Event::CtrlChar('a') => self.set_cursor(0),
            Event::Key(Key::End) | Event::CtrlChar('e') => {
                // When possible, NLL to the rescue!
                let len = self.content.len();
                self.set_cursor(len);
            }
            Event::Key(Key::Left) | Event::CtrlChar('b') if self.cursor > 0 => {
                let len = self.content[..self.cursor]
                    .graphemes(true)
                    .next_back()
                    .unwrap()
                    .len();
                let cursor = self.cursor - len;
                self.set_cursor(cursor);
            }
            Event::Key(Key::Right) | Event::CtrlChar('f') if self.cursor < self.content.len() => {
                let len = self.content[self.cursor..]
                    .graphemes(true)
                    .next()
                    .unwrap()
                    .len();
                let cursor = self.cursor + len;
                self.set_cursor(cursor);
            }
            Event::Key(Key::Backspace) if self.cursor > 0 => {
                return EventResult::Consumed(Some(self.erase(|text, cursor| {
                    let before = &text[..cursor];
                    let len = before.graphemes(true).next_back().map_or(0, str::len);
                    cursor - len..cursor
                })));
            }
            Event::Key(Key::Del) if self.cursor < self.content.len() => {
                return EventResult::Consumed(Some(self.erase(|text, cursor| {
                    let after = &text[cursor..];
                    let len = after.graphemes(true).next().map_or(0, str::len);
                    cursor..cursor + len
                })));
            }
            Event::Key(Key::Enter) if self.on_submit.is_some() => {
                let cb = self.on_submit.clone().unwrap();
                let content = Arc::clone(&self.content);
                return EventResult::with_cb(move |s| {
                    cb(s, &content);
                });
            }
            Event::Mouse {
                event: MouseEvent::Press(_),
                position,
                offset,
            } if position.fits_in_rect(offset, (self.last_length, 1)) => {
                if let Some(position) = position.checked_sub(offset) {
                    self.cursor = self.offset
                        + simple_prefix(&self.content[self.offset..], position.x).length;
                }
            }
            _ => return EventResult::Ignored,
        }

        // self.keep_cursor_in_view();

        EventResult::Consumed(self.make_edit_cb())
    }

    fn important_area(&self, _: Vec2) -> Rect {
        let char_width = if self.cursor >= self.content.len() {
            // Show a space if we're at the end of the content
            1
        } else {
            // Otherwise look at the selected character.
            self.content[self.cursor..]
                .graphemes(true)
                .next()
                .unwrap()
                .width()
        };

        let x = self.content[..self.cursor].width();

        Rect::from_size((x, 0), (char_width, 1))
    }
}

#[crate::blueprint(EditView::new())]
struct Blueprint {
    content: Option<String>,

    on_edit: Option<_>,

    on_submit: Option<_>,
}

// The above blueprint would expand to:
/*
crate::manual_blueprint!(EditView, |config, context| {
    let mut edit_view = EditView::new();

    if let Some(content) = config.get("content") {
        edit_view.set_content(context.resolve::<String>(content)?);
    }

    if let Some(on_edit) = config.get("on_edit") {
        edit_view.set_on_edit_cb(context.resolve(on_edit)?);
    }

    if let Some(on_submit) = config.get("on_submit") {
        edit_view.set_on_submit_cb(context.resolve(on_submit)?);
    }

    Ok(edit_view)
});
*/

crate::fn_blueprint!("EditView.with_content", |config, context| {
    let name: String = context.resolve(&config["name"])?;

    // We won't resolve the callback just yet.
    // Instead, store it and resolve it later, when we run the callback.
    let callback = config["callback"].clone();
    let context = context.clone();

    let result: Arc<dyn Fn(&mut Cursive) + Send + Sync> = Arc::new(move |s| {
        let content: String = s
            .call_on_name(&name, |view: &mut EditView| view.get_content())
            .unwrap()
            .as_ref()
            .clone();

        let context = context.sub_context(|c| {
            c.store("content", content);
        });

        // Hopefully resolving this config as callback is what will pull the
        // "content" variable we just set.
        let callback: Arc<dyn Fn(&mut Cursive) + Send + Sync> = match context.resolve(&callback) {
            Ok(callback) => callback,
            Err(err) => {
                log::error!("Could not resolve callback: {err:?}");
                return;
            }
        };

        (*callback)(s);
    });

    Ok(result)
});

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::PrintBuffer;
    use crate::theme::Theme;
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Lays out and draws the view on one row, and returns the text shown.
    fn render(view: &mut EditView, width: usize) -> String {
        let size = Vec2::new(width, 1);
        view.layout(size);
        let buffer = RefCell::new(PrintBuffer::new());
        buffer.borrow_mut().resize(size);
        view.draw(&Printer::new(size, &Theme::retro(), &buffer).focused(true));
        let buffer = buffer.borrow();
        (0..width)
            .map(|x| buffer.cell_text(Vec2::new(x, 0)).unwrap_or_default())
            .collect()
    }

    fn type_text(view: &mut EditView, text: &str) {
        for ch in text.chars() {
            view.on_event(Event::Char(ch));
        }
    }

    #[test]
    fn a_change_made_elsewhere_right_after_typing_keeps_the_cursor() {
        // Another thread appends to the content between the edit, under the lock, and the view
        // reading back what the lens stored: the notifier runs in that window.
        let content = Shared::new(String::from("abcdef"));
        let appender = content.clone();
        let notifier = crate::utils::shared::Notifier::new(move || {
            // Once only.
            if !appender.get().ends_with('X') {
                std::thread::scope(|s| {
                    s.spawn(|| appender.update(|c| c.push('X')));
                });
            }
        });
        let mut view = EditView::new()
            .shared_content(content.lens(|c| c.clone(), |c, typed: String| *c = typed));
        view.set_cursor(3);
        // Subscribes the notifier.
        notifier.scope(|| content.get());
        type_text(&mut view, "_");
        assert_eq!(*content.get(), "abc_defX");
        // Right after the typed character.
        assert_eq!(view.get_cursor(), 4);
    }

    #[test]
    fn ctrl_key_events() {
        let mut view = EditView::new().content("foobarbaz");
        view.set_cursor(0);

        view.on_event(Event::CtrlChar('f'));
        assert_eq!(view.get_cursor(), 1);

        view.on_event(Event::CtrlChar('b'));
        assert_eq!(view.get_cursor(), 0);

        view.on_event(Event::CtrlChar('e'));
        assert_eq!(view.get_cursor(), view.get_content().len());

        view.on_event(Event::CtrlChar('a'));
        assert_eq!(view.get_cursor(), 0);

        view.set_cursor(3);
        view.on_event(Event::CtrlChar('u'));
        assert_eq!(view.get_cursor(), 0);
        assert_eq!(*view.get_content(), "barbaz");

        view.set_cursor(3);
        view.on_event(Event::CtrlChar('k'));
        assert_eq!(view.get_cursor(), 3);
        assert_eq!(*view.get_content(), "bar");
    }

    #[test]
    fn shared_content_goes_both_ways() {
        let text = Shared::new(String::from("ab"));
        let mut view = EditView::new().shared_content(text.clone());
        assert_eq!(render(&mut view, 6), "ab____");

        type_text(&mut view, "cd");
        assert_eq!(*text.get(), "abcd");

        text.set(String::from("xyz"));
        // Until the next layout, the view gives the text that its cursor is a position in.
        assert_eq!(&view.get_content()[..view.get_cursor()], "abcd");
        assert_eq!(render(&mut view, 6), "xyz___");
        assert_eq!(*view.get_content(), "xyz");
        // The cursor was at the end, and stays there.
        assert_eq!(view.get_cursor(), 3);

        // Outside changes don't run `on_edit`, typing does.
        let edits = Arc::new(Mutex::new(Vec::new()));
        view.set_on_edit({
            let edits = Arc::clone(&edits);
            move |_, text, _| edits.lock().unwrap().push(text.to_owned())
        });
        text.set(String::from("abc"));
        let EventResult::Consumed(Some(callback)) = view.on_event(Event::Char('!')) else {
            panic!("typing should give an edit callback");
        };
        callback(&mut Cursive::new());
        assert_eq!(*edits.lock().unwrap(), ["abc!"]);
    }

    #[test]
    fn shared_content_can_be_a_field_of_a_larger_value() {
        #[derive(Clone)]
        struct User {
            name: String,
            id: u32,
        }

        let user = Shared::new(User {
            name: String::from("Ada"),
            id: 1,
        });
        let mut view =
            EditView::new().shared_content(user.lens(|u| u.name.clone(), |u, name| u.name = name));
        assert_eq!(render(&mut view, 6), "Ada___");

        type_text(&mut view, "!");
        assert_eq!(user.get().name, "Ada!");

        // Loading another user shows its name.
        user.set(User {
            name: String::from("Grace"),
            id: 2,
        });
        assert_eq!(render(&mut view, 6), "Grace_");
        assert_eq!(user.get().id, 2);
    }

    #[test]
    fn an_edit_view_shows_what_its_shared_content_stored() {
        // A lens that keeps the digits only.
        let pin = Shared::new(String::new());
        let digits = pin.lens(
            |pin| pin.clone(),
            |pin, typed: String| *pin = typed.chars().filter(char::is_ascii_digit).collect(),
        );
        let edits = Arc::new(AtomicUsize::new(0));
        let mut view = EditView::new().shared_content(digits).on_edit({
            let edits = Arc::clone(&edits);
            move |_, _, _| {
                edits.fetch_add(1, Ordering::Relaxed);
            }
        });
        let mut siv = Cursive::new();
        let mut type_text = |view: &mut EditView, text: &str| {
            for ch in text.chars() {
                if let EventResult::Consumed(Some(callback)) = view.on_event(Event::Char(ch)) {
                    callback(&mut siv);
                }
            }
        };

        type_text(&mut view, "1a2b");
        assert_eq!(*pin.get(), "12");
        assert_eq!(render(&mut view, 5), "12___");
        // Only the digits were edits.
        assert_eq!(edits.load(Ordering::Relaxed), 2);

        // A rejected character leaves the cursor where it was.
        view.set_cursor(1);
        type_text(&mut view, "x");
        assert_eq!(view.get_cursor(), 1);
        assert_eq!(edits.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn setting_the_content_puts_the_cursor_at_the_end_of_what_was_stored() {
        // A number shown as text.
        let number = Shared::new(12345_u32);
        let mut view = EditView::new().shared_content(number.lens(
            |number| number.to_string(),
            |number, text: String| *number = text.parse().unwrap_or(0),
        ));
        view.set_cursor(5);

        view.set_content("");
        assert_eq!(*view.get_content(), "0");
        assert_eq!(view.get_cursor(), 1);

        view.set_content("007");
        assert_eq!(*view.get_content(), "7");
        assert_eq!(view.get_cursor(), 1);
        assert_eq!(render(&mut view, 3), "7__");

        type_text(&mut view, "1");
        assert_eq!(*number.get(), 71);
    }

    #[test]
    fn a_rejected_deletion_leaves_the_view_as_it_was() {
        // A phone number that keeps its prefix.
        let phone = Shared::new(String::from("+123"));
        let edits = Arc::new(AtomicUsize::new(0));
        let mut view = EditView::new()
            .shared_content(phone.lens(
                |phone| phone.clone(),
                |phone, typed: String| {
                    if typed.starts_with('+') {
                        *phone = typed;
                    }
                },
            ))
            .on_edit({
                let edits = Arc::clone(&edits);
                move |_, _, _| {
                    edits.fetch_add(1, Ordering::Relaxed);
                }
            });
        let mut siv = Cursive::new();
        let mut press = |view: &mut EditView, cursor: usize, key: Key| {
            view.set_cursor(cursor);
            if let EventResult::Consumed(Some(callback)) = view.on_event(Event::Key(key)) {
                callback(&mut siv);
            }
            assert_eq!(*phone.get(), "+123");
            assert_eq!(view.get_cursor(), cursor);
        };

        press(&mut view, 0, Key::Del);
        press(&mut view, 1, Key::Backspace);
        assert_eq!(edits.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn typing_through_a_lens_changes_the_whole_value_in_place() {
        // Counts the copies of a large part of the value.
        struct Log {
            copies: Arc<AtomicUsize>,
        }

        impl Clone for Log {
            fn clone(&self) -> Self {
                self.copies.fetch_add(1, Ordering::Relaxed);
                Log {
                    copies: Arc::clone(&self.copies),
                }
            }
        }

        #[derive(Clone)]
        struct Form {
            name: String,
            log: Log,
        }

        let form = Shared::new(Form {
            name: String::new(),
            log: Log {
                copies: Arc::new(AtomicUsize::new(0)),
            },
        });
        let mut view =
            EditView::new().shared_content(form.lens(|f| f.name.clone(), |f, name| f.name = name));

        type_text(&mut view, "Ada");
        assert_eq!(form.get().name, "Ada");
        assert_eq!(form.get().log.copies.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn setting_the_content_it_has_is_not_a_change() {
        // Which a view bound to a value derived from its own content relies on to settle.
        let name = Shared::new(String::from("Ada"));
        let mut view = EditView::new().shared_content(&name);
        let before = name.version();
        view.set_content("Ada");
        assert_eq!(name.version(), before);
    }

    #[test]
    fn positions_in_the_content_shown_stay_valid_after_an_outside_change() {
        let text = Shared::new(String::from("Ferris"));
        let mut view = EditView::new().shared_content(text.clone());
        render(&mut view, 10);

        // Not shown yet: positions still refer to "Ferris".
        text.set(String::new());
        view.set_cursor(view.get_content().len());
        render(&mut view, 10);
        assert_eq!(view.get_cursor(), 0);

        text.set(String::from("aé"));
        render(&mut view, 10);
        view.set_cursor(1);
        // "é" is 2 bytes in the text shown, but the shared text changed meanwhile.
        text.set(String::from("abé"));
        view.remove("é".len());
        assert_eq!(*text.get(), "aé");
    }

    #[test]
    fn typing_while_another_thread_changes_the_content() {
        let text = Shared::new(String::from("ééééé"));
        let mut view = EditView::new().shared_content(text.clone());
        render(&mut view, 10);
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let writer = std::thread::spawn({
            let stop = Arc::clone(&stop);
            let text = text.clone();
            move || {
                for i in 0.. {
                    if stop.load(std::sync::atomic::Ordering::Relaxed) {
                        break;
                    }
                    text.set(String::from(if i % 2 == 0 { "ééééé" } else { "ab" }));
                }
            }
        });
        let keys = [Key::End, Key::Left, Key::Backspace, Key::Right, Key::Del];
        for key in keys.into_iter().cycle().take(50_000) {
            view.on_event(Event::Key(key));
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        writer.join().unwrap();
    }

    #[test]
    fn deletions_keep_changes_made_elsewhere_meanwhile() {
        const COUNT: u64 = 100_000;
        let text = Shared::new(String::from("0"));
        let mut view = EditView::new().shared_content(text.clone());
        render(&mut view, 10);
        let counter = std::thread::spawn({
            let text = text.clone();
            move || {
                for _ in 0..COUNT {
                    text.update(|text| *text = (text.parse::<u64>().unwrap() + 1).to_string());
                }
            }
        });
        // Removes nothing: the text before the cursor at the start, after it at the end.
        let keys = [
            Event::Key(Key::Home),
            Event::CtrlChar('u'),
            Event::Key(Key::End),
            Event::CtrlChar('k'),
        ];
        for key in keys.into_iter().cycle() {
            if counter.is_finished() {
                break;
            }
            view.on_event(key);
        }
        counter.join().unwrap();
        assert_eq!(*text.get(), COUNT.to_string());
    }

    #[test]
    fn the_cursor_stays_drawable_after_a_change_inside_a_grapheme() {
        let text = Shared::new(String::from("1234a"));
        let mut view = EditView::new().shared_content(text.clone());
        render(&mut view, 1);
        view.set_cursor(4);
        render(&mut view, 1);

        // Byte 4 is a char boundary inside this grapheme.
        text.set(String::from("😀\u{FE0F}"));
        render(&mut view, 1);
        assert_eq!(view.get_cursor(), 0);
    }

    #[test]
    fn a_cursor_set_inside_a_grapheme_stays_drawable() {
        let mut view = EditView::new().content("😀\u{FE0F}");
        render(&mut view, 1);
        view.set_cursor(4);
        render(&mut view, 1);
    }

    #[test]
    fn typing_changes_the_text_in_place() {
        let mut view = EditView::new();
        let mut text = String::with_capacity(64);
        text.push_str("abc");
        view.set_content(text);
        let buffer = view.get_content().as_ptr();

        type_text(&mut view, "def");
        assert_eq!(*view.get_content(), "abcdef");
        assert_eq!(view.get_content().as_ptr(), buffer);
    }

    #[test]
    fn typing_keeps_changes_made_elsewhere() {
        let text = Shared::new(String::from("abc"));
        let mut view = EditView::new().shared_content(text.clone());
        render(&mut view, 10);

        // Changed after the last refresh: the view hasn't shown it yet.
        text.set(String::from("xyz"));
        type_text(&mut view, "!");
        assert_eq!(*text.get(), "xyz!");

        text.update(|t| t.insert(0, '>'));
        view.on_event(Event::Key(Key::Backspace));
        assert_eq!(*text.get(), ">xyz");
    }

    #[test]
    fn cursor_and_scroll_stay_valid_when_the_content_changes() {
        let text = Shared::new(String::from("0123456789"));
        let mut view = EditView::new().shared_content(text.clone());
        // Scrolled to the end of a long text.
        assert_eq!(render(&mut view, 4), "789_");

        // Much shorter, with multi-byte characters.
        text.set(String::from("éé"));
        assert_eq!(render(&mut view, 4), "éé__");
        assert_eq!(view.get_cursor(), "éé".len());

        // A cursor in the middle stays there, or on a char boundary before it.
        view.set_cursor(2);
        text.set(String::from("aéb"));
        assert_eq!(render(&mut view, 4), "aéb_");
        assert_eq!(view.get_cursor(), 1);
        type_text(&mut view, "X");
        assert_eq!(*text.get(), "aXéb");
    }
}
