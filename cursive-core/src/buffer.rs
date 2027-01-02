//! Output buffer

use crate::backend::Backend;
use crate::style::{ConcreteStyle, Effect};
use crate::{Rect, Vec2};

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// The width of a cell.
///
/// Most characters are single-width. Some asian characters and emojis are double-width.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CellWidth {
    /// This character takes a single cell in the grid.
    #[default]
    Single,

    /// This character takes 2 cells in the grid (mostly for emojis and asian characters).
    Double,

    /// This character takes 3 cells in the grid (hindi???).
    Triple,

    /// This character takes 4 cells in the grid (hindi???).
    Quadruple,

    /// This character takes 5 cells in the grid (hindi???).
    Quintuple,
}

impl CellWidth {
    /// Convert the width as returned from `UnicodeWidthStr::width()` into a `CellWidth`.
    ///
    /// # Panics
    ///
    /// If `width > 5`.
    pub fn from_usize(width: usize) -> Self {
        match width {
            1 => CellWidth::Single,
            2 => CellWidth::Double,
            3 => CellWidth::Triple,
            4 => CellWidth::Quadruple,
            5 => CellWidth::Quintuple,
            n => panic!("expected width of 1 or 2 or 3 or 4 or 5 only. Got {n}."),
        }
    }

    /// Returns the width as a usize: 1 or 2 or 3 or 4 or 5.
    pub fn as_usize(self) -> usize {
        match self {
            CellWidth::Single => 1,
            CellWidth::Double => 2,
            CellWidth::Triple => 3,
            CellWidth::Quadruple => 4,
            CellWidth::Quintuple => 5,
        }
    }

    /// Returns the width of the given grapheme.
    ///
    /// # Panics
    ///
    /// If `text` has a width > 5 (it means it is not a single grapheme).
    pub fn from_grapheme(text: &str) -> Self {
        Self::from_usize(text.width())
    }
}

/// A single cell in a grid.
///
/// Most characters use 1 cell in the grid. Some wide graphemes use 2 cells
/// (mostly asian characters and some emojis).
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    /// Style used for this cell.
    style: ConcreteStyle,

    /// Text buffer for this cell.
    ///
    /// Most graphemes fit in a couple bytes, but there's theoretically no limit.
    text: compact_str::CompactString,

    /// Either 1 or 2 or 3 or 4 or 5.
    ///
    /// If it's 5, the next cell should be None.
    ///
    /// Should be equal to `text.width()`
    ///
    /// TODO: Use a smaller sized integer to reduce the memory footprint?
    width: CellWidth,
}

impl Cell {
    /// Returns the text content of this cell.
    ///
    /// This should be a single grapheme.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Returns the width of this cell: either 1 or 2 or 3 or 4 or 5.
    ///
    /// If this returns more than 1, then the next cells in the grid should be empty.
    pub fn width(&self) -> usize {
        self.width.as_usize()
    }

    /// Sets the style for this cell.
    pub fn set_style(&mut self, style: ConcreteStyle) {
        self.style = style;
    }

    /// Sets the content of this cell.
    ///
    /// `text` should be a single grapheme, with width 1 or 2 or 3 or 4 or 5.
    ///
    /// # Panics
    ///
    /// If `text.width() > 5`.
    pub fn set_text(&mut self, text: &str) {
        self.text.clear();
        self.text.push_str(text);
        self.width = CellWidth::from_grapheme(text);
    }

    fn set(&mut self, style: ConcreteStyle, text: &str, width: CellWidth) {
        self.style = style;
        self.text.clear();
        self.text.push_str(text);
        self.width = width;
    }
}

/// A buffer for printing stuff.
///
/// Can be flushed out to the backend.
///
/// The goal of the buffer is to accumulate all print operation for a refresh cycle, then flush it
/// all to the backend in one go. This should improve performance by:
/// * Reducing the amount of cursor movements.
/// * Only flushing the diff from the previous screen.
/// * Removing any delay during printing the screen that could result in tearing.
pub struct PrintBuffer {
    // A cell can be `None` if the cell before was double-wide (or more).
    // It can also be `None` if this is the first time since last resize.

    // Where we are actively writing.
    active_buffer: Vec<Option<Cell>>,

