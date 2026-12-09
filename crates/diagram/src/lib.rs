//! Frontend-agnostic intermediate representation — the shared kernel of the
//! workspace.
//!
//! Parsers lower their input into a [`Diagram`]; layout and rendering consume
//! it. New input formats (plantuml, dot) are new frontend crates implementing
//! [`Frontend`] against these types; format-specific types never leak past
//! that boundary. The crate also carries the vocabulary every context shares:
//! the error/warning accumulator ([`error::ParseError`], [`error::Warnings`])
//! and the per-parse options ([`ParseOpts`]).

pub mod error;

/// A parsed diagram.
#[derive(Debug, Clone)]
pub struct Diagram {
    /// Flowchart or sequence contents.
    pub body: DiagramBody,
}

/// Which kind of diagram the frontend produced.
#[derive(Debug, Clone)]
pub enum DiagramBody {
    /// A flowchart; class diagrams land here too, as [`Shape::Record`] nodes.
    Flow(FlowDiagram),
    /// A sequence diagram.
    Seq(SeqDiagram),
}

impl From<FlowDiagram> for Diagram {
    fn from(f: FlowDiagram) -> Self {
        Diagram { body: DiagramBody::Flow(f) }
    }
}

impl From<SeqDiagram> for Diagram {
    fn from(s: SeqDiagram) -> Self {
        Diagram { body: DiagramBody::Seq(s) }
    }
}

/// Diagram flow direction. Mermaid's `TB` is aliased to `Td` at parse time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Top to bottom.
    Td,
    /// Left to right.
    Lr,
    /// Right to left.
    Rl,
    /// Bottom to top.
    Bt,
}

impl Direction {
    /// Parse a mermaid direction keyword (`TB`/`TD`, `BT`, `LR`, `RL`),
    /// case-insensitive.
    pub fn parse_mermaid(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "td" | "tb" => Some(Direction::Td),
            "lr" => Some(Direction::Lr),
            "rl" => Some(Direction::Rl),
            "bt" => Some(Direction::Bt),
            _ => None,
        }
    }
}

/// A flowchart: nodes, edges, and nested subgraphs.
#[derive(Debug, Clone)]
pub struct FlowDiagram {
    /// Rank direction of the whole diagram.
    pub direction: Direction,
    /// Nodes in declaration order.
    pub nodes: Vec<Node>,
    /// Edges in declaration order.
    pub edges: Vec<Edge>,
    /// Subgraphs in declaration order; [`Node::parent`] and
    /// [`Endpoint::Subgraph`] index into this vec.
    pub subgraphs: Vec<Subgraph>,
}

impl FlowDiagram {
    /// Index of the node with the given id, if one exists.
    pub fn node_index(&self, id: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.id.0 == id)
    }
}

/// Node identifier, unique within a flow diagram.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeId(pub String);

/// A boxed node with a possibly multi-line label.
#[derive(Debug, Clone)]
pub struct Node {
    /// Id as written in the source.
    pub id: NodeId,
    /// Label lines (already `<br>`-split at parse time).
    pub label: Vec<String>,
    /// Box outline drawn around the label.
    pub shape: Shape,
    /// Index into [`FlowDiagram::subgraphs`] if declared inside one.
    pub parent: Option<usize>,
    /// Compartment layout for `Shape::Record` (class boxes). `None` for
    /// every other shape.
    pub record: Option<RecordSpec>,
}

/// A record-shaped box (class diagram): the first `title_lines` label lines
/// are centered (stereotypes, class name); the rest are left-aligned members.
/// A divider is drawn after the label line at each given index (the title
/// compartment's divider is `(title_lines - 1, Solid)`).
#[derive(Debug, Clone)]
pub struct RecordSpec {
    /// Label lines forming the centered title compartment.
    pub title_lines: usize,
    /// Label line index and style of each divider, in source order.
    pub dividers: Vec<(usize, LineKind)>,
}

