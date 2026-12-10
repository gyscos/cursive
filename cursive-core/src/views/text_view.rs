use parking_lot::Mutex;
use std::ops::Deref;
use std::sync::Arc;

use unicode_width::UnicodeWidthStr;

use crate::align::*;
use crate::style::{Effect, StyleType};
use crate::utils::lines::spans::{LinesIterator, Row};
use crate::utils::markup::StyledString;
use crate::utils::shared::{Derived, Edit, Shared, Snapshot, Version};
use crate::view::layout_pass::current_pass;
use crate::view::{View, combine_layout_key, layout_key_seed};
use crate::{Printer, Vec2, With};

// Content type used internally for caching and storage
type InnerContentType = Arc<StyledString>;

/// Provides access to the content of a [`TextView`].
///
/// [`TextView`]: struct.TextView.html
///
/// Cloning this object will still point to the same content.
///
/// # Examples
///
/// ```rust
/// # use cursive_core::views::{TextView, TextContent};
/// let mut content = TextContent::new("content");
/// let view = TextView::new_with_content(content.clone());
///
/// // Later, possibly in a different thread
/// content.set_content("new content");
/// assert!(view.get_content().source().contains("new"));
/// ```
///
/// Like a [`Shared`] value, a change made from another thread refreshes the screen (see
/// [`shared`](crate::utils::shared)).
#[derive(Clone)]
pub struct TextContent {
    content: Shared<Text>,
}

// The text of a `TextContent`.
#[derive(Clone, Default)]
struct Text {
    styled: InnerContentType,
    // How many times the text was replaced, rather than appended to: rows computed for an
    // earlier version with the same count only need the appended text wrapped.
    replacements: u64,
}

impl TextContent {
    /// Creates a new text content around the given value.
    ///
    /// Parses the given value.
    pub fn new<S>(content: S) -> Self
    where
        S: Into<StyledString>,
    {
        TextContent {
            content: Shared::new(Text {
                styled: Arc::new(content.into()),
                replacements: 0,
            }),
        }
    }
}

/// A reference to the text content.
///
/// This can be deref'ed into a [`StyledString`].
///
/// [`StyledString`]: ../utils/markup/type.StyledString.html
pub struct TextContentRef {
    // We also need to keep a copy of Arc so `deref` can return
    // a reference to the `StyledString`
    data: Arc<StyledString>,
}

impl Deref for TextContentRef {
    type Target = StyledString;

    fn deref(&self) -> &StyledString {
        self.data.as_ref()
    }
}

impl TextContent {
    /// Replaces the content with the given value.
    ///
    /// Setting the content it already has changes nothing, and doesn't refresh the screen.
    pub fn set_content<S>(&self, content: S)
    where
        S: Into<StyledString>,
    {
        self.publish(Arc::new(content.into()));
    }

    /// Append `content` to the end of a `TextView`.
    ///
    /// Views showing this content only wrap the last line again, and what was appended.
    pub fn append<S>(&self, content: S)
    where
        S: Into<StyledString>,
    {
        // This only clones the text if someone else holds it, such as a view that computed its
        // rows from it.
        self.content
            .update(|text| Arc::make_mut(&mut text.styled).append(content));
    }

    /// Returns a reference to the content.
    ///
    /// It doesn't change if the content changes later.
    pub fn get_content(&self) -> TextContentRef {
        TextContentRef {
            data: Arc::clone(&self.content.get().styled),
        }
    }

    /// Apply the given closure to the inner content, and bust the cache afterward.
    pub fn with_content<F, O>(&self, f: F) -> O
    where
        F: FnOnce(&mut StyledString) -> O,
    {
        self.content.update(|text| {
            text.replacements += 1;
            f(Arc::make_mut(&mut text.styled))
        })
    }

    // Replaces the content with `text`, unless it is equal. Returns the version of the content.
    //
    // Compared under the lock: reading the content would subscribe the screen being laid out or
    // drawn, which would then refresh at every change, even if no view shows this content.
    fn publish(&self, text: InnerContentType) -> Version {
        self.content.edit(|current| {
            // Equal text is not a change: don't invalidate every cached layout.
            if *current.styled == *text {
                return Edit::Unchanged;
            }
            *current = Arc::new(Text {
                styled: text,
                replacements: current.replacements + 1,
            });
            Edit::Changed
        })
    }

    fn snapshot(&self) -> Snapshot<Text> {
        self.content.snapshot()
    }

    fn version(&self) -> Version {
        self.content.version()
    }

    // See `Shared::untracked_version`.
    fn untracked_version(&self) -> Version {
        self.content.untracked_version()
    }

    // The length of the current content, in bytes.
    fn len(&self) -> usize {
        self.content.get().styled.source().len()
    }
}

/// A simple view showing a text.
///
/// The text can be given in three ways:
///
/// * Fixed: [`TextView::new`] (and [`set_content`](TextView::set_content) to
///   replace it from the view).
/// * Shared: a [`TextContent`] handle (see
///   [`new_with_content`](TextView::new_with_content)) lets any other code
///   update the text, possibly from another thread.
/// * Live: [`TextView::live`] takes a closure, re-evaluated on each screen
///   refresh, or a [`Shared`] or [`Derived`] value, for text computed from
///   application state.
///
/// A change of a [`TextContent`], or of a [`Shared`] value read by a live
/// view, refreshes the screen (see [`shared`](crate::utils::shared)).
///
/// # Examples
///
/// ```rust
/// # use cursive_core::Cursive;
/// # use cursive_core::views::TextView;
/// let mut siv = Cursive::new();
///
/// siv.add_layer(TextView::new("Hello world!"));
/// ```
pub struct TextView {
    // Possibly shared content
    content: TextContent,

    // The content `rows` were computed from (the shared content may have
    // changed since), and its version.
    snapshot: InnerContentType,
    snapshot_version: Option<Version>,
    // The replacement count of the content at `snapshot_version`.
    snapshot_replacements: u64,

    // Pre-computed rows for `snapshot`, based on the last view size.
    rows: Vec<Row>,

    // The width `rows` were computed for (`usize::MAX` without wrapping).
    rows_width: Option<usize>,

    // Whether some text was left out of `rows` (wider than a whole row).
    truncated: bool,

    // `snapshot_version` at the last `layout()`.
    laid_out_version: Option<Version>,

    // Sizes computed for `snapshot` at other widths (`(width, size)`), so
    // `required_size` can answer without wrapping the text again: parents
    // often ask for several widths during a single layout.
    sizes: Vec<(usize, Vec2)>,

    // Where the content comes from, if this view is live.
    source: Option<Source>,

    // Text alignment
    align: Align,

    // Default style for the text.
    //
    // Note that the text itself can be styled, which will override this.
    style: StyleType,

    // True if we can wrap long lines.
    wrap: bool,

    // Last requested width.
    //
    // Usually the longest row, but if a row had to be wrapped, it may be a bit larger.
    width: Option<usize>,
    // Selection?
    // selection: Option<Selection>,
}

// Where the content of a live `TextView` comes from.
struct Source {
    // Read at most once per layout pass, with no lock held.
    text: Box<dyn LiveText>,
    state: Mutex<SourceState>,
}

// The text of a live view, of any type that converts into a `StyledString`.
trait LiveText: Send + Sync {
    // Reads the text, and converts it unless `is_shown` says that the view shows its version.
    fn read(&self, is_shown: &dyn Fn(Version) -> bool) -> Reading;
}

// What a read of a live text gave.
enum Reading {
    // The text still has the version that the view shows.
    Shown,
    New {
        version: Version,
        text: StyledString,
    },
}

impl<C> LiveText for Derived<C>
where
    C: Into<StyledString> + Clone + Send + Sync + 'static,
{
    fn read(&self, is_shown: &dyn Fn(Version) -> bool) -> Reading {
        let snapshot = self.snapshot();
        let version = snapshot.version();
        if is_shown(version) {
            return Reading::Shown;
        }
        // Moved out when nothing else holds it, such as the result of a closure.
        let text = Arc::unwrap_or_clone(snapshot.into_value()).into();
        Reading::New { version, text }
    }
}

