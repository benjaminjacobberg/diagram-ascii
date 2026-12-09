//! Flowchart grammar: token stream -> [`FlowDiagram`].
//!
//! Recursive descent, one statement per line (separated by `Newline`/`Semi`).
//! Label text is rebuilt from token runs using each token's `space_before`
//! flag so adjacency like `a&amp;b` survives (the lexer already decoded the
//! entity into an `&` ident token).

use std::collections::HashMap;

use super::lexer::{Half, Tok, TokKind};
use diagram::{Direction, Endpoint, Edge, EdgeStyle, FlowDiagram, Head, Node, NodeId, Shape, Subgraph};
use diagram::error::{ParseError, Warnings};

/// Parse flowchart tokens into a [`FlowDiagram`].
///
/// `toks` is the output of [`super::lexer::tokenize`]. Statements are read
/// one per line (`Newline`/`Semi` separated); with `lenient` a statement
/// that fails to parse becomes a warning and the rest of its line is
/// skipped, otherwise the first error aborts the parse.
///
/// # Errors
///
/// Returns a [`ParseError`] with 1-based line/col on malformed input.
/// Recoverable problems in lenient mode are collected in `warnings`
/// instead.
pub fn parse_flow(toks: &[Tok], lenient: bool, warnings: &mut Warnings) -> Result<FlowDiagram, ParseError> {
    let mut p = Parser {
        toks,
        pos: 0,
        direction: Direction::Td,
        lenient,
        nodes: Vec::new(),
        node_idx: HashMap::new(),
        edges: Vec::new(),
        subgraphs: Vec::new(),
        subgraph_idx: HashMap::new(),
        stack: Vec::new(),
        warnings,
    };
    p.parse()?;
    p.finish()
}

/// Recursive-descent parser state for one flowchart.
struct Parser<'a> {
    toks: &'a [Tok],
    pos: usize,
    direction: Direction,
    lenient: bool,
    nodes: Vec<Node>,
    node_idx: HashMap<String, usize>,
    edges: Vec<Edge>,
    subgraphs: Vec<Subgraph>,
    subgraph_idx: HashMap<String, usize>,
    /// Open subgraphs by index, innermost last: new nodes and subgraphs
    /// record `stack.last()` as their parent.
    stack: Vec<usize>,
    warnings: &'a mut Warnings,
}

/// Node shape brackets as `(opener, closer, shape)` triples, looked up by
/// opener; the closer terminates the label run inside the shape.
const SHAPE_OPENERS: [(TokKind, TokKind, Shape); 10] = [
    (TokKind::LRect, TokKind::RRect, Shape::Rect),
    (TokKind::LRound, TokKind::RRound, Shape::Round),
    (TokKind::LStadium, TokKind::RStadium, Shape::Stadium),
    (TokKind::LSub, TokKind::RSub, Shape::Subroutine),
    (TokKind::LCircle, TokKind::RCircle, Shape::Circle),
    (TokKind::LCyl, TokKind::RCyl, Shape::Cylinder),
    (TokKind::LDiamond, TokKind::RDiamond, Shape::Diamond),
    (TokKind::LHex, TokKind::RHex, Shape::Hexagon),
    (TokKind::LPara, TokKind::RPara, Shape::Para),
    (TokKind::LParaBack, TokKind::RParaBack, Shape::ParaBack),
];

impl<'a> Parser<'a> {
    fn peek(&self, k: usize) -> Option<&Tok> {
        self.toks.get(self.pos + k)
    }

    fn peek_kind(&self, k: usize) -> Option<&TokKind> {
        self.peek(k).map(|t| &t.kind)
    }

    fn bump(&mut self) -> Tok {
        let t = self.toks[self.pos].clone();
        self.pos += 1;
        t
    }

    fn err(&self, tok: Option<&Tok>, msg: impl Into<String>) -> ParseError {
        match tok {
            Some(t) => ParseError::new(t.line, t.col, msg),
            None => match self.toks.last() {
                Some(t) => ParseError::new(t.line, t.col, msg),
                None => ParseError::new(1, 1, msg),
            },
        }
    }

