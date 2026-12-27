use crate::{
    Cursive, Printer, Vec2, With,
    align::Align,
    event::{Callback, Event, EventResult, Key, MouseButton, MouseEvent},
    menu,
    rect::Rect,
    style::PaletteStyle,
    view::scroll,
    view::{Position, View},
    views::OnEventView,
};
use std::cmp::min;
use std::sync::Arc;

/// Popup that shows a list of items.
///
/// This is mostly used indirectly when creating a [popup `SelectView`][1] or
/// a [menubar][2].
///
/// [1]: crate::views::SelectView::popup()
/// [2]: crate::Cursive::menubar()
pub struct MenuPopup {
    menu: Arc<menu::Tree>,
    // None when the menu has no enabled items.
    focus: Option<usize>,
    scroll_core: scroll::Core,
    align: Align,
    on_dismiss: Option<Callback>,
    on_action: Option<Callback>,
}

// The `scroll::Scroller` trait is used to weave the borrow phases.
//
// TODO: use some macro to auto-generate this.
impl_scroller!(MenuPopup::scroll_core);

impl MenuPopup {
    /// Creates a new `MenuPopup` using the given menu tree.
    ///
    /// The menu tree cannot be modified after this view has been created.
    pub fn new(menu: Arc<menu::Tree>) -> Self {
        MenuPopup {
            menu,
            focus: None,
            scroll_core: scroll::Core::new(),
            align: Align::top_left(),
            on_dismiss: None,
            on_action: None,
        }
        .focus(0)
    }

    /// Sets the currently focused element.
    ///
    /// If the requested item is unavailable, picks the next enabled item,
    /// falling back to the last enabled item before it.
    pub fn set_focus(&mut self, focus: usize) {
        let focus = min(focus, self.menu.len());
        self.move_focus((focus..self.menu.len()).chain((0..focus).rev()), 1);
    }

    /// Sets the currently focused element.
    ///
    /// Chainable variant.
    #[must_use]
    pub fn focus(self, focus: usize) -> Self {
        self.with(|s| s.set_focus(focus))
    }

    /// Returns the position of the focused child, or zero if none are enabled.
    pub fn get_focus(&self) -> usize {
        self.focus.unwrap_or(0)
    }

    fn item_width(item: &menu::Item) -> usize {
        match *item {
            menu::Item::Delimiter => 1,
            menu::Item::Leaf { ref label, .. } => label.width(),
            menu::Item::Subtree { ref label, .. } => label.width() + 3,
        }
    }

    /// Sets the alignment for this view.
    ///
    /// Chainable variant.
    #[must_use]
    pub fn align(self, align: Align) -> Self {
        self.with(|s| s.set_align(align))
    }

    /// Sets the alignment for this view.
    pub fn set_align(&mut self, align: Align) {
        self.align = align;
    }