#[derive(Default)]
struct SourceState {
    // The layout pass the source was last read in (unset outside of any pass).
    read_in: Option<u64>,
    // What the source last published.
    published: Option<Published>,
}

// The versions of the source and of the content, just after the first was published to the
// second.
#[derive(Clone, Copy)]
struct Published {
    source: Version,
    content: Version,
}

impl Source {
    fn new<S, C>(source: S) -> Self
    where
        S: Into<Derived<C>>,
        C: Into<StyledString> + Clone + Send + Sync + 'static,
    {
        Source {
            text: Box::new(source.into()),
            state: Mutex::new(SourceState::default()),
        }
    }
}

// struct Selection {
//     segments: Vec<crate::utils::lines::spans::Segment>,
//     // dragging?
// }

impl TextView {
    /// Creates a new TextView with the given content.
    pub fn new<S>(content: S) -> Self
    where
        S: Into<StyledString>,
    {
        Self::new_with_content(TextContent::new(content))
    }

    /// Convenient function to create a TextView by parsing the given content as cursup.
    ///
    /// Shortcut for `TextView::new(cursup::parse(content))`.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cursive_core::views::TextView;
    /// let view = TextView::cursup("/red+bold{warning}");
    /// ```
    pub fn cursup<S>(content: S) -> Self
    where
        S: Into<String>,
    {
        Self::new(crate::utils::markup::cursup::parse(content))
    }

    /// Creates a new TextView using the given `TextContent`.
    ///
    /// If you kept a clone of the given content, you'll be able to update it
    /// remotely.
    ///
    /// # Examples
    ///
    /// ```rust
    /// # use cursive_core::views::{TextView, TextContent};
    /// let mut content = TextContent::new("content");
    /// let view = TextView::new_with_content(content.clone());
    ///
    /// // Later, possibly in a different thread
    /// content.set_content("new content");
    /// assert!(view.get_content().source().contains("new"));
    /// ```
    pub fn new_with_content(content: TextContent) -> Self {
        TextView {
            content,
            style: StyleType::default(),
            snapshot: Arc::default(),
            snapshot_version: None,
            snapshot_replacements: 0,
            rows: Vec::new(),
            rows_width: None,
            truncated: false,
            laid_out_version: None,
            sizes: Vec::new(),
            source: None,
            wrap: true,
            align: Align::top_left(),
            width: None,
        }
    }

    /// Creates a new empty `TextView`.
    pub fn empty() -> Self {
        TextView::new("")
    }

    /// Creates a text view following `source`: a closure returning the text,
    /// re-evaluated on each refresh, or a [`Shared`] or [`Derived`] value, or
    /// a reference to one (see the [conversions](Derived#conversions)).
    ///
    /// `C` is the type of the text: anything that converts into a
    /// [`StyledString`], such as a `String` or a `&'static str`.
    ///
    /// The text follows state that changes from anywhere (a [`Shared`]
    /// value, a mutex-protected struct, ...) without having to push a new
    /// string to a [`TextContent`] each time. It is shown like any other
    /// `TextView` text: same wrapping, alignment and styling, and styled
    /// content keeps its styles. A text equal to the previous one changes
    /// nothing: the view keeps its layout.
    ///
    /// # When the content is read
    ///
    /// The source is read at most once per layout pass, which is once per
    /// screen refresh, or twice when the screen is laid out again (see
    /// [`set_content`](Self::set_content)): the first time that a parent asks
    /// this view for its layout key, whether it needs a relayout, its size,
    /// or lays it out. The result is kept until the next pass, so the text
    /// that is drawn is the text that was measured, and parents see a
    /// consistent size for the whole pass. If the text is different from last
    /// time, the layout key changes, so containers that cache sizes (such as
    /// [`LinearLayout`](crate::views::LinearLayout)) measure it again. If it
    /// is equal, nothing is touched.
    ///
    /// The source is never read while drawing, and not when the view is
    /// created: a live view is empty until its first layout.
    ///
    /// Refreshes happen after events and callbacks, when a [`Shared`] value
    /// read by the closure (or that the `Derived` value comes from) changes,
    /// and every frame when [`Cursive::set_fps`](crate::Cursive::set_fps) is
    /// set: set it if the closure reads other state that can change without
    /// any event.
    ///
    /// Calling the view's methods directly, outside of a refresh (for example
    /// in a test, or from a view that lays out its child by itself), is not
    /// part of a layout pass: every such call may read the source again.
    ///
    /// The closure runs on the UI thread, in the middle of the layout:
    ///
    /// * It must be fast.
    /// * It must not call back into [`Cursive`](crate::Cursive).
    /// * Locking a mutex that the UI thread already holds will deadlock.
    ///
    /// A closure, or a [`Derived::from_fn`] value, runs at each read, once
    /// for each view that follows it. The function of a [`map`](Derived::map)
    /// only runs again after a change, and only for the first view that reads
    /// it. Each view then copies the result into its own text.
    ///
    /// # Changing the content by other means
    ///
    /// Setting the content from the view ([`set_content`](Self::set_content),
    /// [`content`](Self::content) or [`append`](Self::append)) stops using the
    /// source: the view becomes a normal one again, and keeps the content it
    /// was given. See also [`clear_source`](Self::clear_source).
    ///
    /// A change made through a shared [`TextContent`] handle (from
    /// [`get_shared_content`](Self::get_shared_content), or another view
    /// sharing the content) can't know about the source: it is overwritten
    /// at the next refresh. Reading through such a handle works, and sees
    /// what the source produced.
    ///
    /// A live view can't be built from a config file (there is no blueprint
    /// for closures).
    ///
    /// # Examples
    ///
    /// ```rust
    /// use cursive_core::align::HAlign;
    /// use cursive_core::utils::shared::Shared;
    /// use cursive_core::views::TextView;
    ///
    /// let requests = Shared::new(0);
    ///
    /// let view = TextView::live({
    ///     let requests = requests.clone();
    ///     move || format!("{} requests", requests.get())
    /// })
    /// .h_align(HAlign::Right);
    ///
    /// // Later, from anywhere: the screen shows the new value shortly after.
    /// requests.update(|r| *r += 1);
    /// ```
    ///
    /// With a `Shared` value, or a `Derived` one:
    ///
    /// ```rust
    /// use cursive_core::utils::markup::cursup;
    /// use cursive_core::utils::shared::Shared;
    /// use cursive_core::views::TextView;
    ///
    /// let status = Shared::new(String::from("Connecting"));
    /// let view = TextView::live(&status);
    ///
    /// let markup = Shared::new(String::from("/red{alert}"));
    /// let view = TextView::live(markup.map(|m| cursup::parse(m.as_str())));
    /// ```
    pub fn live<S, C>(source: S) -> Self
    where
        S: Into<Derived<C>>,
        C: Into<StyledString> + Clone + Send + Sync + 'static,
    {
        Self::empty().source(source)
    }

    /// Sets the closure, or the [`Shared`] or [`Derived`] value, that this
    /// view takes its content from.
    ///
    /// The view becomes live, from its next layout: see
    /// [`live`](Self::live) for when the source is read, what it must not
    /// do, and how other ways of changing the content interact with it.
    /// Replaces any previous source. The current content stays until the
    /// source is first read.
    ///
    /// If this view shares its content (see
    /// [`new_with_content`](Self::new_with_content)), the source writes into
    /// the shared content, so the other views sharing it follow, in the
    /// same refresh: when the ones laid out before this view read the
    /// content, the screen is laid out once more before it is drawn.
    pub fn set_source<S, C>(&mut self, source: S)
    where
        S: Into<Derived<C>>,
        C: Into<StyledString> + Clone + Send + Sync + 'static,
    {
        self.source = Some(Source::new(source));
    }

    /// Sets the closure, or the [`Shared`] or [`Derived`] value, that this
    /// view takes its content from.
    ///
    /// Chainable variant of [`set_source`](Self::set_source).
    #[must_use]
    pub fn source<S, C>(self, source: S) -> Self
    where
        S: Into<Derived<C>>,
        C: Into<StyledString> + Clone + Send + Sync + 'static,
    {
        self.with(|s| s.set_source(source))
    }