    fn here(&self) -> ParseError {
        let msg = match self.peek(0) {
            Some(t) => format!("unexpected {}", describe(&t.kind)),
            None => "unexpected end of input".into(),
        };
        self.err(self.peek(0), msg)
    }

    fn skip_seps(&mut self) {
        while matches!(self.peek_kind(0), Some(TokKind::Newline) | Some(TokKind::Semi)) {
            self.pos += 1;
        }
    }

    fn skip_line(&mut self) {
        while self.peek_kind(0).is_some() {
            let is_nl = matches!(self.peek_kind(0), Some(TokKind::Newline));
            self.pos += 1;
            if is_nl {
                break;
            }
        }
    }

    fn at_eof(&self) -> bool {
        self.pos >= self.toks.len()
    }

    fn parse(&mut self) -> Result<(), ParseError> {
        self.skip_seps();
        // Header: `flowchart DIR` / `graph DIR` (direction optional, default TB).
        let header_ok = matches!(self.peek_kind(0), Some(TokKind::Ident(s)) if s == "flowchart" || s == "graph");
        if !header_ok {
            return Err(self.err(
                self.peek(0),
                "expected a diagram header ('flowchart TD', 'sequenceDiagram', ...)",
            ));
        }
        self.bump();
        if let Some(TokKind::Ident(s)) = self.peek_kind(0)
            && let Some(d) = Direction::parse_mermaid(s) {
                self.bump();
                self.direction = d;
            }
        self.statements(None)
    }

    fn statements(&mut self, sub: Option<usize>) -> Result<(), ParseError> {
        loop {
            self.skip_seps();
            if self.at_eof() {
                if sub.is_some() {
                    return Err(self.err(None, "unterminated subgraph (missing 'end')"));
                }
                return Ok(());
            }
            match self.peek_kind(0) {
                Some(TokKind::Ident(s)) if s == "end" => {
                    if sub.is_some() {
                        self.bump();
                        return Ok(());
                    }
                    return Err(self.err(self.peek(0), "unexpected 'end'"));
                }
                Some(TokKind::Ident(s)) if s == "subgraph" => {
                    self.subgraph_block()?;
                }
                Some(TokKind::Ident(s)) if s == "direction" => {
                    let t = self.bump();
                    let dir = match self.peek_kind(0) {
                        Some(TokKind::Ident(s)) => Direction::parse_mermaid(s),
                        _ => None,
                    };
                    match dir {
                        Some(d) => {
                            self.bump();
                            if let Some(idx) = sub {
                                self.subgraphs[idx].direction = Some(d);
                                self.warnings.push(format!(
                                    "line {}: subgraph direction is not supported yet; ignoring",
                                    t.line
                                ));
                            } else {
                                self.warnings
                                    .push(format!("line {}: 'direction' outside a subgraph is ignored", t.line));
                            }
                        }
                        None => return Err(self.err(self.peek(0), "expected a direction (TB, BT, LR, RL)")),
                    }
                }
                Some(TokKind::Ident(s)) if s == "flowchart" || s == "graph" => {
                    return Err(self.err(self.peek(0), "unexpected diagram header"));
                }
                Some(TokKind::Ident(_)) => {
                    if let Err(e) = self.flow_statement() {
                        if self.lenient {
                            self.warnings.push(format!("line {}: {} (skipped)", e.line, e.msg));
                            self.skip_line();
                        } else {
                            return Err(e);
                        }
                    }
                }
                Some(_) => return Err(self.here()),
                None => unreachable!(),
            }
        }
    }