    /// Sets a callback to be used when this view is actively dismissed.
    ///
    /// (When the user hits `<ESC>`)
    ///
    /// Chainable variant.
    #[must_use]
    pub fn on_dismiss<F: 'static + Fn(&mut Cursive) + Send + Sync>(self, f: F) -> Self {
        self.with(|s| s.set_on_dismiss(f))
    }

    /// Sets a callback to be used when this view is actively dismissed.
    ///
    /// (When the user hits `<ESC>`)
    pub fn set_on_dismiss<F: 'static + Fn(&mut Cursive) + Send + Sync>(&mut self, f: F) {
        self.on_dismiss = Some(Callback::from_fn(f));
    }

    /// Sets a callback to be used when a leaf is activated.
    ///
    /// Will also be called if a leaf from a subtree is activated.
    ///
    /// Usually used to hide the parent view.
    ///
    /// Chainable variant.
    #[must_use]
    pub fn on_action<F: 'static + Fn(&mut Cursive) + Send + Sync>(self, f: F) -> Self {
        self.with(|s| s.set_on_action(f))
    }

    /// Sets a callback to be used when a leaf is activated.
    ///
    /// Will also be called if a leaf from a subtree is activated.
    ///
    /// Usually used to hide the parent view.
    pub fn set_on_action<F: 'static + Fn(&mut Cursive) + Send + Sync>(&mut self, f: F) {
        self.on_action = Some(Callback::from_fn(f));
    }

    // Move up to `n` enabled items, stopping at the last one if the page is short.
    fn move_focus(&mut self, indices: impl Iterator<Item = usize>, n: usize) {
        if let Some(index) = indices
            .filter(|&i| self.menu.children[i].is_enabled())
            .take(n)
            .last()
        {
            self.focus = Some(index);
        }
    }

    // Prepare the callback for when an item has been picked.
    fn submit(&self, focus: usize) -> EventResult {
        match self.menu.children[focus] {
            menu::Item::Leaf { ref cb, .. } => {
                let cb = cb.clone();
                let action_cb = self.on_action.clone();
                EventResult::with_cb(move |s| {
                    // Remove ourselves from the face of the earth
                    s.pop_layer();
                    // If we had prior orders, do it now.
                    if let Some(ref action_cb) = action_cb {
                        action_cb.clone()(s);
                    }
                    // And transmit his last words.
                    cb.clone()(s);
                })
            }
            menu::Item::Subtree { ref tree, .. } => self.make_subtree_cb(tree, focus),
            _ => unreachable!("Delimiters cannot be submitted."),
        }
    }

    fn dismiss(&mut self) -> EventResult {
        let dismiss_cb = self.on_dismiss.clone();
        EventResult::with_cb(move |s| {
            if let Some(ref cb) = dismiss_cb {
                cb.clone()(s);
            }
            s.pop_layer();
        })
    }

    fn make_subtree_cb(&self, tree: &Arc<menu::Tree>, focus: usize) -> EventResult {
        let tree = Arc::clone(tree);
        let max_width = 4 + self
            .menu
            .children
            .iter()
            .map(MenuPopup::item_width)
            .max()
            .unwrap_or(1);
        let offset = Vec2::new(max_width, focus);
        let action_cb = self.on_action.clone();

        EventResult::with_cb(move |s| {
            let action_cb = action_cb.clone();
            s.screen_mut().add_layer_at(
                Position::parent(offset),
                OnEventView::new(MenuPopup::new(Arc::clone(&tree)).on_action(move |s| {
                    // This will happen when the subtree popup
                    // activates something;
                    // First, remove ourself.
                    s.pop_layer();
                    if let Some(ref action_cb) = action_cb {
                        action_cb.clone()(s);
                    }
                }))
                .on_event(Key::Left, |s| {
                    s.pop_layer();
                }),
            );
        })
    }

    /// Handle an event for the content.
    ///
    /// Here the event has already been relativized. This means `y=0` points to the first item.
    fn inner_on_event(&mut self, event: Event) -> EventResult {
        // An empty or entirely disabled menu can still be dismissed.
        let Some(focus) = self.focus else {
            return match event {
                Event::Key(Key::Esc) => self.dismiss(),
                _ => EventResult::Ignored,
            };
        };

        let before = 0..focus;
        let after = focus + 1..self.menu.len();
        match event {
            // Arrows wrap around, but PageUp and PageDown stop at the ends.
            Event::Key(Key::Up) => self.move_focus(before.rev().chain(after.rev()), 1),
            Event::Key(Key::Down) => self.move_focus(after.chain(before), 1),
            Event::Key(Key::PageUp) => self.move_focus(before.rev(), 5),
            Event::Key(Key::PageDown) => self.move_focus(after, 5),
            Event::Key(Key::Home) => self.move_focus(0..self.menu.len(), 1),
            Event::Key(Key::End) => self.move_focus((0..self.menu.len()).rev(), 1),

            Event::Key(Key::Right) if self.menu.children[focus].is_subtree() => {
                return self.submit(focus);
            }
            Event::Key(Key::Enter) => return self.submit(focus),
            Event::Mouse {
                event: MouseEvent::Press(_),
                position,
                offset,
            } => {
                // eprintln!("Position: {:?} / {:?}", position, offset);
                if let Some(position) = position.checked_sub(offset) {
                    // Now `position` is relative to the top-left of the content.
                    let focus = position.y;
                    if focus < self.menu.len() && self.menu.children[focus].is_enabled() {
                        self.focus = Some(focus);
                    }
                }
            }
            Event::Mouse {
                event: MouseEvent::Release(MouseButton::Left),
                position,
                offset,
            } if position.checked_sub(offset).is_some_and(|p| p.y == focus) => {
                return self.submit(focus);
            }
            Event::Key(Key::Esc) => {
                return self.dismiss();
            }

            _ => return EventResult::Ignored,
        }

        EventResult::Consumed(None)
    }

    /// Compute the required size for the content.
    fn inner_required_size(&mut self, _req: Vec2) -> Vec2 {
        let w = 2 + self
            .menu
            .children
            .iter()
            .map(Self::item_width)
            .max()
            .unwrap_or(1);

        let h = self.menu.children.len();

        Vec2::new(w, h)
    }

    fn inner_important_area(&self, size: Vec2) -> Rect {
        match self.focus {
            Some(focus) => Rect::from_size((0, focus), (size.x, 1)),
            None => Rect::from_size(Vec2::zero(), size),
        }
    }
}