    /// Stops updating the content from its source.
    ///
    /// The current content stays. Does nothing on a view that isn't live.
    pub fn clear_source(&mut self) {
        self.source = None;
    }

    /// Whether this view takes its content from a source (see [`live`](Self::live)).
    pub fn is_live(&self) -> bool {
        self.source.is_some()
    }

    // Reads the source unless it was already read during this layout pass,
    // and publishes the result if it changed (which changes the layout key).
    //
    // Does nothing for a view without a source.
    fn refresh(&self) {
        let Some(source) = &self.source else {
            return;
        };

        let pass = current_pass();
        let published = {
            let mut state = source.state.lock();
            if pass.is_some() && state.read_in == pass {
                return;
            }
            state.read_in = pass;
            state.published
        };

        // Unlocked: the source may run a closure, which may use this view.
        let reading = source.text.read(&|version| {
            published.is_some_and(|published| {
                published.source == version
                    // Unless the content changed since, through a shared handle: checked once the
                    // source is read, which may change it. Not a read of the content, which would
                    // make the view a reader that its own write leaves out of date, and the
                    // screen would be laid out again.
                    && published.content == self.content.untracked_version()
            })
        });
        let Reading::New { version, text } = reading else {
            return;
        };
        let content = self.content.publish(Arc::new(text));
        source.state.lock().published = Some(Published {
            source: version,
            content,
        });
    }

    /// Sets the effect for the entire content.
    #[deprecated(since = "0.16.0", note = "Use `set_style()` instead.")]
    pub fn set_effect(&mut self, effect: Effect) {
        self.set_style(effect);
    }

    /// Sets the style for the content.
    pub fn set_style<S: Into<StyleType>>(&mut self, style: S) {
        self.style = style.into();
    }

    /// Sets the effect for the entire content.
    ///
    /// Chainable variant.
    #[deprecated(since = "0.16.0", note = "Use `style()` instead.")]
    #[must_use]
    pub fn effect(self, effect: Effect) -> Self {
        self.style(effect)
    }

    /// Sets the style for the entire content.
    ///
    /// Chainable variant.
    #[must_use]
    pub fn style<S: Into<StyleType>>(self, style: S) -> Self {
        self.with(|s| s.set_style(style))
    }

    /// Disables content wrap for this view.
    ///
    /// This may be useful if you want horizontal scrolling.
    #[must_use]
    pub fn no_wrap(self) -> Self {
        self.with(|s| s.set_content_wrap(false))
    }

    /// Controls content wrap for this view.
    ///
    /// If `true` (the default), text will wrap long lines when needed.
    pub fn set_content_wrap(&mut self, wrap: bool) {
        if wrap != self.wrap {
            self.wrap = wrap;
            self.rows_width = None;
            self.sizes.clear();
            self.laid_out_version = None;
        }
    }

    /// Sets the horizontal alignment for this view.
    #[must_use]
    pub fn h_align(mut self, h: HAlign) -> Self {
        self.align.h = h;

        self
    }

    /// Sets the vertical alignment for this view.
    #[must_use]
    pub fn v_align(mut self, v: VAlign) -> Self {
        self.align.v = v;

        self
    }

    /// Sets the alignment for this view.
    #[must_use]
    pub fn align(mut self, a: Align) -> Self {
        self.align = a;

        self
    }

    /// Center the text horizontally and vertically inside the view.
    #[must_use]
    pub fn center(mut self) -> Self {
        self.align = Align::center();
        self
    }

    /// Replace the text in this view.
    ///
    /// On a [live](Self::live) view, this stops using the source: the given
    /// content stays.
    ///
    /// Chainable variant.
    #[must_use]
    pub fn content<S>(self, content: S) -> Self
    where
        S: Into<StyledString>,
    {
        self.with(|s| s.set_content(content))
    }

    /// Replace the text in this view.
    ///
    /// On a [live](Self::live) view, this stops using the source: the given
    /// content stays.
    ///
    /// During a layout (from the `layout` of a parent view), this doesn't
    /// refresh the screen again. If a view read the content earlier in the
    /// same layout, such as this view when its parent measured it, the screen
    /// is laid out a second time before it is drawn: a parent setting a
    /// different text at each layout lays the screen out twice per refresh.
    pub fn set_content<S>(&mut self, content: S)
    where
        S: Into<StyledString>,
    {
        self.source = None;
        self.content.set_content(content);
    }

    /// Append `content` to the end of a `TextView`.
    ///
    /// On a [live](Self::live) view, this stops using the source: the
    /// resulting content stays.
    pub fn append<S>(&mut self, content: S)
    where
        S: Into<StyledString>,
    {
        self.source = None;
        self.content.append(content);
    }

    /// Returns the current text in this view.
    pub fn get_content(&self) -> TextContentRef {
        self.content.get_content()
    }

    /// Returns a shared reference to the content, allowing content mutation.
    pub fn get_shared_content(&mut self) -> TextContent {
        // We take &mut here without really needing it,
        // because it sort of "makes sense".
        self.content.clone()
    }

    // This must be non-destructive, as it may be called
    // multiple times during layout.
    // The width text is wrapped at, for the given view size.
    fn wrap_width(&self, size: Vec2) -> usize {
        if self.wrap { size.x } else { usize::MAX }
    }

    // Catches up with the shared content, dropping anything computed for
    // an older version.
    fn update_snapshot(&mut self) {
        let snapshot = self.content.snapshot();
        let version = snapshot.version();
        let content = snapshot.into_value();
        if Some(version) != self.snapshot_version {
            // If text was only appended since, most rows are still valid.
            match self.rows_width {
                Some(width)
                    if width > 0
                        && !self.truncated
                        && content.replacements == self.snapshot_replacements =>
                {
                    self.append_rows(&content, width);
                }
                _ => self.rows_width = None,
            }
            // Not the whole `Text`: appending to the content then only copies the text.
            self.snapshot = Arc::clone(&content.styled);
            self.snapshot_version = Some(version);
            self.snapshot_replacements = content.replacements;
            self.sizes.clear();
        }
    }

    // Updates `rows` (computed for `self.snapshot` at `width`) for `content`,
    // which is `self.snapshot` with some text appended.
    //
    // Rows of a line only depend on that line: only the last line of the
    // snapshot (which may continue in `content`) and what follows need to be
    // wrapped again.
    fn append_rows(&mut self, content: &Text, width: usize) {
        let (span, offset) = last_line_start(&self.snapshot);
        let old_rows = LinesIterator::new_at(self.snapshot.as_ref(), width, span, offset).count();
        self.rows.truncate(self.rows.len().saturating_sub(old_rows));

        let mut lines = LinesIterator::new_at(content.styled.as_ref(), width, span, offset);
        self.rows.extend(lines.by_ref());
        self.truncated = lines.is_truncated();
        self.update_width(width);
    }

    // Sets `self.width` for `rows` computed at `width`.
    fn update_width(&mut self, width: usize) {
        self.width = if self.truncated || self.rows.iter().any(|row| row.is_wrapped) {
            // If any rows are wrapped (or some text didn't even fit), then
            // require the full width.
            Some(width)
        } else {
            self.rows.iter().map(|row| row.width).max()
        };
    }

    fn compute_rows(&mut self, size: Vec2) {
        let width = self.wrap_width(size);
        self.update_snapshot();

        if self.rows_fit(width) {
            return;
        }

        self.rows_width = Some(width);
        if width == 0 {
            // Nothing fits.
            self.rows.clear();
            self.width = None;
            self.truncated = false;
            return;
        }

        let mut lines = LinesIterator::new(self.snapshot.as_ref(), width);
        self.rows = lines.by_ref().collect();
        self.truncated = lines.is_truncated();
        self.update_width(width);

        const SIZES_CAP: usize = 8;
        if self.sizes.len() == SIZES_CAP {
            self.sizes.remove(0);
        }
        self.sizes.push((width, self.current_size()));
    }

    fn current_size(&self) -> Vec2 {
        Vec2::new(self.width.unwrap_or(0), self.rows.len())
    }

