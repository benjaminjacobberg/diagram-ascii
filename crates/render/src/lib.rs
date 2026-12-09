//! Rendering: paint a [`Layout`] onto a [`canvas::Canvas`] and produce the
//! final string.

pub mod canvas;
pub mod charset;
pub mod flow;
pub mod seq;

use layout::Layout;
use charset::{ASCII, Charset, UNICODE};

/// Options controlling how a layout is painted.
#[derive(Debug, Clone, Copy, Default)]
pub struct RenderOpts {
    /// Use the plain-ASCII character set instead of Unicode box drawing.
    pub ascii: bool,
}

/// Paint `layout` to its final string with the character set `opts` selects.
pub fn paint(layout: &Layout, opts: &RenderOpts) -> String {
    let cs: &Charset = if opts.ascii { &ASCII } else { &UNICODE };
    let canvas = match layout {
        Layout::Flow(fl) => flow::paint_flow(fl, cs),
        Layout::Seq(sl) => seq::paint_seq(sl, cs),
    };
    canvas.into_string()
}