impl View for MenuPopup {
    fn layout_key(&self) -> u64 {
        // The menu itself never changes (it would be a new `Arc`).
        self.menu
            .children
            .iter()
            .fold(crate::view::layout_key_seed::<Self>(), |key, item| {
                crate::view::combine_layout_key(key, &Self::item_width(item))
            })
    }

    fn draw(&self, printer: &Printer) {
        if !printer.size.fits((2, 2)) {
            return;
        }

        let h = self.menu.len();
        // If we're too high, add a vertical offset
        let offset = self.align.v.get_offset(h, printer.size.y);
        let printer = &printer.offset((0, offset));

        // Start with a box
        scroll::draw_box_frame(
            self,
            printer,
            |s, y| s.menu.children.get(y).is_some_and(|c| c.is_delimiter()),
            |_s, _x| false,
        );

        // We're giving it a reduced size because of borders.
        let printer = printer.shrinked_centered((2, 2));

        scroll::draw_lines(self, &printer, |s, printer, i| {
            let item = &s.menu.children[i];
            let enabled = printer.enabled && (item.is_enabled() || item.is_delimiter());
            let style = if !enabled {
                PaletteStyle::Secondary
            } else if Some(i) == s.focus {
                PaletteStyle::Highlight
            } else {
                PaletteStyle::Primary
            };
            printer.with_style(style, |printer| {
                match *item {
                    menu::Item::Delimiter => {
                        // printer.print_hdelim((0, 0), printer.size.x)
                        printer.print_hline((0, 0), printer.size.x, "─");
                    }
                    menu::Item::Subtree { ref label, .. } => {
                        if printer.size.x < 4 {
                            return;
                        }
                        printer.print_hline((0, 0), printer.size.x, " ");
                        printer.print_styled((1, 0), label);
                        let x = printer.size.x.saturating_sub(3);
                        printer.print((x, 0), ">>");
                    }
                    menu::Item::Leaf { ref label, .. } => {
                        if printer.size.x < 2 {
                            return;
                        }
                        printer.print_hline((0, 0), printer.size.x, " ");
                        printer.print_styled((1, 0), label);
                    }
                }
            });
        });
    }

    fn required_size(&mut self, req: Vec2) -> Vec2 {
        // We can't really shrink our items here, so it's not flexible.

        // 2 is the padding

        scroll::required_size(
            self,
            req.saturating_sub((2, 2)),
            true,
            Self::inner_required_size,
        ) + (2, 2)
    }

    fn on_event(&mut self, event: Event) -> EventResult {
        match scroll::on_event(
            self,
            event.relativized((1, 1)),
            Self::inner_on_event,
            Self::inner_important_area,
        ) {
            EventResult::Ignored => {
                // Check back the non-relativized event now
                if let Event::Mouse {
                    event: MouseEvent::Press(_),
                    position,
                    offset,
                } = event
                {
                    // Mouse press will be ignored if they are outside of the content.
                    // They can be on the border, or entirely outside of the popup.

                    // Mouse clicks outside of the popup should dismiss it.
                    if !position.fits_in_rect(offset, self.scroll_core.last_outer_size() + (2, 2)) {
                        let dismiss_cb = self.on_dismiss.clone();
                        return EventResult::with_cb(move |s| {
                            if let Some(ref cb) = dismiss_cb {
                                cb.clone()(s);
                            }
                            s.pop_layer();
                        });
                    }
                }

                EventResult::Ignored
            }
            other => other,
        }
    }

    fn layout(&mut self, size: Vec2) {
        let first_layout = self.scroll_core.needs_relayout();
        scroll::layout(
            self,
            size.saturating_sub((2, 2)),
            true,
            |_s, _size| (),
            Self::inner_required_size,
        );
        // Leading disabled items may fill the viewport. Don't undo manual scrolling
        // on subsequent layouts.
        if first_layout && let Some(focus) = self.focus {
            self.scroll_core.scroll_to_y(focus);
        }
    }