    // The size for `width`, if we can tell without wrapping the text again.
    fn known_size(&self, width: usize) -> Option<Vec2> {
        if self.rows_fit(width) {
            return Some(self.current_size());
        }
        self.sizes
            .iter()
            .find(|&&(w, size)| fits(w, size.x, width))
            .map(|&(_, size)| size)
    }

    // Are `rows` what `width` would give?
    fn rows_fit(&self, width: usize) -> bool {
        self.rows_width
            .is_some_and(|w| fits(w, self.width.unwrap_or(0), width))
    }
}

// Where the last line of `text` starts: (span, byte offset in that span).
//
// That's right after its last line break, skipping empty spans (as iterating
// over the whole text would).
fn last_line_start(text: &StyledString) -> (usize, usize) {
    let spans = text.spans_raw();
    let span_text = |i: usize| spans[i].content.resolve(text.source());

    let Some((mut span, mut offset)) = (0..spans.len())
        .rev()
        .find_map(|i| span_text(i).rfind('\n').map(|pos| (i, pos + 1)))
    else {
        return (0, 0);
    };
    while span < spans.len() && offset >= span_text(span).len() {
        span += 1;
        offset = 0;
    }
    (span, offset)
}

// Is what was computed at width `computed` (using `used` of it) also what
// `width` would give?
//
// For the same width, or when it didn't use all the width it had (so nothing
// was wrapped) and `width` still holds it. Not when it used exactly all of
// it: a trailing space may have been dropped without the row counting as
// wrapped. Never for width 0 either, where nothing is shown at all.
fn fits(computed: usize, used: usize, width: usize) -> bool {
    computed == width || (width > 0 && used < computed && used <= width)
}

impl View for TextView {
    fn draw(&self, printer: &Printer) {
        let h = self.rows.len();
        // If the content is smaller than the view, align it somewhere.
        let offset = self.align.v.get_offset(h, printer.size.y);
        let printer = &printer.offset((0, offset));

        printer.with_style(self.style, |printer| {
            for (y, row) in self
                .rows
                .iter()
                .enumerate()
                .skip(printer.content_offset.y)
                .take(printer.output_size.y)
            {
                let l = row.width;
                let mut x = self.align.h.get_offset(l, printer.size.x);

                for span in row.resolve_stream(self.snapshot.as_ref()) {
                    printer.with_style(*span.attr, |printer| {
                        printer.print((x, y), span.content);
                        x += span.content.width();
                    });
                }
            }
        });
    }

    fn needs_relayout(&self) -> bool {
        self.refresh();
        self.laid_out_version != Some(self.content.version())
    }

    fn layout_key(&self) -> u64 {
        self.refresh();
        combine_layout_key(
            layout_key_seed::<Self>(),
            &(self.content.version(), self.wrap),
        )
    }

    fn required_size(&mut self, size: Vec2) -> Vec2 {
        self.refresh();
        let width = self.wrap_width(size);
        if width == 0 {
            // No room at all: we'd need at least one column, and at most one
            // row per byte (each row at width 1 holds at least one).
            // (Without updating the snapshot: `rows` must stay in sync with
            // it, and there are none to compute here.)
            let len = self.content.len();
            return Vec2::new(usize::from(len > 0), len);
        }
        self.update_snapshot();
        if let Some(size) = self.known_size(width) {
            return size;
        }

        self.compute_rows(size);
        self.current_size()
    }

    fn layout(&mut self, size: Vec2) {
        self.refresh();
        // Compute the text rows.
        self.compute_rows(size);
        self.laid_out_version = self.snapshot_version;
    }
}

// Need: a name, a base (potential dependencies), setters
#[crate::blueprint(TextView::empty())]
enum Blueprint {
    // We accept `TextView` without even a body
    Empty,

    // Inline content
    Content(StyledString),

    // Full object with optional content field
    // This is also used to add a `with` block
    Object { content: Option<StyledString> },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::Backend;
    use crate::buffer::PrintBuffer;
    use crate::event::{Event, Key};
    use crate::style::Style;
    use crate::theme::Theme;
    use crate::view::layout_pass::in_layout_pass;
    use crate::views::{Dialog, LinearLayout, ResizedView, ScrollView};
    use crate::{Cursive, CursiveRunner};
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A closure returning `text`, which can be changed, and a call counter.
    struct Probe {
        text: Arc<Mutex<StyledString>>,
        calls: Arc<AtomicUsize>,
    }

    impl Probe {
        fn new(text: &str) -> Self {
            Probe {
                text: Arc::new(Mutex::new(StyledString::plain(text))),
                calls: Arc::new(AtomicUsize::new(0)),
            }
        }

        fn set(&self, text: impl Into<StyledString>) {
            *self.text.lock() = text.into();
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }

        fn view(&self) -> TextView {
            let text = Arc::clone(&self.text);
            let calls = Arc::clone(&self.calls);
            TextView::live(move || {
                calls.fetch_add(1, Ordering::SeqCst);
                text.lock().clone()
            })
        }
    }

    fn buffer(size: Vec2) -> RefCell<PrintBuffer> {
        let mut buffer = PrintBuffer::new();
        buffer.resize(size);
        RefCell::new(buffer)
    }

    /// Draws the view and returns the buffer.
    fn draw(view: &dyn View, size: Vec2) -> RefCell<PrintBuffer> {
        let buffer = buffer(size);
        view.draw(&Printer::new(size, &Theme::retro(), &buffer));
        buffer
    }

    /// The lines of text, with `.` for the cells that were not printed.
    fn lines(buffer: &RefCell<PrintBuffer>) -> Vec<String> {
        let buffer = buffer.borrow();
        let size = buffer.size();
        (0..size.y)
            .map(|y| {
                (0..size.x)
                    .map(|x| match buffer.cell_text(Vec2::new(x, y)) {
                        None | Some("") | Some(" ") => ".",
                        Some(text) => text,
                    })
                    .collect()
            })
            .collect()
    }

    /// One frame as `Cursive` does it: a pass around the layout, then draw.
    fn frame(view: &mut dyn View, size: Vec2) -> Vec<String> {
        in_layout_pass(|| {
            let wanted = view.required_size(size);
            view.layout(Vec2::min(wanted, size));
        });
        lines(&draw(view, size))
    }

    #[test]
    fn writing_a_content_that_no_view_reads_does_not_refresh() {
        // Writes a new text at each layout, which no view shows.
        struct Writer {
            content: TextContent,
            layouts: usize,
        }

        impl View for Writer {
            fn draw(&self, _: &Printer) {}

            fn layout(&mut self, _: Vec2) {
                self.layouts += 1;
                self.content.set_content(self.layouts.to_string());
            }
        }

        let content = TextContent::new("");
        let mut siv = crate::Cursive::new();
        siv.add_layer(Writer {
            content: content.clone(),
            layouts: 0,
        });
        siv.layout(Vec2::new(10, 5));
        assert!(!siv.take_shared_changes());

        // Nothing shows it.
        content.set_content("elsewhere");
        assert!(!siv.take_shared_changes());
    }

    #[test]
    fn a_view_laid_out_before_a_live_view_sharing_its_content_shows_its_text() {
        let status = Shared::new("offline");
        let content = TextContent::new("");
        let mut siv = Cursive::new();
        // The layers are laid out from the back.
        siv.add_fullscreen_layer(TextView::new_with_content(content.clone()));
        siv.add_layer(TextView::new_with_content(content).source(status.map(|s| s.to_string())));
        let size = Vec2::new(12, 5);
        let first_row = |siv: &mut Cursive| {
            siv.layout(size);
            let printed = buffer(size);
            siv.draw(&printed);
            lines(&printed).swap_remove(0)
        };
        assert_eq!(first_row(&mut siv), "offline.....");
        siv.take_shared_changes();

        status.set("online");
        assert!(siv.take_shared_changes());
        assert_eq!(first_row(&mut siv), "online......");
        assert!(!siv.take_shared_changes());
    }