    /// node/edge statement: `term (& term)* (link term (& term)*)*`
    fn flow_statement(&mut self) -> Result<(), ParseError> {
        let mut lefts = vec![self.parse_term()?];
        while matches!(self.peek_kind(0), Some(TokKind::Amp)) {
            // Only a conjunction if an ident follows ('A & B --> C').
            if !matches!(self.peek_kind(1), Some(TokKind::Ident(_))) {
                break;
            }
            self.bump();
            lefts.push(self.parse_term()?);
        }
        let mut last_left = lefts.last().unwrap().clone();
        let mut first_link = true;
        loop {
            // Tail marker: a glued bare 'x'/'o' before a link (x--x, o--o).
            let mut tail = Head::None;
            if let Some(TokKind::Ident(s)) = self.peek_kind(0) {
                // The marker is glued to the link ('x--x'), not to the
                // previous node ('A x--x B' is fine).
                if (s == "x" || s == "o")
                    && self.peek(1).is_some_and(|t| t.is_link() && !t.space_before)
                {
                    tail = if s == "x" { Head::Cross } else { Head::Circle };
                    self.bump();
                }
            }
            let Some(TokKind::Link(_)) = self.peek_kind(0) else {
                if tail != Head::None {
                    return Err(self.err(self.peek(0), "expected link after tail marker"));
                }
                if matches!(self.peek_kind(0), Some(TokKind::Ident(_)) | Some(TokKind::Str(_))) {
                    return Err(self.err(self.peek(0), "expected a link between nodes"));
                }
                break;
            };
            let (style, label) = self.read_link(tail)?;
            let mut rights = vec![self.parse_term()?];
            while matches!(self.peek_kind(0), Some(TokKind::Amp)) {
                if !matches!(self.peek_kind(1), Some(TokKind::Ident(_))) {
                    break;
                }
                self.bump();
                rights.push(self.parse_term()?);
            }
            // The first link fans out from every left-hand term; chained
            // links continue from the last right-hand term.
            let sources = if first_link { lefts.clone() } else { vec![last_left.clone()] };
            first_link = false;
            for src in &sources {
                for r in &rights {
                    self.edges.push(Edge {
                        from: Endpoint::Node(NodeId(src.clone())),
                        to: Endpoint::Node(NodeId(r.clone())),
                        style,
                        label: label.clone(),
                    });
                }
            }
            last_left = rights.last().unwrap().clone();
        }
        Ok(())
    }

    /// Reads a link token plus optional label. Returns the effective style
    /// (tail head from the marker, line/head from the closing token) and the
    /// processed label if present.
    fn read_link(&mut self, tail: Head) -> Result<(EdgeStyle, Option<Vec<String>>), ParseError> {
        let t = self.bump();
        let TokKind::Link(spec) = t.kind else { unreachable!() };
        match spec.half {
            Half::Full => {
                let mut label = None;
                if matches!(self.peek_kind(0), Some(TokKind::Pipe)) {
                    self.bump();
                    label = Some(self.pipe_label(t.line, t.col)?);
                }
                Ok((EdgeStyle { line: spec.line, tail, head: spec.head }, label))
            }
            Half::Open => {
                // Label-vs-target: greedily collect text tokens; if a link
                // token follows the run, it was a label and the link closes
                // it. Otherwise the run must be exactly one ident: the edge
                // target (a plain `---` link).
                let mut run: Vec<Tok> = Vec::new();
                while let Some(k) = self.peek_kind(0) {
                    match k {
                        TokKind::Ident(_) | TokKind::Str(_) | TokKind::Br | TokKind::Colon | TokKind::Amp => {
                            run.push(self.bump());
                        }
                        _ => break,
                    }
                }
                if !run.is_empty() && self.peek(0).is_some_and(|t| t.is_link()) {
                    let closer = self.bump();
                    let TokKind::Link(cspec) = closer.kind else { unreachable!() };
                    let text = join_label(&run);
                    Ok((
                        EdgeStyle { line: cspec.line, tail, head: cspec.head },
                        Some(process_label(&text)),
                    ))
                } else if run.len() == 1 && matches!(&run[0].kind, TokKind::Ident(_)) {
                    self.pos -= 1; // push the target ident back
                    Ok((EdgeStyle { line: spec.line, tail, head: spec.head }, None))
                } else if run.is_empty() {
                    Ok((EdgeStyle { line: spec.line, tail, head: spec.head }, None))
                } else {
                    Err(self.err(
                        self.peek(0),
                        "expected closing link after label text (e.g. '-- text -->')",
                    ))
                }
            }
            Half::Close => Err(self.err(Some(&t), "unexpected '.->' without an opening '-.'")),
        }
    }