    fn important_area(&self, size: Vec2) -> Rect {
        scroll::important_area(
            self,
            size.saturating_sub((2, 2)),
            Self::inner_important_area,
        )
        .with(|area| area.offset((1, 1)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::PrintBuffer;
    use crate::style::{BORDER, BorderStyle, Color, ConcreteStyle};
    use crate::theme::Theme;
    use std::cell::RefCell;

    /// The size of the popup (and the buffer it is drawn in).
    const SIZE: Vec2 = Vec2::new(5, 5);

    /// Draws a popup with 2 items and a delimiter in the given style.
    fn draw_popup(theme: &Theme, style: PaletteStyle) -> RefCell<PrintBuffer> {
        let tree = menu::Tree::new()
            .leaf("a", |_| ())
            .delimiter()
            .leaf("b", |_| ());
        let mut popup = MenuPopup::new(Arc::new(tree));
        let size = SIZE;
        assert_eq!(popup.required_size(Vec2::new(10, 10)), size);
        popup.layout(size);

        let mut buffer = PrintBuffer::new();
        buffer.resize(size);
        let buffer = RefCell::new(buffer);
        Printer::new(size, theme, &buffer).with_style(style, |printer| popup.draw(printer));
        buffer
    }

    /// Returns the style of a cell printed by a printer using the given style.
    fn style_of(theme: &Theme, style: PaletteStyle) -> ConcreteStyle {
        let mut buffer = PrintBuffer::new();
        buffer.resize(SIZE);
        let buffer = RefCell::new(buffer);
        Printer::new(SIZE, theme, &buffer).with_style(style, |p| p.print((0, 0), "x"));
        let style = buffer.borrow().cell_style(Vec2::new(0, 0)).unwrap();
        style
    }

    fn cell_style(buffer: &RefCell<PrintBuffer>, x: usize, y: usize) -> ConcreteStyle {
        buffer.borrow().cell_style(Vec2::new(x, y)).unwrap()
    }

    /// Positions of frame cells: corners, edges, and the delimiter junction.
    const FRAME: [(usize, usize); 8] = [
        (0, 0),
        (4, 0),
        (0, 4),
        (4, 4),
        (2, 0),
        (2, 4),
        (0, 1),
        (4, 3),
    ];

    #[test]
    fn frame_uses_border_color_when_defined() {
        // Draw in the view style, and in a style with a different background.
        for style in [PaletteStyle::View, PaletteStyle::Highlight] {
            let mut theme = Theme::retro();
            theme.borders = BorderStyle::Rounded;
            let caller = style_of(&theme, style);

            // Without the entry, the frame is drawn in the caller's style.
            let buffer = draw_popup(&theme, style);
            for (x, y) in FRAME {
                assert_eq!(
                    cell_style(&buffer, x, y),
                    caller,
                    "({x}, {y}) without border, {style:?}"
                );
            }
            assert_eq!(buffer.borrow().cell_text(Vec2::new(0, 0)), Some("╭"));
            // The delimiter junctions are part of the frame too.
            assert_eq!(buffer.borrow().cell_text(Vec2::new(0, 2)), Some("├"));
            assert_eq!(buffer.borrow().cell_text(Vec2::new(4, 2)), Some("┤"));

            // With the entry, only the front color changes.
            let border = Color::Rgb(1, 2, 3);
            theme.palette.set_custom_color(&BORDER, border);
            let buffer = draw_popup(&theme, style);
            for (x, y) in FRAME {
                let cell = cell_style(&buffer, x, y);
                assert_eq!(cell.color.front, border, "({x}, {y}) with border");
                assert_eq!(cell.color.back, caller.color.back, "({x}, {y}) back");
                assert_eq!(cell.effects, caller.effects, "({x}, {y}) effects");
            }

            // The content is not affected.
            assert_ne!(cell_style(&buffer, 1, 1).color.front, border);
        }
    }

    #[test]
    fn navigation_skips_disabled_items_and_delimiters() {
        let disabled = menu::Item::leaf("off", |_| ()).disabled();
        let tree = menu::Tree::new()
            .item(disabled.clone())
            .leaf("a", |_| ())
            .delimiter()
            .leaf("b", |_| ())
            .item(disabled);
        let mut popup = MenuPopup::new(Arc::new(tree));
        popup.layout(Vec2::new(10, 7));
        assert_eq!(popup.get_focus(), 1);

        for (key, expected) in [
            (Key::Up, 3),
            (Key::Down, 1),
            (Key::PageDown, 3),
            (Key::PageUp, 1),
            (Key::End, 3),
            (Key::Home, 1),
        ] {
            popup.on_event(Event::Key(key));
            assert_eq!(popup.get_focus(), expected, "{key:?}");
        }
        popup.set_focus(2);
        assert_eq!(popup.get_focus(), 3);
        popup.set_focus(usize::MAX);
        assert_eq!(popup.get_focus(), 3);
    }

    #[test]
    fn empty_popup_can_be_dismissed() {
        let mut popup = MenuPopup::new(Arc::new(menu::Tree::new()));
        popup.layout(Vec2::new(10, 10));

        // Other events must not panic, and are ignored.
        for event in [
            Event::Key(Key::Enter),
            Event::Key(Key::Right),
            Event::Key(Key::Down),
        ] {
            assert!(matches!(popup.on_event(event), EventResult::Ignored));
        }
        // Esc is the only way out of the popup with the keyboard.
        assert!(matches!(
            popup.on_event(Event::Key(Key::Esc)),
            EventResult::Consumed(Some(_))
        ));
    }
}