    #[test]
    fn a_live_view_showing_a_new_value_lays_the_screen_out_once() {
        let status = Shared::new("offline");
        // Counts the layout passes.
        let probe = Probe::new("");
        let mut siv = Cursive::new();
        siv.add_layer(
            LinearLayout::vertical()
                .child(probe.view())
                .child(TextView::live(status.map(|s| s.to_string()))),
        );
        let size = Vec2::new(12, 5);
        siv.layout(size);

        status.set("online");
        let before = probe.calls();
        siv.layout(size);
        assert_eq!(probe.calls() - before, 1);
    }

    #[test]
    fn a_handle_writing_the_content_of_a_live_view_lays_the_screen_out_once() {
        let status = Shared::new("offline");
        let content = TextContent::new("");
        // Counts the layout passes.
        let probe = Probe::new("");
        let mut siv = Cursive::new();
        siv.add_layer(LinearLayout::vertical().child(probe.view()).child(
            TextView::new_with_content(content.clone()).source(status.map(|s| s.to_string())),
        ));
        let size = Vec2::new(12, 5);
        siv.layout(size);

        // Overwritten by the source at the next refresh.
        content.set_content("other");
        let before = probe.calls();
        siv.layout(size);
        assert_eq!(probe.calls() - before, 1);
    }

    #[test]
    fn live_follows_the_closure_between_frames() {
        let probe = Probe::new("one");
        let mut view = probe.view();
        let size = Vec2::new(5, 1);

        assert_eq!(frame(&mut view, size), ["one.."]);
        probe.set("three");
        assert_eq!(frame(&mut view, size), ["three"]);
        probe.set("2");
        assert_eq!(frame(&mut view, size), ["2...."]);
    }

    #[test]
    fn live_size_follows_the_content() {
        let probe = Probe::new("ab");
        let mut view = probe.view();
        let max = Vec2::new(10, 10);

        let size = in_layout_pass(|| view.required_size(max));
        assert_eq!(size, Vec2::new(2, 1));

        probe.set("abcdef");
        let size = in_layout_pass(|| view.required_size(max));
        assert_eq!(size, Vec2::new(6, 1));

        probe.set("ab\ncd\nefg");
        let size = in_layout_pass(|| view.required_size(max));
        assert_eq!(size, Vec2::new(3, 3));

        // It wraps like a TextView.
        probe.set("aaaa bbbb");
        let size = in_layout_pass(|| view.required_size(Vec2::new(5, 10)));
        assert_eq!(size, Vec2::new(5, 2));
    }

    #[test]
    fn live_styled_content_keeps_its_styles() {
        let probe = Probe::new("");
        let mut styled = StyledString::plain("a");
        styled.append_styled("b", Effect::Bold);
        probe.set(styled);
        let mut view = probe.view();

        let size = Vec2::new(2, 1);
        frame(&mut view, size);
        let buffer = draw(&view, size);
        let buffer = buffer.borrow();
        let plain = buffer.cell_style(Vec2::new(0, 0)).unwrap();
        let bold = buffer.cell_style(Vec2::new(1, 0)).unwrap();
        assert!(!plain.effects.contains(Effect::Bold));
        assert!(bold.effects.contains(Effect::Bold));
    }

    #[test]
    fn live_view_style_applies() {
        let probe = Probe::new("a");
        let mut view = probe.view().style(Style::from(Effect::Bold));
        let size = Vec2::new(1, 1);
        frame(&mut view, size);
        let buffer = draw(&view, size);
        let style = buffer.borrow().cell_style(Vec2::new(0, 0)).unwrap();
        assert!(style.effects.contains(Effect::Bold));
    }

    #[test]
    fn live_alignment() {
        let probe = Probe::new("ab");
        let mut view = probe.view().h_align(HAlign::Right);
        assert_eq!(frame(&mut view, Vec2::new(5, 1)), ["...ab"]);

        let mut view = probe.view().center();
        assert_eq!(frame(&mut view, Vec2::new(4, 3)), ["....", ".ab.", "...."]);

        let mut view = probe.view().align(Align::bot_right());
        assert_eq!(frame(&mut view, Vec2::new(3, 2)), ["...", ".ab"]);

        let mut view = probe.view().v_align(VAlign::Bottom);
        assert_eq!(frame(&mut view, Vec2::new(2, 2)), ["..", "ab"]);
    }

    #[test]
    fn live_wrapping_and_no_wrap() {
        let probe = Probe::new("aaa bbb");

        let mut view = probe.view();
        assert_eq!(frame(&mut view, Vec2::new(3, 2)), ["aaa", "bbb"]);

        let mut view = probe.view().no_wrap();
        assert_eq!(
            in_layout_pass(|| view.required_size(Vec2::new(3, 2))),
            Vec2::new(7, 1)
        );
        assert_eq!(frame(&mut view, Vec2::new(3, 2)), ["aaa", "..."]);

        let mut view = probe.view();
        view.set_content_wrap(false);
        assert_eq!(
            in_layout_pass(|| view.required_size(Vec2::new(3, 2))),
            Vec2::new(7, 1)
        );
    }

    #[test]
    fn live_one_call_per_layout_pass() {
        let probe = Probe::new("hello");
        let mut view = probe.view();
        let size = Vec2::new(10, 2);

        // Creating the view and drawing it don't run the closure.
        assert_eq!(probe.calls(), 0);

        // One pass, however many probes: a single call.
        in_layout_pass(|| {
            view.needs_relayout();
            view.layout_key();
            view.required_size(size);
            view.required_size(Vec2::new(3, 2));
            view.required_size(size);
            view.layout(Vec2::new(5, 1));
            view.layout_key();
        });
        assert_eq!(probe.calls(), 1);

        draw(&view, size);
        draw(&view, size);
        assert_eq!(probe.calls(), 1);

        // Nested passes are the same pass.
        in_layout_pass(|| {
            in_layout_pass(|| view.required_size(size));
            view.layout(size);
        });
        assert_eq!(probe.calls(), 2);

        // A whole frame is one call too.
        frame(&mut view, size);
        assert_eq!(probe.calls(), 3);
    }

    #[test]
    fn live_draw_shows_what_was_laid_out() {
        let probe = Probe::new("old");
        let mut view = probe.view();
        let size = Vec2::new(3, 1);
        frame(&mut view, size);

        // Changed after the layout: not seen until the next one.
        probe.set("new");
        assert_eq!(lines(&draw(&view, size)), ["old"]);
        assert_eq!(probe.calls(), 1);
        assert_eq!(frame(&mut view, size), ["new"]);
    }

    #[test]
    fn live_same_text_keeps_the_layout_key() {
        let probe = Probe::new("same");
        let view = probe.view();
        let first = in_layout_pass(|| view.layout_key());
        let second = in_layout_pass(|| view.layout_key());
        assert_eq!(first, second);

        probe.set("different");
        let third = in_layout_pass(|| view.layout_key());
        assert_ne!(first, third);
    }

    #[test]
    fn live_inside_a_linear_layout() {
        let probe = Probe::new("a");
        let mut layout =
            LinearLayout::vertical()
                .child(probe.view())
                .child(ResizedView::with_fixed_size(
                    (4, 1),
                    crate::views::DummyView,
                ));
        let size = Vec2::new(4, 6);

        let frame = |layout: &mut LinearLayout| {
            in_layout_pass(|| {
                let wanted = layout.required_size(size);
                layout.layout(wanted);
                wanted
            })
        };

        let wanted = frame(&mut layout);
        assert_eq!(wanted, Vec2::new(4, 2));
        assert_eq!(
            lines(&draw(&layout, wanted))[..1],
            ["a..."].map(String::from)
        );

        // More lines, then still more, then shorter again: the layout and
        // its cached sizes follow each time.
        for (text, rows, first) in [
            ("a\nb\nc", 4, "a..."),
            ("a\nb\nc\nd\ne", 6, "a..."),
            ("zzzz", 2, "zzzz"),
            ("z", 2, "z..."),
        ] {
            probe.set(text);
            let wanted = frame(&mut layout);
            assert_eq!(wanted, Vec2::new(4, rows), "{text:?}");
            let drawn = lines(&draw(&layout, wanted));
            assert_eq!(drawn[0], first, "{text:?}");
            assert_eq!(drawn.len(), rows);
            assert_eq!(drawn.iter().filter(|l| *l != "....").count(), rows - 1);
        }

        // One closure call per frame, through all the layout's probing.
        assert_eq!(probe.calls(), 5);
    }