/// Box outline drawn around a node's label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// Plain rectangle (`[label]`).
    Rect,
    /// Rounded corners (`(label)`).
    Round,
    /// Stadium / pill (`([label])`).
    Stadium,
    /// Double-walled subroutine box (`[[label]]`).
    Subroutine,
    /// Circle (`((label))`).
    Circle,
    /// Database cylinder (`[(label)]`).
    Cylinder,
    /// Decision diamond (`{label}`).
    Diamond,
    /// Hexagon (`{{label}}`).
    Hexagon,
    /// Parallelogram leaning right (`[/label/]`).
    Para,
    /// Parallelogram leaning left (`[\label\]`).
    ParaBack,
    /// Class box with title and member compartments; see [`RecordSpec`].
    Record,
}

/// A directed connection between two endpoints.
#[derive(Debug, Clone)]
pub struct Edge {
    /// Endpoint the edge leaves from.
    pub from: Endpoint,
    /// Endpoint the edge points at.
    pub to: Endpoint,
    /// Line and termination styles for both ends.
    pub style: EdgeStyle,
    /// Label lines; `None` when the link is unlabeled.
    pub label: Option<Vec<String>>,
}

/// Either a node or a subgraph (mermaid allows edges to target subgraph ids).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Endpoint {
    /// A node, by id.
    Node(NodeId),
    /// A subgraph, by index into [`FlowDiagram::subgraphs`].
    Subgraph(usize),
}

/// Line style and the termination drawn at each end of an edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EdgeStyle {
    /// Stroke style of the edge line.
    pub line: LineKind,
    /// Termination at the `from` end (mermaid's `x--`/`o--` markers).
    pub tail: Head,
    /// Termination at the `to` end.
    pub head: Head,
}

/// Stroke style of a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    /// Normal single line (`---`).
    Solid,
    /// Dashed line (`-.-`).
    Dotted,
    /// Double line (`===`).
    Thick,
    /// No line drawn (`~~~`); the edge keeps its layout effects only.
    Invisible,
}

/// Arrowhead or termination drawn at the end of a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Head {
    /// Bare line end, no termination.
    None,
    /// Filled triangle (`-->`).
    Arrow,
    /// Thin open arrow (`->`).
    Open,
    /// Open circle (`o--`).
    Circle,
    /// Cross (`x--`).
    Cross,
    /// Hollow UML triangle (inheritance, realization).
    Triangle,
    /// Filled UML diamond (composition).
    Diamond,
    /// Hollow UML diamond (aggregation).
    HDiamond,
}

/// A clustered group of nodes (mermaid `subgraph`).
#[derive(Debug, Clone)]
pub struct Subgraph {
    /// Id, absent for anonymous subgraphs (declared without one).
    pub id: Option<NodeId>,
    /// Title lines; `None` when the subgraph is untitled.
    pub title: Option<Vec<String>>,
    /// Index into [`FlowDiagram::subgraphs`] if nested in another subgraph.
    pub parent: Option<usize>,
    /// Parsed but ignored in v1 (global-rank layout cannot honor it).
    pub direction: Option<Direction>,
}

/// A sequence diagram: participants and the statements between them.
#[derive(Debug, Clone)]
pub struct SeqDiagram {
    /// Participants in first-appearance order; implied participants are
    /// created on first use in a message.
    pub participants: Vec<Participant>,
    /// Statements in source order; frames nest their contents in
    /// [`SeqStmt::Frame`].
    pub statements: Vec<SeqStmt>,
    /// `autonumber` start value; `None` = off.
    pub autonumber: Option<u32>,
}

/// One lifeline.
#[derive(Debug, Clone)]
pub struct Participant {
    /// Id as written in the source.
    pub id: String,
    /// Display name lines; the id unless an `as` alias was given.
    pub display: Vec<String>,
    /// Header drawing style.
    pub kind: PartKind,
}

/// Header drawn for a participant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartKind {
    /// Rectangular header box (default, `participant`).
    Participant,
    /// Stick figure (`actor`).
    Actor,
}

