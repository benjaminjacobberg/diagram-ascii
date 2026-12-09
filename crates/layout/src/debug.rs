//! Debug dumping of layout geometry, enabled by the `DIAGRAM_ASCII_DEBUG`
//! environment variable. Kept separate from [`super::build`] so the layout
//! pipeline stays free of presentation concerns.

use super::Layout;

/// Print a human-readable summary of `layout` to stderr.
pub fn dump(layout: &Layout) {
    match layout {
        Layout::Flow(fl) => {
            for (i, n) in fl.nodes.iter().enumerate() {
                eprintln!("node {i}: {:?}", n.rect);
            }
            for (i, c) in fl.containers.iter().enumerate() {
                eprintln!("container {i}: {:?} skip={}", c.rect, c.skip_border);
            }
            for (i, e) in fl.edges.iter().enumerate() {
                eprintln!(
                    "edge {i}: segs={:?} label={:?} head={:?} tail={:?} hdir={:?}",
                    e.segments, e.label, e.head_cell, e.tail_cell, e.head_dir
                );
            }
        }
        Layout::Seq(sl) => {
            eprintln!("seq width={} height={}", sl.width, sl.height);
            for (i, h) in sl.headers.iter().enumerate() {
                eprintln!("part {i}: {:?}", h.1);
            }
            for (i, m) in sl.messages.iter().enumerate() {
                eprintln!("msg {i}: y={} x {}..{}", m.y_arrow, m.x_from, m.x_to);
            }
        }
    }
}