    #[test]
    fn live_inside_a_resized_view_and_horizontal_layout() {
        let probe = Probe::new("ab");
        let mut layout = LinearLayout::horizontal()
            .child(ResizedView::with_min_width(3, probe.view()))
            .child(TextView::new("|"));
        let size = Vec2::new(20, 3);

        for (text, width) in [("ab", 4), ("abcdef", 7), ("abcdefghij", 11), ("x", 4)] {
            probe.set(text);
            let wanted = in_layout_pass(|| {
                let wanted = layout.required_size(size);
                layout.layout(wanted);
                wanted
            });
            assert_eq!(wanted.x, width, "{text:?}");
            let drawn = lines(&draw(&layout, wanted));
            let expected: String = format!("{:.<w$}|", text, w = width - 1);
            assert_eq!(drawn[0], expected, "{text:?}");
        }
    }

    // A backend recording what is printed, to run a real `Cursive`.
    struct Recorder {
        size: Vec2,
        printed: Arc<Mutex<String>>,
    }

    impl Backend for Recorder {
        fn name(&self) -> &str {
            "Recorder"
        }
        fn screen_size(&self) -> Vec2 {
            self.size
        }
        fn poll_event(&mut self) -> Option<crate::event::Event> {
            None
        }
        fn set_title(&mut self, _: String) {}
        fn refresh(&mut self) {}
        fn has_colors(&self) -> bool {
            false
        }
        fn move_to(&self, _: Vec2) {}
        fn print(&self, text: &str) {
            self.printed.lock().push_str(text);
        }
        fn clear(&self, _: crate::style::Color) {}
        fn set_color(&self, colors: crate::style::ColorPair) -> crate::style::ColorPair {
            colors
        }
        fn set_effect(&self, _: crate::style::Effect) {}
        fn unset_effect(&self, _: crate::style::Effect) {}
    }

    #[test]
    fn live_end_to_end_with_cursive() {
        use crate::view::Resizable;

        let probe = Probe::new("first");
        let mut siv = Cursive::new();
        siv.add_layer(
            LinearLayout::vertical()
                .child(probe.view())
                .child(TextView::new("footer"))
                .fixed_width(10),
        );
        let printed = Arc::new(Mutex::new(String::new()));
        let mut runner = CursiveRunner::new(
            siv,
            Box::new(Recorder {
                size: Vec2::new(30, 12),
                printed: Arc::clone(&printed),
            }),
        );

        runner.refresh();
        assert_eq!(probe.calls(), 1);
        assert!(printed.lock().contains("first"));
        let first_height = runner.screen().layer_sizes()[0].y;

        // One closure call per refresh, and the new text is shown at once,
        // with a taller layer for the extra lines.
        printed.lock().clear();
        probe.set("second\nline two\nline three");
        runner.refresh();
        assert_eq!(probe.calls(), 2);
        let printed = printed.lock();
        assert!(printed.contains("second"), "{printed:?}");
        assert!(printed.contains("line three"), "{printed:?}");
        assert!(runner.screen().layer_sizes()[0].y > first_height);
    }

    #[test]
    fn set_content_clears_the_source() {
        let probe = Probe::new("live");
        let mut view = probe.view();
        let size = Vec2::new(8, 1);
        assert!(view.is_live());
        assert_eq!(frame(&mut view, size), ["live...."]);
        assert_eq!(probe.calls(), 1);

        view.set_content("manual");
        assert!(!view.is_live());
        probe.set("other");
        for _ in 0..3 {
            assert_eq!(frame(&mut view, size), ["manual.."]);
        }
        assert_eq!(probe.calls(), 1);

        // The chainable variant too.
        let view = probe.view().content("fixed");
        assert!(!view.is_live());
    }

    #[test]
    fn append_clears_the_source() {
        let probe = Probe::new("ab");
        let mut view = probe.view();
        let size = Vec2::new(8, 1);
        frame(&mut view, size);

        view.append("cd");
        assert!(!view.is_live());
        probe.set("zzz");
        for _ in 0..3 {
            assert_eq!(frame(&mut view, size), ["abcd...."]);
        }
        assert_eq!(probe.calls(), 1);
    }

    #[test]
    fn clear_source_keeps_the_last_content() {
        let probe = Probe::new("last");
        let mut view = probe.view();
        let size = Vec2::new(6, 1);
        frame(&mut view, size);
        probe.set("newer");

        view.clear_source();
        assert!(!view.is_live());
        for _ in 0..3 {
            assert_eq!(frame(&mut view, size), ["last.."]);
        }
        assert_eq!(probe.calls(), 1);

        // Nothing to clear on a plain view.
        view.clear_source();
        assert_eq!(frame(&mut view, size), ["last.."]);
    }

    #[test]
    fn set_source_makes_a_plain_view_live() {
        let probe = Probe::new("live");
        let mut view = TextView::new("plain");
        let size = Vec2::new(6, 1);
        assert!(!view.is_live());
        assert_eq!(frame(&mut view, size), ["plain."]);

        let text = Arc::clone(&probe.text);
        let calls = Arc::clone(&probe.calls);
        view.set_source(move || {
            calls.fetch_add(1, Ordering::SeqCst);
            text.lock().clone()
        });
        assert!(view.is_live());
        // Not evaluated until the next pass.
        assert_eq!(probe.calls(), 0);
        assert_eq!(frame(&mut view, size), ["live.."]);
        assert_eq!(probe.calls(), 1);
    }

    #[test]
    fn replacing_the_source_switches_closures() {
        let first = Probe::new("first");
        let second = Probe::new("second");
        let mut view = first.view();
        let size = Vec2::new(6, 1);
        assert_eq!(frame(&mut view, size), ["first."]);

        let text = Arc::clone(&second.text);
        let calls = Arc::clone(&second.calls);
        view.set_source(move || {
            calls.fetch_add(1, Ordering::SeqCst);
            text.lock().clone()
        });
        assert_eq!(frame(&mut view, size), ["second"]);
        first.set("changed");
        assert_eq!(frame(&mut view, size), ["second"]);
        assert_eq!(first.calls(), 1);
        assert_eq!(second.calls(), 2);

        // The chainable variant.
        let mut view = TextView::new("x").source(|| "y");
        assert_eq!(frame(&mut view, Vec2::new(1, 1)), ["y"]);
    }

    #[test]
    fn shared_content_change_is_overwritten() {
        let probe = Probe::new("closure");
        let mut view = probe.view();
        let handle = view.get_shared_content();
        let size = Vec2::new(7, 1);
        assert_eq!(frame(&mut view, size), ["closure"]);
        // The handle sees what the closure produced.
        assert_eq!(handle.get_content().source(), "closure");

        handle.set_content("handle");
        assert_eq!(frame(&mut view, size), ["closure"]);
        assert_eq!(handle.get_content().source(), "closure");
        assert!(view.is_live());
    }

    #[test]
    fn view_sharing_content_follows_the_live_one() {
        let probe = Probe::new("one");
        let content = TextContent::new("");
        let mut live = TextView::new_with_content(content.clone());
        let mut follower = TextView::new_with_content(content);
        let text = Arc::clone(&probe.text);
        live.set_source(move || text.lock().clone());
        let size = Vec2::new(5, 1);

        assert_eq!(frame(&mut follower, size), ["....."]);
        frame(&mut live, size);
        assert_eq!(frame(&mut follower, size), ["one.."]);
        probe.set("two");
        frame(&mut live, size);
        assert_eq!(frame(&mut follower, size), ["two.."]);
    }

    #[test]
    fn plain_view_never_runs_a_closure_or_changes_key() {
        let view = TextView::new("same");
        assert!(!view.is_live());
        let key = view.layout_key();
        assert_eq!(in_layout_pass(|| view.layout_key()), key);
        assert!(view.needs_relayout());
    }