/// One statement of a sequence diagram, in source order.
#[derive(Debug, Clone)]
pub enum SeqStmt {
    /// A message between two participants.
    Message {
        /// Sending participant.
        from: usize,
        /// Receiving participant.
        to: usize,
        /// Message text lines.
        text: Vec<String>,
        /// Line and arrowhead style.
        style: MsgStyle,
        /// Activation change on the sending side. Mermaid's `-` marker
        /// before the target deactivates the *source*.
        act_from: Act,
        /// Activation change on the receiving side (`+` marker).
        act_to: Act,
    },
    /// A note attached to one or two participants.
    Note {
        /// Where the note sits.
        anchor: NoteAnchor,
        /// Note text lines.
        text: Vec<String>,
    },
    /// A frame (`loop`, `alt`, ...) containing nested statements.
    Frame {
        /// Which frame box to draw.
        kind: FrameKind,
        /// Alternatives inside the frame; the first is the opening branch.
        branches: Vec<Branch>,
    },
    /// Activates the participant at this index.
    Activate(usize),
    /// Deactivates the participant at this index.
    Deactivate(usize),
}

/// One alternative inside a [`SeqStmt::Frame`].
#[derive(Debug, Clone)]
pub struct Branch {
    /// Branch label: the frame's opening label on the first branch, the
    /// `else`/`and`/`option` text on later ones; `None` when absent.
    pub label: Option<Vec<String>>,
    /// Statements of this branch.
    pub stmts: Vec<SeqStmt>,
}

/// Where a note is anchored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteAnchor {
    /// Left of one participant (index).
    Left(usize),
    /// Right of one participant (index).
    Right(usize),
    /// Over one participant, or spanning two (both indexes).
    Over(usize, Option<usize>),
}

/// Sequence message appearance: line kind + head kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MsgStyle {
    /// Line style (`-` solid, `--` dotted).
    pub line: LineKind,
    /// Arrowhead at the receiving end.
    pub head: Head,
}

/// Activation change on one end of a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    /// No change.
    None,
    /// Activate the participant (`+` marker).
    Activate,
    /// Deactivate the participant (`-` marker).
    Deactivate,
}

/// Kind of frame drawn around a [`SeqStmt::Frame`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameKind {
    /// `loop` — repeats while its condition holds.
    Loop,
    /// `opt` — optional block.
    Opt,
    /// `alt` — exactly one alternative runs.
    Alt,
    /// `par` — alternatives run in parallel.
    Par,
    /// `critical` — must succeed; `option` branches.
    Critical,
    /// `break` — aborts the flow when its condition holds.
    Break,
    /// `rect rgb(...)` blocks render their contents without a frame box.
    Transparent,
}

/// Per-parse options, shared by every frontend.
#[derive(Debug, Clone, Copy, Default)]
pub struct ParseOpts {
    /// Downgrade recoverable parse errors to warnings.
    pub lenient: bool,
}

/// A diagram frontend: recognizes one input format and lowers it into the
/// shared IR. The `Output` associated type keeps each frontend's own IR
/// type local to it — callers only ever see [`Diagram`].
///
/// Frontends live in their own crates (e.g. `mermaid`) and register in the
/// composition root's format dispatch; the trait is defined here so the
/// contract and the IR it produces travel together.
pub trait Frontend {
    /// The concrete IR this frontend produces.
    type Output: Into<Diagram>;

    /// Does this frontend handle a source whose first significant line is
    /// `first`?
    fn claims(&self, first: &str) -> bool;

    /// Parse `src` into `Self::Output`.
    ///
    /// # Errors
    ///
    /// Returns [`error::ParseError`] with 1-based line/col on malformed
    /// input; recoverable problems go to `warnings`.
    fn parse(
        &self,
        src: &str,
        opts: &ParseOpts,
        warnings: &mut error::Warnings,
    ) -> Result<Self::Output, error::ParseError>;
}

/// First line that is neither blank nor a `%%` comment.
///
/// Frontends claim input by inspecting this line, so blank lines and
/// Mermaid comments ahead of the header don't hide the format.
pub fn first_significant_line(src: &str) -> Option<&str> {
    src.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with("%%"))
}