    // Last buffer flushed.
    //
    // Used to compute the diff between active and frozen when flushing.
    frozen_buffer: Vec<Option<Cell>>,

    // This is an internal cache used to remember the last style flushed to the backend.
    current_style: ConcreteStyle,

    size: Vec2,
}

/// A view into a rectangular area of the buffer.
pub struct Window<'a> {
    buffer: &'a mut PrintBuffer,
    /// Area covered by this window, always within the buffer.
    ///
    /// `None` if the window does not cover any cell.
    viewport: Option<Rect>,
}

impl Window<'_> {
    /// Returns the cell at the given location.
    ///
    /// Returns `None` if the cell is empty because the previous one was double-wide.
    pub fn cell_at(&self, pos: Vec2) -> Option<&Cell> {
        let pos = self.absolute_pos(pos)?;

        self.buffer.cell_at(pos)
    }

    fn absolute_pos(&self, pos: Vec2) -> Option<Vec2> {
        let viewport = self.viewport?;
        if !pos.strictly_lt(viewport.size()) {
            return None;
        }

        Some(pos + viewport.top_left())
    }

    /// Iterate on the rows of this window.
    pub fn rows(&self) -> impl Iterator<Item = &[Option<Cell>]> {
        let (top, height, columns) = match self.viewport {
            Some(viewport) => (
                viewport.top(),
                viewport.height(),
                viewport.left()..viewport.right() + 1,
            ),
            None => (0, 0, 0..0),
        };

        self.buffer
            .rows()
            .skip(top)
            .take(height)
            .map(move |row| &row[columns.clone()])
    }

    /// Returns the viewport this window is covering.
    ///
    /// Returns `None` if the window is empty and does not cover any cell.
    pub fn viewport(&self) -> Option<Rect> {
        self.viewport
    }

    /// Returns the size of this window.
    ///
    /// This can be zero if the window does not cover any cell of the buffer.
    pub fn size(&self) -> Vec2 {
        self.viewport
            .map_or(Vec2::zero(), |viewport| viewport.size())
    }

    /// Get mutable access to the style at the given cell, if any.
    pub fn style_at_mut<V>(&mut self, pos: V) -> Option<&mut ConcreteStyle>
    where
        V: Into<Vec2>,
    {
        let pos = pos.into();
        let pos = self.absolute_pos(pos)?;

        self.buffer.style_at_mut(pos)
    }
}

impl Default for PrintBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl PrintBuffer {
    /// Create a new empty print buffer.
    pub const fn new() -> Self {
        PrintBuffer {
            active_buffer: Vec::new(),
            frozen_buffer: Vec::new(),
            current_style: ConcreteStyle::terminal_default(),
            size: Vec2::ZERO,
        }
    }

    /// Iterate on the rows of this buffer.
    pub fn rows(&self) -> impl Iterator<Item = &[Option<Cell>]> {
        // `chunks` panics on a zero size. A zero-width buffer has no cell anyway.
        self.active_buffer.chunks(self.size.x.max(1))
    }

    /// Clear this buffer.
    ///
    /// The buffer will be empty afterwards.
    pub fn clear(&mut self) {
        let len = self.size.x * self.size.y;

        let reset = |buffer: &mut Vec<Option<Cell>>| {
            buffer.clear();
            buffer.resize_with(len, Default::default);
        };

        reset(&mut self.active_buffer);
        reset(&mut self.frozen_buffer);
    }

    /// Fill the buffer with the given text and style.
    pub fn fill(&mut self, text: &str, style: impl Into<ConcreteStyle>) {
        let style = style.into();
        let width = CellWidth::from_usize(text.width());
        if width != CellWidth::Single {
            panic!("Filling the screen with double-wide characters is not currently supported.");
        }

        for cell in &mut *self.active_buffer {
            let cell = cell.get_or_insert_with(Default::default);
            cell.style = style;
            cell.text.clear();
            cell.text.push_str(text);
            cell.width = width;
        }
    }

    /// Returns the current size of the buffer.
    pub fn size(&self) -> Vec2 {
        self.size
    }

