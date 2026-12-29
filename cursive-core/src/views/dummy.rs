use crate::Printer;
use crate::view::View;

/// Dummy view.
///
/// Doesn't print anything. Minimal size is (1,1).
#[cfg_attr(
    feature = "builder",
    doc = "\n\nConfig: [`DummyView`](crate::blueprints::views::DummyView)"
)]
#[derive(Default, Debug, Clone, Copy)]
pub struct DummyView;

impl DummyView {
    /// Create a new `DummyView`.
    pub fn new() -> Self {
        DummyView
    }
}

impl View for DummyView {
    fn layout_key(&self) -> u64 {
        crate::view::layout_key_seed::<Self>()
    }

    fn draw(&self, _: &Printer) {}

    fn needs_relayout(&self) -> bool {
        false
    }
}

#[crate::blueprint(DummyView::new())]
struct Blueprint;

// crate::manual_blueprint!(DummyView, |_config, _context| { Ok(DummyView) });