    fn pipe_label(&mut self, line: u32, col: u32) -> Result<Vec<String>, ParseError> {
        let mut run: Vec<Tok> = Vec::new();
        loop {
            match self.peek_kind(0) {
                Some(TokKind::Pipe) => {
                    self.bump();
                    break;
                }
                Some(TokKind::Newline) | None => {
                    return Err(ParseError::new(line, col, "unterminated '|label|' (missing '|')"));
                }
                Some(_) => run.push(self.bump()),
            }
        }
        Ok(process_label(&join_label(&run)))
    }

    /// One node term: `id` with an optional shape. Creates or updates the
    /// node in the IR (last label/shape wins; first parent wins).
    fn parse_term(&mut self) -> Result<String, ParseError> {
        let Some(TokKind::Ident(id)) = self.peek_kind(0).cloned() else {
            return Err(self.err(self.peek(0), "expected a node id"));
        };
        self.bump();
        // Optional shape.
        if let Some(k) = self.peek_kind(0)
            && let Some((_, closer, shape)) = SHAPE_OPENERS.iter().find(|(open, _, _)| *open == *k) {
                self.bump();
                let mut run: Vec<Tok> = Vec::new();
                loop {
                    match self.peek_kind(0) {
                        None | Some(TokKind::Newline) => {
                            return Err(self.err(self.peek(0), format!("unterminated shape (missing '{}')", closer_text(closer))));
                        }
                        Some(kk) if *kk == *closer => {
                            self.bump();
                            break;
                        }
                        Some(_) => run.push(self.bump()),
                    }
                }
                let label = process_label(&join_label(&run));
                self.declare(&id, Some(label), Some(*shape));
                return Ok(id);
            }
        // Bare reference: a new node shows its id as the label (mermaid
        // parity); an existing node keeps its declared label.
        if self.node_idx.contains_key(&id) {
            self.declare(&id, None, None);
        } else {
            self.declare(&id, Some(vec![id.clone()]), None);
        }
        Ok(id)
    }

    fn declare(&mut self, id: &str, label: Option<Vec<String>>, shape: Option<Shape>) {
        match self.node_idx.get(id) {
            Some(&i) => {
                if let Some(l) = label {
                    self.nodes[i].label = l;
                }
                if let Some(s) = shape {
                    self.nodes[i].shape = s;
                }
                // A reference inside a subgraph claims the node (mermaid
                // renders it inside the container).
                if self.nodes[i].parent.is_none() {
                    self.nodes[i].parent = self.stack.last().copied();
                }
            }
            None => {
                let i = self.nodes.len();
                self.nodes.push(Node {
                    id: NodeId(id.to_string()),
                    label: label.unwrap_or_default(),
                    shape: shape.unwrap_or(Shape::Rect),
                    parent: self.stack.last().copied(),
                    record: None,
                });
                self.node_idx.insert(id.to_string(), i);
            }
        }
    }