    /// Resize the buffer to the given size.
    pub fn resize(&mut self, size: Vec2) {
        if self.size == size {
            return;
        }

        self.size = size;
        let len = size.x * size.y;

        self.active_buffer.clear();
        self.frozen_buffer.clear();

        self.active_buffer.resize_with(len, Default::default);
        self.frozen_buffer.resize_with(len, Default::default);
    }

    /// Print some text at the given location.
    pub fn print_at(&mut self, start: Vec2, text: &str, style: ConcreteStyle) {
        if !(start.strictly_lt(self.size)) {
            return;
        }

        self.split_grapheme(start);

        let mut pos = start;

        // We only consider "regular" graphemes that can be displayed.
        //
        // Control characters should not be displayed.
        fn is_control_char(g: &str) -> bool {
            g.chars()
                .all(|c| matches!(c, (..='\u{001F}') | ('\u{007F}'..='\u{009F}')))
        }

        // Fill our active buffer
        // TODO: Use some WithWidth(&str, usize) to not re-compute width a thousand times
        for g in text.graphemes(true) {
            let width = g.width();
            if width == 0 {
                // Any zero-width grapheme can be ignored.
                // With unicode-width < 0.1.13, this includes control chars.
                continue;
            }

            if is_control_char(g) {
                // With unicode-width >= 0.1.13, control chars have non-zero width (in
                // practice width = 1).
                debug_assert_eq!(
                    1, width,
                    "Control character '{g:?}' should've had a width of 1"
                );
                debug_assert_eq!(1, "\u{FFFD}".width(), "\u{FFFD} should've had a width of 1");
                self.set_cell(pos, "\u{fffd}", CellWidth::from_usize(width), style);
            } else {
                self.set_cell(pos, g, CellWidth::from_usize(width), style);
            }
            pos.x += width;
        }
    }

    fn cell_id(&self, pos: Vec2) -> usize {
        pos.x + pos.y * self.size.x
    }

    /// Get mutable access to the style at the given cell, if any.
    ///
    /// Returns `None` if the previous cell was double-wide.
    pub fn style_at_mut(&mut self, pos: Vec2) -> Option<&mut ConcreteStyle> {
        let id = self.cell_id(pos);
        self.active_buffer[id].as_mut().map(|cell| &mut cell.style)
    }

    /// Returns the cell at the given location.
    pub fn cell_at(&self, pos: Vec2) -> Option<&Cell> {
        let id = self.cell_id(pos);
        self.active_buffer[id].as_ref()
    }

    /// Returns a mutable access to a sub-region from this buffer.
    pub fn window(&mut self, viewport: Rect) -> Option<Window<'_>> {
        if !viewport.bottom_right().strictly_lt(self.size) {
            return None;
        }