    #[test]
    fn appended_rows_match_fresh_rows() {
        // Appending only wraps the last line again: after any sequence of
        // appends (and replacements), rows must be what wrapping everything
        // gives.
        use crate::style::Effect;
        use crate::utils::markup::StyledString;
        use crate::views::TextContent;

        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut rnd = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let pieces = [
            "a",
            "word ",
            " leading",
            "\n",
            "\n\n",
            "e\u{301}",
            "中文",
            "trailing  ",
            "",
            "longer text that wraps\n",
            "\u{200b}",
            "tab\tthere",
            "x",
        ];
        let random_text = |rnd: &mut dyn FnMut(usize) -> usize| {
            let mut text = StyledString::new();
            for _ in 0..rnd(4) {
                let piece = pieces[rnd(pieces.len())];
                if rnd(3) == 0 {
                    text.append_styled(piece, Effect::Bold);
                } else {
                    text.append_plain(piece);
                }
            }
            text
        };

        for _ in 0..300 {
            let content = TextContent::new(random_text(&mut rnd));
            let mut view = TextView::new_with_content(content.clone());
            for _ in 0..30 {
                match rnd(8) {
                    0 => content.set_content(random_text(&mut rnd)),
                    1 | 2 => {}
                    _ => content.append(random_text(&mut rnd)),
                }
                let size = Vec2::new(rnd(30), 5);
                if rnd(2) == 0 {
                    view.layout(size);
                }
                let mut fresh = TextView::new(content.get_content().clone());
                assert_eq!(view.required_size(size), fresh.required_size(size));
                view.layout(size);
                fresh.layout(size);
                assert_eq!(
                    view.rows,
                    fresh.rows,
                    "{:?}",
                    content.get_content().source()
                );
            }
        }
    }

    #[test]
    fn size_cache_stays_bounded() {
        let mut view = TextView::new("some text that wraps at many widths");
        for i in 0..5000 {
            view.required_size(Vec2::new(i % 300, 5));
            if i % 7 == 0 {
                view.layout(Vec2::new(i % 300, 5));
            }
            assert!(view.sizes.len() <= 8);
        }
    }

    #[test]
    fn zero_width_keeps_rows_in_sync() {
        // Rows must match the snapshot they were computed from (`draw` uses
        // both): asking for width 0 after a change must not replace one
        // without the other.
        let mut view = TextView::new("first");
        view.layout(Vec2::new(10, 5));
        let rows_version = view.snapshot_version;

        view.set_content("second, longer text");
        assert_eq!(view.required_size(Vec2::new(0, 5)).x, 1);
        assert_eq!(view.snapshot_version, rows_version);
    }

    #[test]
    fn zero_width_needs_a_column() {
        // Not "nothing": parents measuring their minimum size through
        // decorations reach width 0, and must not think the text is free.
        let size = TextView::new("abc def").required_size(Vec2::new(0, 5));
        assert_eq!(size.x, 1);
        assert!(size.y >= TextView::new("abc def").required_size(Vec2::new(1, 5)).y);
        assert_eq!(
            TextView::new("").required_size(Vec2::new(0, 5)),
            Vec2::zero()
        );
    }

    #[test]
    fn reused_rows_match_fresh_rows() {
        // A view measured at one width, then another, must answer like a
        // view measured at the second width directly: reusing rows across
        // widths must not change anything. Covers trailing spaces (dropped
        // when they don't fit, without counting as wrapped) and characters
        // wider than the whole line (left out).
        let words = [
            "a",
            "ab ",
            " ",
            "few words",
            "中",
            "中文字",
            "a中",
            "🦀",
            "e\u{301}",
            "\u{200b}",
            "日本 語",
            "x\n中",
            "",
        ];
        for a in words {
            for b in words {
                for c in words {
                    let text = format!("{a} {b}{c}");
                    for w0 in 0..14 {
                        let mut view = TextView::new(text.clone());
                        view.required_size(Vec2::new(w0, 10));
                        for w in 0..14 {
                            let fresh = TextView::new(text.clone()).required_size(Vec2::new(w, 10));
                            let reused = view.required_size(Vec2::new(w, 10));
                            assert_eq!(reused, fresh, "{text:?}: width {w0} then {w}");
                            // Go back, so the next width is also reached from `w0`.
                            view.required_size(Vec2::new(w0, 10));
                        }
                    }
                }
            }
        }
    }

    fn live_counting(calls: &Arc<AtomicUsize>, text: &Arc<Mutex<String>>) -> TextView {
        let calls = Arc::clone(calls);
        let text = Arc::clone(text);
        TextView::live(move || {
            calls.fetch_add(1, Ordering::SeqCst);
            text.lock().clone()
        })
    }

    #[test]
    fn live_one_call_per_refresh_in_a_dialog_with_a_scroll_view() {
        let calls = Arc::new(AtomicUsize::new(0));
        let text = Arc::new(Mutex::new(String::from(
            "one two three four five six seven",
        )));
        let mut siv = Cursive::new();
        siv.add_layer(
            Dialog::around(ScrollView::new(live_counting(&calls, &text)))
                .title("t")
                .button("Ok", |_| ()),
        );
        let printed = Arc::new(Mutex::new(String::new()));
        let mut runner = CursiveRunner::new(
            siv,
            Box::new(Recorder {
                size: Vec2::new(14, 6),
                printed: Arc::clone(&printed),
            }),
        );
        let mut per_refresh = Vec::new();
        for t in [
            "one two three four five six seven",
            "a\nb\nc\nd\ne\nf\ng\nh\ni\nj",
            "short",
            "short",
        ] {
            *text.lock() = t.to_string();
            let before = calls.load(Ordering::SeqCst);
            runner.refresh();
            per_refresh.push(calls.load(Ordering::SeqCst) - before);
        }
        // An event, then a refresh.
        let before = calls.load(Ordering::SeqCst);
        runner.on_event(Event::Key(Key::Down));
        let during_event = calls.load(Ordering::SeqCst) - before;
        runner.refresh();
        let after = calls.load(Ordering::SeqCst) - before;
        assert!(
            per_refresh.iter().all(|&n| n == 1),
            "calls per refresh {per_refresh:?}, during event {during_event}, event+refresh {after}"
        );
    }

    #[test]
    fn set_content_sticks_across_passes_on_a_shared_view() {
        let content = TextContent::new("shared");
        let mut a = TextView::new_with_content(content.clone());
        let b = TextView::new_with_content(content.clone());
        a.set_source(|| "live");
        in_layout_pass(|| {
            a.required_size(Vec2::new(10, 1));
            a.layout(Vec2::new(10, 1));
        });
        assert_eq!(b.get_content().source(), "live");
        a.set_content("manual");
        for _ in 0..3 {
            in_layout_pass(|| {
                a.required_size(Vec2::new(10, 1));
                a.layout(Vec2::new(10, 1));
            });
            assert_eq!(a.get_content().source(), "manual");
            assert_eq!(b.get_content().source(), "manual");
        }
    }

    #[test]
    fn live_in_a_horizontal_layout_is_called_once_per_pass() {
        // Closure count with a layout that probes children several times.
        let calls = Arc::new(AtomicUsize::new(0));
        let text = Arc::new(Mutex::new(String::from("aaa bbb ccc ddd eee")));
        let mut layout = LinearLayout::horizontal()
            .child(live_counting(&calls, &text))
            .child(live_counting(&calls, &text))
            .child(TextView::new("x"));
        for w in [4, 10, 20, 40] {
            let before = calls.load(Ordering::SeqCst);
            in_layout_pass(|| {
                let s = layout.required_size(Vec2::new(w, 10));
                layout.layout(s);
            });
            assert_eq!(calls.load(Ordering::SeqCst) - before, 2, "width {w}");
        }
    }

    #[test]
    fn live_view_follows_a_derived_value() {
        let markup = Shared::new(String::from("one"));
        let mut view = TextView::live(markup.map(|m| m.to_uppercase()));
        let size = Vec2::new(5, 1);
        assert!(view.is_live());

        assert_eq!(frame(&mut view, size), ["ONE.."]);
        // Unchanged: nothing to lay out again.
        assert!(!in_layout_pass(|| view.needs_relayout()));
        // Neither when the value changes, but not its text.
        markup.set(String::from("One"));
        assert!(!in_layout_pass(|| view.needs_relayout()));

        markup.set(String::from("three"));
        assert!(in_layout_pass(|| view.needs_relayout()));
        assert_eq!(frame(&mut view, size), ["THREE"]);

        // Setting the content from the view detaches it.
        view.set_content("own");
        markup.set(String::from("four"));
        assert_eq!(frame(&mut view, size), ["own.."]);
    }