    /// `subgraph [id] [title]? ... end`
    fn subgraph_block(&mut self) -> Result<(), ParseError> {
        self.bump(); // 'subgraph'
        let mut id: Option<String> = None;
        let mut title: Option<Vec<String>> = None;
        // Header text: tokens until newline/semi or a '[title]' bracket.
        let mut run: Vec<Tok> = Vec::new();
        while let Some(k) = self.peek_kind(0) {
            match k {
                TokKind::Ident(_) | TokKind::Str(_) | TokKind::Br | TokKind::Colon | TokKind::Amp => {
                    run.push(self.bump());
                }
                TokKind::LRect => break,
                _ => break,
            }
        }
        if !run.is_empty() {
            let text = join_label(&run);
            id = Some(text.clone());
            title = Some(process_label(&text));
        }
        if matches!(self.peek_kind(0), Some(TokKind::LRect)) {
            self.bump();
            let mut trun: Vec<Tok> = Vec::new();
            loop {
                match self.peek_kind(0) {
                    Some(TokKind::RRect) => {
                        self.bump();
                        break;
                    }
                    None | Some(TokKind::Newline) => {
                        return Err(self.err(self.peek(0), "unterminated subgraph title (missing ']')"));
                    }
                    Some(_) => trun.push(self.bump()),
                }
            }
            title = Some(process_label(&join_label(&trun)));
        }
        let sidx = self.subgraphs.len();
        self.subgraphs.push(Subgraph {
            id: id.clone().map(NodeId),
            title,
            parent: self.stack.last().copied(),
            direction: None,
        });
        if let Some(id) = id {
            self.subgraph_idx.insert(id, sidx);
        }
        self.stack.push(sidx);
        let res = self.statements(Some(sidx));
        self.stack.pop();
        res
    }

    fn finish(mut self) -> Result<FlowDiagram, ParseError> {
        // Edge endpoints that name a subgraph id refer to the subgraph.
        let sub_ids: Vec<(String, usize)> = self
            .subgraphs
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.id.as_ref().map(|id| (id.0.clone(), i)))
            .collect();
        for edge in &mut self.edges {
            for ep in [&mut edge.from, &mut edge.to] {
                if let Endpoint::Node(id) = ep
                    && let Some((_, sgi)) = sub_ids.iter().find(|(sid, _)| sid == &id.0) {
                        *ep = Endpoint::Subgraph(*sgi);
                    }
            }
        }
        // Nodes created by endpoint references to subgraph ids are phantoms;
        // the subgraph takes precedence.
        let is_phantom: Vec<bool> = self
            .nodes
            .iter()
            .map(|n| sub_ids.iter().any(|(sid, _)| *sid == n.id.0))
            .collect();
        let nodes: Vec<Node> = self
            .nodes
            .into_iter()
            .zip(is_phantom)
            .filter_map(|(n, phantom)| if phantom { None } else { Some(n) })
            .collect();
        Ok(FlowDiagram {
            direction: self.direction,
            nodes,
            edges: self.edges,
            subgraphs: self.subgraphs,
        })
    }
}

/// Rebuild label text from a token run, preserving adjacency via
/// `space_before`.
pub fn join_label(toks: &[Tok]) -> String {
    let mut out = String::new();
    for (i, t) in toks.iter().enumerate() {
        if i > 0 && t.space_before {
            out.push(' ');
        }
        out.push_str(&t.text());
    }
    out
}

/// Decode HTML entities and split on `<br>` variants; trims each line.
pub fn process_label(s: &str) -> Vec<String> {
    let decoded = decode_entities(s);
    split_br(&decoded)
        .into_iter()
        .map(|l| l.trim().to_string())
        .collect()
}

/// Decode the HTML entities mermaid allows in labels; other text passes
/// through unchanged.
fn decode_entities(s: &str) -> String {
    const ENT: [(&str, &str); 5] =
        [("&amp;", "&"), ("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&nbsp;", " ")];
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    'outer: while !rest.is_empty() {
        for (pat, rep) in ENT {
            if rest.starts_with(pat) {
                out.push_str(rep);
                rest = &rest[pat.len()..];
                continue 'outer;
            }
        }
        let ch = rest.chars().next().unwrap();
        out.push(ch);
        rest = &rest[ch.len_utf8()..];
    }
    out
}