        Some(self.clipped_window(viewport.top_left(), viewport.size()))
    }

    /// Returns a mutable access to the part of a region that lies in this buffer.
    ///
    /// The region starts at `top_left` and spans `size` cells. Anything outside
    /// the buffer is cut off, so the window can be empty.
    pub(crate) fn clipped_window(&mut self, top_left: Vec2, size: Vec2) -> Window<'_> {
        let top_left = top_left.or_min(self.size);
        let end = (top_left + size).or_min(self.size);
        let size = end.saturating_sub(top_left);

        let viewport = (size.x > 0 && size.y > 0).then(|| Rect::from_size(top_left, size));

        Window {
            buffer: self,
            viewport,
        }
    }

    /// Get the text at the given position
    ///
    /// Returns `None` if there is no text, because the previous cell was double-wide.
    pub fn cell_text(&self, pos: Vec2) -> Option<&str> {
        let id = self.cell_id(pos);
        self.active_buffer[id].as_ref().map(|cell| cell.text())
    }

    /// Get the style at the given position.
    ///
    /// Returns `None` if there is no text, because the previous cell was double-wide.
    pub fn cell_style(&self, pos: Vec2) -> Option<ConcreteStyle> {
        let id = self.cell_id(pos);
        self.active_buffer[id].as_ref().map(|cell| cell.style)
    }

    /// Replaces the wide grapheme covering this cell from the left, if any, with spaces.
    fn split_grapheme(&mut self, pos: Vec2) {
        let id = self.cell_id(pos);
        if self.active_buffer[id].is_some() {
            return;
        }

        // Find the grapheme before this cell. There may be none since the last resize.
        for i in 1..=pos.x {
            let Some(ref cell) = self.active_buffer[id - i] else {
                continue;
            };

            let width = usize::min(cell.width(), self.size.x - (pos.x - i));
            if width > i {
                let space = Cell {
                    // Preserve style.
                    style: cell.style,
                    text: " ".into(),
                    width: CellWidth::Single,
                };
                self.active_buffer[id - i..id - i + width].fill(Some(space));
            }
            return;
        }
    }

    /// Set a cell.
    ///
    /// width _must_ be grapheme.width().
    fn set_cell(&mut self, pos: Vec2, grapheme: &str, width: CellWidth, style: ConcreteStyle) {
        debug_assert_eq!(width.as_usize(), grapheme.width());

        let id = self.cell_id(pos);

        // If this only covers the left part of a wide grapheme, clear the rest of it.
        let end = pos + (width.as_usize(), 0);
        if end.x < self.size.x && self.active_buffer[id + width.as_usize()].is_none() {
            self.split_grapheme(end);
        }

        let cell = &mut self.active_buffer[id].get_or_insert_with(Default::default);
        cell.set(style, grapheme, width);

        // If this is a double-wide grapheme, mark the next cell as blocked.
        for dx in 1..width.as_usize() {
            if pos.x + dx >= self.size.x {
                break;
            }

            self.active_buffer[id + dx] = None;
        }
    }

    /// Flush out all accumulated prints so far.
    ///
    /// * Assumes the backend was representing `self.frozen_buffer`.
    /// * Ensures the backend now represents `self.active_buffer`.
    /// * Try to minimize the commands sent to the backend to achieve that.
    ///
    /// Afterwards, replace `self.frozen_buffer` with `self.active_buffer`.
    /// `self.active_buffer` should not be affected by this call.
    ///
    /// Note: this does _not_ call `backend.refresh()`!
    ///
    /// Ideally it should be possible to call `flush()` at any times, possibly repeatedly.
    ///
    /// (Successive calls should do nothing.)
    pub fn flush(&mut self, backend: &dyn Backend) {
        match backend.is_persistent() {
            true => self.flush_to_backend::<true>(backend),
            false => self.flush_to_backend::<false>(backend),
        }
    }

    fn flush_to_backend<const IS_PERSISTENT: bool>(&mut self, backend: &dyn Backend) {
        let terminal_width = self.size.x;

        let mut current_pos = Vec2::zero();
        backend.move_to(current_pos);

        for (i, (active, frozen)) in self
            .active_buffer
            .iter()
            .zip(self.frozen_buffer.iter_mut())
            .enumerate()
        {
            if IS_PERSISTENT && active == frozen {
                // TODO (optim): it may be pricier to omit printing a letter but to then "move to" the
                // cell to the right. So there should be a price N for the jump, and wait until we see
                // N bytes without changes to actually jump. If it changes before that, flush the
                // unchanged bytes rather than the jump.

                // Let's not change this cell.
                continue;
            }

            // Update `frozen` before skipping empty cells: a cell that became `None` (covered by
            // a wide grapheme) must not keep its previous content, or a later frame restoring
            // that content would be wrongly skipped.
            if IS_PERSISTENT {
                frozen.clone_from(active);
            }

            // eprintln!("Non matching: {frozen:?} -> {active:?}");

            // Skip empty cells.
            let Some(Cell {
                style,
                ref text,
                width,
            }) = *active
            else {
                continue;
            };

            let x = i % terminal_width;
            let y = i / terminal_width;

            // Should we move?
            if current_pos != (x, y) {
                current_pos = Vec2::new(x, y);
                backend.move_to(current_pos);
            }

            // Make sure we have the correct style
            apply_diff(self.current_style, style, backend);
            self.current_style = style;

            let width = width.as_usize();
            // Graphemes larger than 2 are not very well supported in terminals.
            // The actual rendered width may vary (the terminal is wrong in this case).
            // This disagreement between UnicodeWidth and the terminal can result in UI glitches.
            // For example, we increment our internal cursor by the grapheme width, and expect the
            // terminal to increment its own cursor, so we don't usually need to call move_to all
            // the time.
            // But if the terminal increment the cursor by the wrong value, it will result in
            // shifted text. To avoid that, we'd like to force a move_to after these large
            // graphemes, to reduce the risk of drift.
            //
            // One way to do that is to force the cursor to be out of sync with the grid.
            // To do that, we'll increment the X position of the cursor by a wrong value if the
            // width is >2. Incrementing it by min(2, width) ensures that: if the width is >2,
            // the next cell will call move_to and re-sync the cursor.
            //
            // It does not prevent _all_ glitches. If the grapheme ends up rendered smaller than
            // the proper width, then the missing cells will never be written to. To avoid that, we
            // pre-fill the space covered by this grapheme with spaces.
            //
            // If the rendered width is _larger_ than the proper width, then there's not much we
            // can do, and it will mess up with the UI. Forcing a move_to after ensures that it
            // doesn't lead to cascading shift, but it will still look weird. Not much we can do.
            //
            // All of this comes at a performance cost, but the hope is that such wide graphemes
            // are rare enough that being correct matters more.
            //
            // See https://github.com/gyscos/cursive/issues/821
            if width > 2 {
                for _ in 0..width {
                    backend.print(" ");
                }
                backend.move_to(current_pos);
            }
            backend.print(text);

            current_pos.x += usize::min(2, width);

            // Assume we never wrap over?
        }
    }
}

