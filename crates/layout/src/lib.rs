//! Layout: turns a [`diagram::Diagram`] into positioned geometry that
//! the renderer draws onto a character grid.

pub mod debug;
pub mod flow;
pub mod geom;
pub mod seq;

use diagram::{DiagramBody, EdgeStyle, Shape};
use diagram::error::Warnings;

/// Layout-time options.
#[derive(Debug, Clone, Default)]
pub struct LayoutOpts {
    /// Wrap all labels at this display width.
    pub wrap: Option<usize>,
}

/// Side-mask bits naming the four sides of a cell: bit 0 = N (up), 1 = E,
/// 2 = S (down), 3 = W. Layout produces them (box borders, absorbed bends in
/// [`EdgeRoute::corners`]); the renderer's glyph tables index by the same
/// encoding, so a merged cell's mask selects its junction glyph.
pub const N: u8 = 1;
/// East side of a cell; see [`N`] for the side-mask encoding.
pub const E: u8 = 2;
/// South (down) side of a cell; see [`N`] for the side-mask encoding.
pub const S: u8 = 4;
/// West side of a cell; see [`N`] for the side-mask encoding.
pub const W: u8 = 8;

/// A laid-out diagram, ready for the renderer.
pub enum Layout {
    /// Flowchart geometry.
    Flow(FlowLayout),
    /// Sequence diagram geometry.
    Seq(SeqLayout),
}

/// Build layout geometry for a diagram.
pub fn build(diagram: &diagram::Diagram, opts: &LayoutOpts, warnings: &mut Warnings) -> Layout {
    let layout = match &diagram.body {
        DiagramBody::Flow(fd) => Layout::Flow(flow::layout_flow(fd, opts, warnings)),
        DiagramBody::Seq(sd) => Layout::Seq(seq::layout_seq(sd, opts, warnings)),
    };
    if std::env::var("DIAGRAM_ASCII_DEBUG").is_ok() {
        debug::dump(&layout);
    }
    layout
}

/// Rectangle in character cells: `(x, y)` is the top-left corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    /// Top-left corner column.
    pub x: i32,
    /// Top-left corner row.
    pub y: i32,
    /// Width in character cells.
    pub w: usize,
    /// Height in character cells.
    pub h: usize,
}

impl Rect {
    /// Right edge column, inclusive.
    pub fn x1(&self) -> i32 {
        self.x + self.w as i32 - 1
    }

    /// Bottom edge row, inclusive.
    pub fn y1(&self) -> i32 {
        self.y + self.h as i32 - 1
    }

    /// Column of the horizontal middle.
    pub fn center_x(&self) -> i32 {
        self.x + self.w as i32 / 2
    }

    /// Row of the vertical middle.
    pub fn center_y(&self) -> i32 {
        self.y + self.h as i32 / 2
    }

    /// Whether the two rects share at least one cell.
    pub fn intersects(&self, o: &Rect) -> bool {
        self.x <= o.x1() && o.x <= self.x1() && self.y <= o.y1() && o.y <= self.y1()
    }

    /// Bounding box of two rects.
    pub fn union(&self, o: &Rect) -> Rect {
        let x = self.x.min(o.x);
        let y = self.y.min(o.y);
        let x1 = self.x1().max(o.x1());
        let y1 = self.y1().max(o.y1());
        Rect { x, y, w: (x1 - x + 1) as usize, h: (y1 - y + 1) as usize }
    }

    /// Translate by `(dx, dy)`.
    pub fn shift(&self, dx: i32, dy: i32) -> Rect {
        Rect { x: self.x + dx, y: self.y + dy, w: self.w, h: self.h }
    }
}

/// An axis-aligned segment between two cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    /// First endpoint column.
    pub x1: i32,
    /// First endpoint row.
    pub y1: i32,
    /// Second endpoint column.
    pub x2: i32,
    /// Second endpoint row.
    pub y2: i32,
}

impl Segment {
    /// Translate by `(dx, dy)`.
    pub fn shift(&self, dx: i32, dy: i32) -> Segment {
        Segment { x1: self.x1 + dx, y1: self.y1 + dy, x2: self.x2 + dx, y2: self.y2 + dy }
    }
}

/// A laid-out node box.
#[derive(Debug, Clone)]
pub struct NodeBox {
    /// Screen-space box rectangle.
    pub rect: Rect,
    /// Wrapped label lines, top to bottom.
    pub label: Vec<String>,
    /// Outline to draw around [`NodeBox::rect`].
    pub shape: Shape,
    /// Compartment layout for `Shape::Record` (class boxes).
    pub record: Option<diagram::RecordSpec>,
}