/// Split label text on `<br>` variants (`<br>`, `<br/>`, `<br />`,
/// case-insensitive). Shared with the class scanner.
pub fn split_br(s: &str) -> Vec<String> {
    let lower = s.to_lowercase();
    let patterns = ["<br>", "<br/>", "<br />"];
    let mut parts = Vec::new();
    let mut start = 0;
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        // Only scan at char boundaries (labels may contain multi-byte chars).
        if !s.is_char_boundary(i) {
            i += 1;
            continue;
        }
        let mut hit: Option<usize> = None;
        for p in patterns {
            if lower[i..].starts_with(p) {
                hit = Some(p.len());
                break;
            }
        }
        if let Some(plen) = hit {
            parts.push(s[start..i].to_string());
            i += plen;
            start = i;
        } else {
            i += 1;
        }
    }
    parts.push(s[start..].to_string());
    parts
}

/// Human-readable form of a shape's closer token, for error messages.
fn closer_text(closer: &TokKind) -> &'static str {
    match closer {
        TokKind::RRect => "]",
        TokKind::RRound => ")",
        TokKind::RStadium => "])",
        TokKind::RSub => "]]",
        TokKind::RCircle => "))",
        TokKind::RCyl => ")]",
        TokKind::RDiamond => "}",
        TokKind::RHex => "}}",
        TokKind::RPara => "/]",
        TokKind::RParaBack => "\\]",
        _ => "]",
    }
}