fn apply_diff(old: ConcreteStyle, new: ConcreteStyle, backend: &dyn Backend) {
    if old.color != new.color {
        // TODO: flush front/back colors separately?
        backend.set_color(new.color);
    }

    let intensity_reset = (old.effects.contains(Effect::Bold)
        && !new.effects.contains(Effect::Bold))
        || (old.effects.contains(Effect::Dim) && !new.effects.contains(Effect::Dim));

    // Unset effects in old but not in new first: some backends (e.g. Crossterm
    // and Termion) use SGR 22 to unset either Bold or Dim, which clears both.
    for effect in old.effects.iter() {
        if new.effects.contains(effect) {
            continue;
        }
        backend.unset_effect(effect);
    }

    // Set effects in new but not in old. If Bold or Dim was reset by an unset
    // above, re-enable it even when it was already present in old.
    for effect in new.effects.iter() {
        let is_intensity = matches!(effect, Effect::Bold | Effect::Dim);
        if old.effects.contains(effect) && !(intensity_reset && is_intensity) {
            continue;
        }
        backend.set_effect(effect);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use enumset::EnumSet;
    use std::cell::RefCell;

    /// A persistent backend emulating a single-line terminal grid.
    struct Terminal {
        /// One grapheme per cell; `""` marks the right half of a wide grapheme.
        cells: RefCell<Vec<String>>,
        cursor: RefCell<usize>,
        effects: RefCell<EnumSet<Effect>>,
    }

    impl Terminal {
        fn new(width: usize) -> Self {
            Terminal {
                cells: RefCell::new(vec![" ".to_string(); width]),
                cursor: RefCell::new(0),
                effects: RefCell::new(EnumSet::empty()),
            }
        }

        fn line(&self) -> String {
            self.cells.borrow().concat()
        }
    }

    /// Blanks out the whole grapheme covering cell `x`, like a terminal overwriting any part of
    /// a wide grapheme.
    fn erase_grapheme(cells: &mut [String], x: usize) {
        let mut start = x;
        while start > 0 && cells[start].is_empty() {
            start -= 1;
        }
        let mut end = start + 1;
        while end < cells.len() && cells[end].is_empty() {
            end += 1;
        }
        for cell in &mut cells[start..end] {
            *cell = " ".to_string();
        }
    }

    impl Backend for Terminal {
        fn name(&self) -> &str {
            "Terminal"
        }
        fn screen_size(&self) -> Vec2 {
            Vec2::new(self.cells.borrow().len(), 1)
        }
        fn is_persistent(&self) -> bool {
            true
        }
        fn poll_event(&mut self) -> Option<crate::event::Event> {
            None
        }
        fn set_title(&mut self, _: String) {}
        fn refresh(&mut self) {}
        fn has_colors(&self) -> bool {
            false
        }
        fn move_to(&self, pos: Vec2) {
            *self.cursor.borrow_mut() = pos.x;
        }
        fn print(&self, text: &str) {
            let mut cells = self.cells.borrow_mut();
            let mut cursor = self.cursor.borrow_mut();
            for grapheme in text.graphemes(true) {
                let x = *cursor;
                let width = grapheme.width();
                *cursor += width;
                // This line does not wrap: a grapheme past the edge only erases what it covers.
                let end = usize::min(x + width, cells.len());
                for covered in x..end {
                    erase_grapheme(&mut cells, covered);
                }
                if x + width > cells.len() {
                    continue;
                }
                cells[x] = grapheme.to_string();
                for covered in &mut cells[x + 1..end] {
                    covered.clear();
                }
            }
        }
        fn clear(&self, _: crate::style::Color) {}
        fn set_color(&self, colors: crate::style::ColorPair) -> crate::style::ColorPair {
            colors
        }
        fn set_effect(&self, effect: Effect) {
            self.effects.borrow_mut().insert(effect);
        }
        fn unset_effect(&self, effect: Effect) {
            let mut effects = self.effects.borrow_mut();
            effects.remove(effect);
            // SGR 22 resets both.
            if matches!(effect, Effect::Bold | Effect::Dim) {
                effects.remove_all(Effect::Bold | Effect::Dim);
            }
        }
    }

    #[test]
    fn flush_restores_cell_hidden_by_wide_grapheme() {
        let terminal = Terminal::new(4);
        let mut buffer = PrintBuffer::new();
        buffer.resize(Vec2::new(4, 1));
        let style = ConcreteStyle::terminal_default();

        let frames = [("abcd", "abcd"), ("中", "中cd"), ("ab", "abcd")];
        for (text, expected) in frames {
            buffer.print_at(Vec2::zero(), text, style);
            buffer.flush(&terminal);
            assert_eq!(terminal.line(), expected, "after printing {text:?}");
        }
    }

    #[test]
    fn overwriting_half_a_wide_grapheme_clears_the_rest() {
        let style = ConcreteStyle::terminal_default();
        let bold = ConcreteStyle {
            effects: Effect::Bold.into(),
            ..style
        };
        let cases = [
            ("中cde", 0, "x", "x cde"),
            ("中cde", 1, "x", " xcde"),
            ("a中中", 2, "xy", "a xy "),
            ("a中de", 0, "中", "中 de"),
            // This grapheme takes 3 cells. The second time, the edge cuts it off.
            ("गौःde", 1, "x", " x de"),
            ("abcगौः", 4, "x", "abc x"),
        ];
        for (background, x, overlay, expected) in cases {
            let terminal = Terminal::new(5);
            let mut buffer = PrintBuffer::new();
            buffer.resize(Vec2::new(5, 1));
            buffer.print_at(Vec2::zero(), "ABCDE", bold);
            buffer.flush(&terminal);

            buffer.print_at(Vec2::zero(), background, bold);
            buffer.print_at(Vec2::new(x, 0), overlay, style);
            buffer.flush(&terminal);
            assert_eq!(terminal.line(), expected, "{overlay:?} over {background:?}");

            // The spaces keep the style of the wide grapheme.
            let cells = buffer.active_buffer.iter().flatten();
            let rest: String = cells.filter(|c| c.style == bold).map(Cell::text).collect();
            assert_eq!(rest, expected.replacen(overlay, "", 1));
        }
    }

    #[test]
    fn effects_match_the_new_style() {
        let with_effects = |effects| ConcreteStyle {
            effects,
            ..ConcreteStyle::terminal_default()
        };
        let sets = [
            EnumSet::empty(),
            Effect::Bold.into(),
            Effect::Dim.into(),
            Effect::Bold | Effect::Dim,
        ];
        for (old, new) in sets.iter().flat_map(|&old| sets.map(|new| (old, new))) {
            let terminal = Terminal::new(1);
            *terminal.effects.borrow_mut() = old;
            apply_diff(with_effects(old), with_effects(new), &terminal);
            assert_eq!(*terminal.effects.borrow(), new, "from {old:?}");
        }
    }
}