/// A laid-out subgraph: a border grouping its member nodes.
#[derive(Debug, Clone)]
pub struct ContainerBox {
    /// Screen-space box rectangle.
    pub rect: Rect,
    /// Title embedded in the top border.
    pub title: Option<String>,
    /// When a container would overlap unrelated nodes, its border is
    /// omitted (a warning is emitted) instead of drawing garbage.
    pub skip_border: bool,
}

/// A routed edge: orthogonal segments plus label and arrowhead placement.
#[derive(Debug, Clone)]
pub struct EdgeRoute {
    /// Index into `FlowDiagram::edges`.
    pub edge_idx: usize,
    /// Orthogonal segments from source to target.
    pub segments: Vec<Segment>,
    /// Wrapped label lines; `None` when unlabeled.
    pub label: Option<Vec<String>>,
    /// Top-left cell of the label block in screen space.
    pub label_pos: Option<(i32, i32)>,
    /// Index of the label line embedded in the edge's horizontal run
    /// (the line glyphs split around it).
    pub label_embedded: Option<usize>,
    /// Line and arrowhead styles.
    pub style: EdgeStyle,
    /// Direction the head arrow points (into the target box).
    pub head_dir: (i32, i32),
    /// Direction the tail arrow points (into the source box).
    pub tail_dir: (i32, i32),
    /// The head/tail anchor cells in screen space (arrowheads are drawn
    /// here, independent of segment order).
    pub head_cell: (i32, i32),
    /// Tail anchor cell in screen space (mirrors [`EdgeRoute::head_cell`]).
    pub tail_cell: (i32, i32),
    /// Extra side-mask bits at bend cells where a zero-length vertical was
    /// absorbed into a horizontal run — without them the line would not
    /// visually attach to the box it leaves (missing └/┘ corners).
    pub corners: Vec<(i32, i32, u8)>,
}

/// A laid-out flowchart in screen space.
#[derive(Debug, Clone)]
pub struct FlowLayout {
    /// Canvas width in character cells.
    pub width: usize,
    /// Canvas height in character cells.
    pub height: usize,
    /// Parallel to `FlowDiagram::nodes`.
    pub nodes: Vec<NodeBox>,
    /// Parallel to `FlowDiagram::edges`.
    pub edges: Vec<EdgeRoute>,
    /// Parallel to `FlowDiagram::subgraphs`.
    pub containers: Vec<ContainerBox>,
}

/// A laid-out sequence diagram in screen space.
#[derive(Debug, Clone)]
pub struct SeqLayout {
    /// Canvas width in character cells.
    pub width: usize,
    /// Canvas height in character cells.
    pub height: usize,
    /// Header box per participant, in participant order.
    pub headers: Vec<(Rect, Vec<String>)>,
    /// Lifeline x per participant plus vertical extent.
    pub lifelines: Vec<(i32, usize, usize)>,
    /// Message arrows with their labels, top to bottom.
    pub messages: Vec<MessageDraw>,
    /// `(participant index, y0, y1)` activation bars.
    pub activations: Vec<(usize, usize, usize)>,
    /// Note boxes, top to bottom.
    pub notes: Vec<NoteDraw>,
    /// Frame boxes around statement groups.
    pub frames: Vec<FrameDraw>,
}

/// A sequence message: label rows above an arrow row.
#[derive(Debug, Clone)]
pub struct MessageDraw {
    /// Row of the first label line.
    pub y_label: usize,
    /// Row of the arrow.
    pub y_arrow: usize,
    /// Column where the arrow starts (source lifeline or its activation bar).
    pub x_from: i32,
    /// Column where the arrowhead meets the target.
    pub x_to: i32,
    /// Label lines, autonumber-prefixed when enabled.
    pub text: Vec<String>,
    /// Line and arrowhead style.
    pub style: diagram::MsgStyle,
    /// Message number; `None` when autonumber is off.
    pub number: Option<u32>,
    /// Self-message (from == to): drawn as a 3-row loop.
    pub self_message: bool,
}

/// A sequence note box.
#[derive(Debug, Clone)]
pub struct NoteDraw {
    /// Screen-space box rectangle.
    pub rect: Rect,
    /// Wrapped note lines.
    pub text: Vec<String>,
}

/// A sequence frame box (`loop`, `alt`, ...) around statement groups.
#[derive(Debug, Clone)]
pub struct FrameDraw {
    /// Screen-space box rectangle.
    pub rect: Rect,
    /// Keyword and branch label embedded in the top border.
    pub title: Option<String>,
    /// `(row, label)` divider lines between branches.
    pub dividers: Vec<(usize, Option<String>)>,
}