/// Human-readable description of a token kind, for error messages.
fn describe(k: &TokKind) -> String {
    match k {
        TokKind::Ident(s) => format!("'{s}'"),
        TokKind::Str(s) => format!("string \"{s}\""),
        TokKind::Newline => "end of line".into(),
        TokKind::Link(_) => "a link operator".into(),
        TokKind::Amp => "'&'".into(),
        TokKind::Pipe => "'|'".into(),
        TokKind::Colon => "':'".into(),
        TokKind::Semi => "';'".into(),
        _ => "a bracket".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::lexer::tokenize;
    use super::*;
    use diagram::{Endpoint::*, LineKind, Shape};

    fn parse(src: &str) -> FlowDiagram {
        let mut w = Warnings::default();
        let toks = tokenize(src).unwrap();
        parse_flow(&toks, false, &mut w).unwrap()
    }

    fn parse_warn(src: &str) -> (FlowDiagram, Warnings) {
        let mut w = Warnings::default();
        let toks = tokenize(src).unwrap();
        let d = parse_flow(&toks, false, &mut w).unwrap();
        (d, w)
    }

    #[test]
    fn basic_chain() {
        let d = parse("flowchart TD\nA --> B --> C");
        assert_eq!(d.direction, Direction::Td);
        assert_eq!(d.nodes.len(), 3);
        assert_eq!(d.edges.len(), 2);
        assert_eq!(d.edges[0].from, Node(NodeId("A".into())));
        assert_eq!(d.edges[0].to, Node(NodeId("B".into())));
        assert_eq!(d.edges[1].from, Node(NodeId("B".into())));
    }

    // `TB` is a mermaid alias that normalizes to `Direction::Td` at parse
    // time; the other spellings map directly, and an omitted direction keeps
    // the `Td` default.
    #[test]
    fn direction_tb_alias_and_others() {
        assert_eq!(parse("flowchart TB\nA").direction, Direction::Td);
        assert_eq!(parse("flowchart LR\nA").direction, Direction::Lr);
        assert_eq!(parse("graph rl\nA").direction, Direction::Rl);
        assert_eq!(parse("flowchart\nA").direction, Direction::Td);
    }

    // '&' is a conjunction: the first link fans out from every left-hand
    // term, and a later link in the chain continues from the last right-hand
    // term.
    #[test]
    fn amp_conjunction() {
        let d = parse("flowchart TD\nA --> B & C\nA & D --> E");
        // A->B, A->C, A->E, D->E
        assert_eq!(d.edges.len(), 4);
        assert_eq!(d.edges[0].to, Node(NodeId("B".into())));
        assert_eq!(d.edges[1].to, Node(NodeId("C".into())));
        assert_eq!(d.edges[2].from, Node(NodeId("A".into())));
        assert_eq!(d.edges[3].from, Node(NodeId("D".into())));
    }

    // Exercises every opener/closer pair in [`SHAPE_OPENERS`], so a shape
    // added to the table has to be added here too.
    #[test]
    fn shapes() {
        let d = parse("flowchart TD\nA[rect]\nB(round)\nC([stad])\nD[[sub]]\nE((circ))\nF[(cyl)]\nG{diam}\nH{{hex}}\nI[/para/]\nJ[\\back\\]");
        let shapes: Vec<Shape> = d.nodes.iter().map(|n| n.shape).collect();
        assert_eq!(
            shapes,
            vec![
                Shape::Rect,
                Shape::Round,
                Shape::Stadium,
                Shape::Subroutine,
                Shape::Circle,
                Shape::Cylinder,
                Shape::Diamond,
                Shape::Hexagon,
                Shape::Para,
                Shape::ParaBack
            ]
        );
    }

    // Quoted labels keep their punctuation intact, and `<br>` splits a label
    // into stacked lines.
    #[test]
    fn node_labels() {
        let d = parse("flowchart TD\nA[hello world]\nB[\"quoted (label)\"]\nC[line1<br>line2]");
        assert_eq!(d.nodes[0].label, vec!["hello world"]);
        assert_eq!(d.nodes[1].label, vec!["quoted (label)"]);
        assert_eq!(d.nodes[2].label, vec!["line1", "line2"]);
    }

    // All four label spellings — `-- text -->`, `-->|text|`, `== text ==>`
    // and `-. text .->` — must yield the same processed label, with the line
    // kind taken from the link tokens.
    #[test]
    fn edge_label_forms() {
        let d = parse("flowchart TD\nA -- yes --> B\nC -->|no| D\nE == maybe ==> F\nG -. perhaps .-> H");
        assert_eq!(d.edges[0].label.as_deref(), Some(&["yes".to_string()][..]));
        assert_eq!(d.edges[1].label.as_deref(), Some(&["no".to_string()][..]));
        assert_eq!(d.edges[2].label.as_deref(), Some(&["maybe".to_string()][..]));
        assert_eq!(d.edges[3].label.as_deref(), Some(&["perhaps".to_string()][..]));
        assert_eq!(d.edges[2].style.line, LineKind::Thick);
        assert_eq!(d.edges[3].style.line, LineKind::Dotted);
    }

    // Text after an open link ('---') is collected greedily: a following
    // link token makes the run a label, a lone ident makes it the edge
    // target.
    #[test]
    fn open_link_vs_label_disambiguation() {
        // `A --- B` is a plain link to B...
        let d = parse("flowchart TD\nA --- B");
        assert_eq!(d.edges[0].to, Node(NodeId("B".into())));
        assert_eq!(d.edges[0].label, None);
        // ...but `A --- B --> C` makes B the label (mermaid parity).
        let d = parse("flowchart TD\nA --- B --> C");
        assert_eq!(d.edges[0].to, Node(NodeId("C".into())));
        assert_eq!(d.edges[0].label.as_deref(), Some(&["B".to_string()][..]));
        // multi-word labels
        let d = parse("flowchart TD\nA -- hello world --> B");
        assert_eq!(d.edges[0].label.as_deref(), Some(&["hello world".to_string()][..]));
    }

    // Tail markers ('x--x', 'o--o') are glued to the link; a spaced 'x'/'o'
    // is a node reference instead, and then two terms with no link between
    // them are a parse error (mermaid parity).
    #[test]
    fn tail_markers() {
        let d = parse("flowchart TD\nA x--x B\nC o--o D");
        assert_eq!(d.edges[0].style.tail, Head::Cross);
        assert_eq!(d.edges[0].style.head, Head::Cross);
        assert_eq!(d.edges[1].style.tail, Head::Circle);
        // A spaced 'x' before a link leaves two terms with no link between
        // them: a parse error (mermaid parity).
        let toks = tokenize("flowchart TD\nA x --> B").unwrap();
        let mut w = Warnings::default();
        assert!(parse_flow(&toks, false, &mut w).is_err());
    }

    // Bracketed and bare subgraph headers, and that nodes first declared
    // inside a subgraph become its children while earlier declarations keep
    // their parent.
    #[test]
    fn subgraphs() {
        let d = parse("flowchart TD\nA --> B\nsubgraph inner [Inner Title]\nB\nC\nend\nsubgraph outer\nD\nend");
        assert_eq!(d.subgraphs.len(), 2);
        assert_eq!(d.subgraphs[0].id.as_ref().map(|i| &i.0), Some(&"inner".to_string()));
        assert_eq!(d.subgraphs[0].title.as_deref(), Some(&["Inner Title".to_string()][..]));
        assert_eq!(d.subgraphs[1].title.as_deref(), Some(&["outer".to_string()][..]));
        // B and C are in 'inner'
        let b = d.node_index("B").unwrap();
        assert_eq!(d.nodes[b].parent, Some(0));
        let c = d.node_index("C").unwrap();
        assert_eq!(d.nodes[c].parent, Some(0));
        // A declared outside
        let a = d.node_index("A").unwrap();
        assert_eq!(d.nodes[a].parent, None);
    }

    // An edge endpoint naming a subgraph id refers to the subgraph, not to
    // a phantom node.
    #[test]
    fn edge_to_subgraph_id() {
        let d = parse("flowchart TD\nA --> grp\nsubgraph grp\nB\nend");
        assert_eq!(d.edges[0].to, Subgraph(0));
    }

    // '~~~' is the invisible link; the other spellings map to their line
    // kinds.
    #[test]
    fn invisible_and_styles() {
        let d = parse("flowchart TD\nA ~~~ B\nA --- C\nA ==> D\nA -.-> E");
        assert_eq!(d.edges[0].style.line, LineKind::Invisible);
        assert_eq!(d.edges[1].style.line, LineKind::Solid);
        assert_eq!(d.edges[2].style.line, LineKind::Thick);
        assert_eq!(d.edges[3].style.line, LineKind::Dotted);
    }

    // Styling and interaction statements are dropped, and silently so: a
    // warning for every styled mermaid file would be noise.
    #[test]
    fn ignorable_statements() {
        let (d, w) = parse_warn(
            "flowchart TD\nclassDef cls fill:#f9f\nstyle A fill:red\nclick A \"http://x\"\nA --> B\nlinkStyle 0 stroke:red",
        );
        assert_eq!(d.edges.len(), 1);
        assert!(w.is_empty(), "ignorable statements must not warn: {w:?}");
    }

    // '%%' comments (whole-line, trailing) and '%%{init}%%' directives are
    // stripped by the lexer and must not affect parsing.
    #[test]
    fn comments() {
        let (d, _) = parse_warn("flowchart TD\n%% hi\nA --> B %% bye\n%%{init: {}}%%");
        assert_eq!(d.edges.len(), 1);
    }

    // Fan-out and chaining mixed in one statement: 'A --> B & C --> D' is
    // A->B, A->C, then C->D.
    #[test]
    fn chained_amp_mixed() {
        let d = parse("flowchart TD\nA --> B & C --> D");
        // A->B, A->C, C->D
        assert_eq!(d.edges.len(), 3);
        assert_eq!(d.edges[2].from, Node(NodeId("C".into())));
    }

    #[test]
    fn errors_have_positions() {
        let toks = tokenize("flowchart TD\nA -->").unwrap();
        let mut w = Warnings::default();
        let e = parse_flow(&toks, false, &mut w).unwrap_err();
        assert_eq!(e.line, 2);
    }

    #[test]
    fn unterminated_subgraph() {
        let toks = tokenize("flowchart TD\nsubgraph s\nA --> B").unwrap();
        let mut w = Warnings::default();
        assert!(parse_flow(&toks, false, &mut w).is_err());
    }

    #[test]
    fn semicolons() {
        let d = parse("flowchart TD; A --> B; B --> C;");
        assert_eq!(d.edges.len(), 2);
    }
}