    #[test]
    fn live_views_take_closures_shared_values_and_references() {
        let name = Shared::new(String::from("one"));
        let upper = name.map(|n| n.to_uppercase());
        let styled: Derived<StyledString> = name.map(|n| StyledString::plain(n.as_str()));
        let mut views = [
            TextView::live(name.clone()),
            TextView::live(&name),
            TextView::live(upper.clone()),
            TextView::live(&upper),
            TextView::live(styled),
            TextView::live({
                let name = name.clone();
                move || name.get().to_string()
            }),
            TextView::live(|| "two"),
            // The text type can be given, when the closure leaves it open.
            TextView::live::<_, String>({
                let name = name.clone();
                move || name.get().as_str().into()
            }),
        ];
        let size = Vec2::new(3, 1);
        name.set(String::from("two"));
        let frames: Vec<_> = views.iter_mut().map(|v| frame(v, size)).collect();
        assert_eq!(
            frames,
            [
                ["two"],
                ["two"],
                ["TWO"],
                ["TWO"],
                ["two"],
                ["two"],
                ["two"],
                ["two"]
            ]
        );
    }

    #[test]
    fn setting_the_same_content_is_not_a_change() {
        let content = TextContent::new("same");
        let version = content.version();
        content.set_content("same");
        assert_eq!(content.version(), version);
    }

    #[test]
    fn a_derived_source_overwrites_changes_made_through_a_handle() {
        let markup = Shared::new(String::from("one"));
        let mut view = TextView::live(markup.map(|m| m.to_uppercase()));
        let size = Vec2::new(5, 1);
        assert_eq!(frame(&mut view, size), ["ONE.."]);

        view.get_shared_content().set_content("other");
        assert_eq!(frame(&mut view, size), ["ONE.."]);
    }

    #[test]
    fn a_change_made_through_a_handle_while_the_source_is_read_is_overwritten() {
        use crate::utils::shared::Source;

        // Keeps its version, and changes the content of the view at each read, as another
        // thread could while the view reads it.
        struct WritesContent {
            content: TextContent,
            version: Version,
        }

        impl Source<String> for WritesContent {
            fn version(&self) -> Version {
                self.version
            }

            fn snapshot(&self) -> Snapshot<String> {
                self.content.set_content("other");
                Snapshot::new(Arc::new(String::from("live")), self.version)
            }
        }

        let content = TextContent::new("");
        let source = Derived::from_source(WritesContent {
            content: content.clone(),
            version: Version::new(),
        });
        let mut view = TextView::new_with_content(content).source(source);
        let size = Vec2::new(5, 1);
        assert_eq!(frame(&mut view, size), ["live."]);
        assert_eq!(frame(&mut view, size), ["live."]);
    }

    #[test]
    fn a_change_from_another_thread_refreshes_the_screen() {
        // Both a `Shared` value read by a live view and the `TextContent` API refresh it.
        let name = Shared::new(String::from("first"));
        let content = TextContent::new("other");
        let mut siv = Cursive::new();
        siv.add_layer(
            LinearLayout::vertical()
                .child(TextView::live({
                    let name = name.clone();
                    move || name.get().to_string()
                }))
                .child(TextView::new_with_content(content.clone())),
        );
        let printed = Arc::new(Mutex::new(String::new()));
        let mut runner = CursiveRunner::new(
            siv,
            Box::new(Recorder {
                size: Vec2::new(30, 12),
                printed: Arc::clone(&printed),
            }),
        );
        runner.refresh();
        assert!(printed.lock().contains("first"));

        let writer = name.clone();
        std::thread::spawn(move || writer.set(String::from("second")))
            .join()
            .unwrap();
        printed.lock().clear();
        runner.step();
        assert!(printed.lock().contains("second"));

        let writer = content.clone();
        std::thread::spawn(move || writer.set_content("changed"))
            .join()
            .unwrap();
        printed.lock().clear();
        runner.step();
        assert!(printed.lock().contains("changed"));
    }

    #[test]
    fn a_live_view_showing_new_text_on_every_refresh_does_not_refresh_again() {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut siv = Cursive::new();
        siv.add_layer(TextView::live({
            let calls = Arc::clone(&calls);
            move || calls.fetch_add(1, Ordering::Relaxed).to_string()
        }));
        for _ in 0..3 {
            siv.layout(Vec2::new(10, 5));
            assert!(!siv.take_shared_changes());
        }
        assert_eq!(calls.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn append_only_wraps_the_new_text() {
        // Logs append often: the rows wrapped before must be kept, not computed again.
        let content = TextContent::new("first line\nsecond");
        let mut view = TextView::new_with_content(content.clone());
        let size = Vec2::new(20, 5);
        frame(&mut view, size);

        content.append(" line\nthird");
        view.update_snapshot();
        assert_eq!(view.rows_width, Some(20));
        assert_eq!(
            frame(&mut view, size)[..3],
            [
                "first.line..........",
                "second.line.........",
                "third..............."
            ]
        );

        // Anything else wraps everything again.
        content.set_content("other\n");
        view.update_snapshot();
        assert_eq!(view.rows_width, None);

        frame(&mut view, size);
        content.with_content(|text| *text = StyledString::plain("other\nlonger"));
        view.update_snapshot();
        assert_eq!(view.rows_width, None);
    }

    #[test]
    fn live_views_sharing_a_content_settle_on_the_same_text() {
        let content = TextContent::new("");
        let views = [(); 2].map(|()| TextView::new_with_content(content.clone()).source(|| "same"));
        let keys = || in_layout_pass(|| views.each_ref().map(View::layout_key));
        let first = keys();
        assert_eq!(keys(), first);
    }

    #[test]
    fn a_live_closure_can_ask_for_the_layout_key_of_its_view() {
        let (done, finished) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let view = Arc::new_cyclic(|view: &std::sync::Weak<TextView>| {
                let view = view.clone();
                TextView::live(move || {
                    if let Some(view) = view.upgrade() {
                        view.layout_key();
                    }
                    "text"
                })
            });
            in_layout_pass(|| view.layout_key());
            done.send(()).unwrap();
        });
        assert!(
            finished
                .recv_timeout(std::time::Duration::from_secs(10))
                .is_ok()
        );
    }

    // A text whose conversion reads a `Shared` value.
    #[derive(Clone)]
    struct Greeting(crate::utils::shared::Shared<String>);

    impl From<Greeting> for StyledString {
        fn from(greeting: Greeting) -> Self {
            StyledString::plain(format!("{}!", greeting.0.get()))
        }
    }

    #[test]
    fn a_live_text_can_read_shared_values_when_converted() {
        let name = crate::utils::shared::Shared::new(String::from("Al"));
        let mut view = TextView::live(move || Greeting(name.clone()));
        assert_eq!(frame(&mut view, Vec2::new(3, 1)), ["Al!"]);
    }

    // A text counting its copies.
    struct CountsCopies(Arc<AtomicUsize>);

    impl Clone for CountsCopies {
        fn clone(&self) -> Self {
            self.0.fetch_add(1, Ordering::Relaxed);
            CountsCopies(Arc::clone(&self.0))
        }
    }

    impl From<CountsCopies> for StyledString {
        fn from(_: CountsCopies) -> Self {
            StyledString::plain("text")
        }
    }

    #[test]
    fn a_live_text_from_a_closure_is_not_copied() {
        let copies = Arc::new(AtomicUsize::new(0));
        let mut view = TextView::live({
            let copies = Arc::clone(&copies);
            move || CountsCopies(Arc::clone(&copies))
        });
        assert_eq!(frame(&mut view, Vec2::new(4, 1)), ["text"]);
        assert_eq!(copies.load(Ordering::Relaxed), 0);
    }
}
