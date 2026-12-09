//! Mermaid class diagram frontend: a line-oriented scanner.
//!
//! Class syntax is statement-per-line (unlike flowcharts' token soup):
//! `class` declarations with brace bodies, `X : member` lines, relations with
//! quoted cardinalities, notes, and namespace blocks. Everything lowers
//! directly into the flowchart IR: classes become record-shaped nodes,
//! namespaces become subgraphs, and relations become edges — inheritance and
//! realization run parent → child with the UML triangle as a tail arrowhead,
//! so parents rank above children.

use std::collections::HashMap;

use super::flow::split_br;
use diagram::{
    Direction, Edge, EdgeStyle, Endpoint, FlowDiagram, Head, LineKind, Node, NodeId, RecordSpec,
    Shape, Subgraph,
};
use diagram::error::{ParseError, Warnings};

/// Class member in input order.
#[derive(Debug, Clone)]
enum Member {
    Field(String),
    Method(String),
    Divider(LineKind),
}

/// One class being built; [`Parser::finish`] lowers it into a
/// [`Shape::Record`] node. `parent` is the namespace (subgraph) the class
/// was declared in, if any.
#[derive(Debug, Default)]
struct ClassBuilder {
    id: String,
    display: Option<String>,
    generic: Option<String>,
    stereotypes: Vec<String>,
    members: Vec<Member>,
    parent: Option<usize>,
}

/// What an open `{` belongs to: a class body (every line is a member) or a
/// namespace block (statements nest inside it).
#[derive(Clone, Copy)]
enum Ctx {
    Class(usize),
    Ns(usize),
}

/// Relation arrows, longest first so a scanner cannot match `--` inside
/// `-->`. Forms with the arrowhead on the left (`<|--`, `*--`, `o--`, `<..`,
/// `<|..`) keep the written order; forms with the arrowhead on the right
/// (`--|>`, `--*`, `--o`, `..|>`) swap so the parent/interface is the edge
/// source and ranks above.
const ARROWS: [&str; 13] = [
    "<|..", "<|--", "..|>", "--|>", "-->", "--*", "--o", "..>", "*--", "o--", "<..", "--", "..",
];

const SKIP_KEYWORDS: [&str; 9] = [
    "classDef",
    "cssClass",
    "style",
    "linkStyle",
    "click",
    "callback",
    "classList",
    "accTitle",
    "accDescr",
];

/// Parse a class diagram source into a [`FlowDiagram`].
///
/// Line-oriented: each line is one statement — a `class` declaration with an
/// optional brace body, an `X : member` line, a relation with optional
/// quoted cardinalities, a note, a `namespace` block, or a `direction`. With
/// `lenient` a line that fails to parse becomes a warning and parsing
/// continues, otherwise the first error aborts.
///
/// # Errors
///
/// Returns a [`ParseError`] with 1-based line/col on malformed input.
/// Recoverable problems in lenient mode are collected in `warnings`
/// instead.
pub fn parse_class(
    src: &str,
    lenient: bool,
    warnings: &mut Warnings,
) -> Result<FlowDiagram, ParseError> {
    let mut p = Parser {
        classes: Vec::new(),
        index: HashMap::new(),
        edges: Vec::new(),
        notes: Vec::new(),
        subs: Vec::new(),
        direction: Direction::Td,
        stack: Vec::new(),
    };
    for (i, raw) in src.lines().enumerate() {
        let line_no = (i + 1) as u32;
        let l = strip_comment(raw).trim();
        if l.is_empty() || l == "classDiagram" || l.starts_with("classDiagram-v2") {
            continue;
        }
        match p.line(l, line_no) {
            Ok(()) => {}
            Err(e) if lenient => {
                warnings.push(format!("class diagram: {e} (skipped)"));
            }
            Err(e) => return Err(e),
        }
    }
    p.finish()
}

/// Line-scanner state: classes accumulate as [`ClassBuilder`]s and lower
/// into the flowchart IR in [`Parser::finish`].
struct Parser {
    classes: Vec<ClassBuilder>,
    index: HashMap<String, usize>,
    edges: Vec<Edge>,
    /// `(target class id, text lines)`; `None` target = standalone note.
    notes: Vec<(Option<String>, Vec<String>)>,
    subs: Vec<Subgraph>,
    direction: Direction,
    stack: Vec<Ctx>,
}

impl Parser {
    fn line(&mut self, l: &str, line_no: u32) -> Result<(), ParseError> {
        let err = |col: u32, msg: String| ParseError::new(line_no, col, msg);
        if l == "}" {
            if self.stack.pop().is_none() {
                return Err(err(1, "unmatched '}'".into()));
            }
            return Ok(());
        }
        // Inside a class body every line is a member (stereotypes, `--`
        // dividers, fields, methods).
        if let Some(Ctx::Class(ci)) = self.stack.last().copied() {
            self.add_member(ci, l);
            return Ok(());
        }
        let first = l.split_whitespace().next().unwrap_or("");
        match first {
            "class" => return self.class_line(l, line_no),
            "note" => return self.note_line(l, line_no),
            "direction" => {
                let arg = l["direction".len()..].trim();
                let d = Direction::parse_mermaid(arg).ok_or_else(|| {
                    err(11, format!("unknown direction '{arg}' (TB, BT, LR, RL)"))
                })?;
                match self.stack.last() {
                    Some(Ctx::Ns(i)) => self.subs[*i].direction = Some(d),
                    Some(Ctx::Class(_)) => {
                        return Err(err(1, "'direction' inside a class body".into()));
                    }
                    None => self.direction = d,
                }
                return Ok(());
            }
            "namespace" => {
                let rest = l["namespace".len()..].trim();
                let rest = rest
                    .strip_suffix('{')
                    .ok_or_else(|| err(1, "namespace block must open with '{'".to_string()))?;
                let id = rest.trim();
                if id.is_empty() {
                    return Err(err(1, "namespace needs a name".into()));
                }
                let parent = self.current_ns();
                self.subs.push(Subgraph {
                    id: Some(NodeId(id.to_string())),
                    title: Some(vec![id.to_string()]),
                    parent,
                    direction: None,
                });
                self.stack.push(Ctx::Ns(self.subs.len() - 1));
                return Ok(());
            }
            kw if SKIP_KEYWORDS.contains(&kw) => return Ok(()),
            _ => {}
        }
        if let Some(edge) = self.relation_line(l, line_no)? {
            self.edges.push(edge);
            return Ok(());
        }
        // `X : member`
        if let Some(col) = l.find(':') {
            let id = l[..col].trim();
            if id.is_empty() {
                return Err(err((col + 1) as u32, "missing class before ':'".into()));
            }
            let ci = self.ensure(id, line_no, (col + 1) as u32)?;
            self.add_member(ci, &l[col + 1..]);
            return Ok(());
        }
        // `<<stereotype>> ClassName` (legacy annotation form)
        if l.starts_with("<<") {
            let end = l.find(">>").ok_or_else(|| err(1, "unterminated '<<'".into()))?;
            let st = l[2..end].trim().to_string();
            let id = l[end + 2..].trim();
            if id.is_empty() {
                return Err(err(1, "annotation needs a class name".into()));
            }
            let ci = self.ensure(id, line_no, 1)?;
            self.classes[ci].stereotypes.push(st);
            return Ok(());
        }
        Err(err(1, format!("unrecognized statement: {l}")))
    }

    fn class_line(&mut self, l: &str, line_no: u32) -> Result<(), ParseError> {
        let err = |col: u32, msg: String| ParseError::new(line_no, col, msg);
        let rest = l["class".len()..].trim_start();
        let id_end = rest
            .find(|c: char| c.is_whitespace() || "[~{\"<".contains(c))
            .unwrap_or(rest.len());
        let id = &rest[..id_end];
        if id.is_empty() {
            return Err(err(6, "class needs a name".into()));
        }
        let ci = self.ensure(id, line_no, 6)?;
        let mut rest = &rest[id_end..];
        let mut opens = false;
        loop {
            rest = rest.trim_start();
            if rest.is_empty() {
                break;
            }
            if let Some(r) = rest.strip_prefix('[') {
                let end = r.find(']').ok_or_else(|| err(1, "unterminated '['".into()))?;
                let mut disp = r[..end].trim().to_string();
                if disp.len() >= 2 && disp.starts_with('"') && disp.ends_with('"') {
                    disp = disp[1..disp.len() - 1].to_string();
                }
                self.classes[ci].display = Some(disp);
                rest = &r[end + 1..];
            } else if rest.starts_with("<<") {
                let end = rest
                    .find(">>")
                    .ok_or_else(|| err(1, "unterminated '<<'".into()))?;
                let st = rest[2..end].trim().to_string();
                self.classes[ci].stereotypes.push(st);
                rest = &rest[end + 2..];
            } else if rest.starts_with('~') {
                let end = rest[1..]
                    .find('~')
                    .ok_or_else(|| err(1, "unterminated generic '~'".into()))?;
                self.classes[ci].generic = Some(rest[1..1 + end].trim().to_string());
                rest = &rest[end + 2..];
            } else if let Some(r) = rest.strip_prefix('{') {
                opens = true;
                rest = r;
            } else {
                return Err(err(1, format!("unexpected text in class declaration: {rest}")));
            }
        }
        if opens {
            self.stack.push(Ctx::Class(ci));
        }
        Ok(())
    }

    fn note_line(&mut self, l: &str, line_no: u32) -> Result<(), ParseError> {
        let err = |col: u32, msg: String| ParseError::new(line_no, col, msg);
        let rest = l["note".len()..].trim();
        if let Some(r) = rest.strip_prefix("for ") {
            let toks = line_tokens(r);
            let target_pos = toks.iter().position(|t| !t.quoted).ok_or_else(|| {
                err(1, "note needs a target class".into())
            })?;
            let target = &toks[target_pos];
            self.ensure(target.text, line_no, 1)?;
            let text = text_of(&toks[target_pos + 1..]);
            self.notes.push((Some(target.text.to_string()), split_br(&text)));
            Ok(())
        } else {
            let toks = line_tokens(rest);
            let text = text_of(&toks);
            if text.is_empty() {
                return Err(err(1, "note needs text".into()));
            }
            self.notes.push((None, split_br(&text)));
            Ok(())
        }
    }

    /// Recognize a relation line; `Ok(None)` when the line has no arrow (the
    /// caller falls through to the member/annotation forms).
    fn relation_line(&mut self, l: &str, line_no: u32) -> Result<Option<Edge>, ParseError> {
        let err = |col: u32, msg: String| ParseError::new(line_no, col, msg);
        // Split the token stream around the first arrow (glued forms like
        // `A<|--B` included).
        let toks = line_tokens(l);
        let mut pre: Vec<LTok> = Vec::new();
        let mut post: Vec<LTok> = Vec::new();
        let mut arrow: Option<&'static str> = None;
        'outer: for t in &toks {
            if arrow.is_none() && !t.quoted {
                for a in ARROWS {
                    if let Some(p) = t.text.find(a) {
                        let (before, after) = (&t.text[..p], &t.text[p + a.len()..]);
                        if !before.is_empty() {
                            pre.push(LTok { text: before, quoted: false });
                        }
                        arrow = Some(a);
                        if !after.is_empty() {
                            post.push(LTok { text: after, quoted: false });
                        }
                        continue 'outer;
                    }
                }
            }
            if arrow.is_none() {
                pre.push(t.clone());
            } else {
                post.push(t.clone());
            }
        }
        let Some(arrow) = arrow else { return Ok(None) };
        let from = pre.iter().rev().find(|t| !t.quoted).ok_or_else(|| {
            err(1, format!("relation '{arrow}' is missing its left class"))
        })?;
        let to = post.iter().find(|t| !t.quoted).ok_or_else(|| {
            err(1, format!("relation '{arrow}' is missing its right class"))
        })?;
        // Cardinalities: quoted tokens adjacent to the arrow.
        let card_tail = pre.iter().rev().find(|t| t.quoted).map(|t| t.text.to_string());
        let card_head = post.iter().find(|t| t.quoted).map(|t| t.text.to_string());
        // Target id + label: a glued colon (`B: label`) splits at the colon,
        // otherwise a ':' token starts the label.
        let mut to_id = to.text.to_string();
        let mut label_text = String::new();
        let to_pos = post.iter().position(|t| std::ptr::eq(t, to)).unwrap();
        let mut rest: &[LTok] = &post[to_pos + 1..];
        if let Some(c) = to.text.find(':') {
            to_id = to.text[..c].to_string();
            label_text = to.text[c + 1..].trim().to_string();
        } else if rest.first().is_some_and(|t| !t.quoted && t.text.starts_with(':')) {
            let t0 = &rest[0];
            if t0.text.len() > 1 {
                label_text = t0.text[1..].trim().to_string();
            }
            rest = &rest[1..];
        }
        let parts: Vec<&str> = rest.iter().map(|t| t.text).collect();
        if !parts.is_empty() {
            if !label_text.is_empty() {
                label_text.push(' ');
            }
            label_text.push_str(&parts.join(" "));
        }
        // Cardinalities and the label share one line: edge labels have a
        // single slot, and a short vertical run cannot fit a stacked block.
        let mut text = String::new();
        if let Some(t) = card_tail {
            text.push_str(&t);
        }
        if !label_text.trim().is_empty() {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(label_text.trim());
        }
        if let Some(h) = card_head {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(&h);
        }
        let label = if text.is_empty() { None } else { Some(vec![text]) };

        self.ensure(from.text, line_no, 1)?;
        self.ensure(&to_id, line_no, 1)?;
        let (src, dst, style) = map_relation(arrow, from.text, &to_id);
        Ok(Some(Edge {
            from: Endpoint::Node(NodeId(src)),
            to: Endpoint::Node(NodeId(dst)),
            style,
            label,
        }))
    }

    fn ensure(&mut self, id: &str, line_no: u32, col: u32) -> Result<usize, ParseError> {
        if let Some(&i) = self.index.get(id) {
            return Ok(i);
        }
        if id.is_empty() {
            return Err(ParseError::new(line_no, col, "empty class name"));
        }
        let i = self.classes.len();
        self.classes.push(ClassBuilder {
            id: id.to_string(),
            parent: self.current_ns(),
            ..Default::default()
        });
        self.index.insert(id.to_string(), i);
        Ok(i)
    }

    fn add_member(&mut self, ci: usize, text: &str) {
        let t = text.trim();
        if t.is_empty() {
            return;
        }
        if t.starts_with("<<")
            && let Some(end) = t.find(">>")
        {
            self.classes[ci].stereotypes.push(t[2..end].trim().to_string());
            return;
        }
        if t.chars().all(|c| c == '-') {
            self.classes[ci].members.push(Member::Divider(LineKind::Solid));
            return;
        }
        if t.chars().all(|c| c == '.') {
            self.classes[ci].members.push(Member::Divider(LineKind::Dotted));
            return;
        }
        // Display text: generics `~T~` become `<T>`; a leading `~` visibility
        // marker is kept out of the conversion.
        let display = if let Some(rest) = t.strip_prefix('~') {
            format!("~{}", display_generics(rest))
        } else {
            display_generics(t)
        };
        let member = if display.contains('(') {
            Member::Method(display)
        } else {
            Member::Field(display)
        };
        self.classes[ci].members.push(member);
    }

    fn current_ns(&self) -> Option<usize> {
        self.stack.iter().rev().find_map(|c| match c {
            Ctx::Ns(i) => Some(*i),
            _ => None,
        })
    }

    /// Lower the accumulated builders, notes and edges into the flowchart
    /// IR: classes become record nodes, notes become invisible-edge
    /// attached rect nodes.
    fn finish(self) -> Result<FlowDiagram, ParseError> {
        let nodes: Vec<Node> = self
            .classes
            .iter()
            .map(|c| {
                let title = match (&c.display, &c.generic) {
                    (Some(d), Some(g)) => format!("{d}<{g}>"),
                    (Some(d), None) => d.clone(),
                    (None, Some(g)) => format!("{}<{g}>", c.id),
                    (None, None) => c.id.clone(),
                };
                let mut label: Vec<String> =
                    c.stereotypes.iter().map(|s| format!("<<{s}>>")).collect();
                label.push(title);
                let title_lines = label.len();
                let mut dividers: Vec<(usize, LineKind)> = Vec::new();
                let mut cur_kind: Option<bool> = None; // false = field, true = method
                for m in &c.members {
                    match m {
                        Member::Divider(k) => {
                            dividers.push((label.len() - 1, *k));
                            cur_kind = None;
                        }
                        Member::Field(t) => {
                            if cur_kind == Some(true) {
                                dividers.push((label.len() - 1, LineKind::Solid));
                            }
                            label.push(t.clone());
                            cur_kind = Some(false);
                        }
                        Member::Method(t) => {
                            if cur_kind == Some(false) {
                                dividers.push((label.len() - 1, LineKind::Solid));
                            }
                            label.push(t.clone());
                            cur_kind = Some(true);
                        }
                    }
                }
                if !c.members.is_empty() {
                    // The compartment divider under the title.
                    dividers.insert(0, (title_lines - 1, LineKind::Solid));
                }
                dividers.sort_by_key(|&(i, _)| i);
                dividers.dedup_by(|a, b| a.0 == b.0);
                Node {
                    id: NodeId(c.id.clone()),
                    label,
                    shape: Shape::Record,
                    parent: c.parent,
                    record: Some(RecordSpec { title_lines, dividers }),
                }
            })
            .collect();

        let mut note_nodes: Vec<Node> = Vec::new();
        let mut note_edges: Vec<Edge> = Vec::new();
        for (i, (target, text)) in self.notes.into_iter().enumerate() {
            let nid = format!("#note{i}");
            note_nodes.push(Node {
                id: NodeId(nid.clone()),
                label: text,
                shape: Shape::Rect,
                parent: None,
                record: None,
            });
            if let Some(t) = target {
                note_edges.push(Edge {
                    from: Endpoint::Node(NodeId(t)),
                    to: Endpoint::Node(NodeId(nid)),
                    style: EdgeStyle { line: LineKind::Invisible, tail: Head::None, head: Head::None },
                    label: None,
                });
            }
        }

        let mut nodes = nodes;
        nodes.extend(note_nodes);
        let mut edges = self.edges;
        edges.extend(note_edges);
        Ok(FlowDiagram { direction: self.direction, nodes, edges, subgraphs: self.subs })
    }
}

/// Which endpoints each relation's edge runs between, and its style.
/// Inheritance/realization swap so the parent/interface is the source and
/// ranks above; the UML triangle becomes a tail arrowhead pointing back at it.
fn map_relation(arrow: &str, from: &str, to: &str) -> (String, String, EdgeStyle) {
    let solid = |tail, head| EdgeStyle { line: LineKind::Solid, tail, head };
    let dotted = |tail, head| EdgeStyle { line: LineKind::Dotted, tail, head };
    let (src, dst, style) = match arrow {
        "<|--" => (from, to, solid(Head::Triangle, Head::None)),
        "--|>" => (to, from, solid(Head::Triangle, Head::None)),
        "*--" => (from, to, solid(Head::Diamond, Head::None)),
        "--*" => (to, from, solid(Head::Diamond, Head::None)),
        "o--" => (from, to, solid(Head::HDiamond, Head::None)),
        "--o" => (to, from, solid(Head::HDiamond, Head::None)),
        "-->" => (from, to, solid(Head::None, Head::Open)),
        "--" => (from, to, solid(Head::None, Head::None)),
        "..>" => (from, to, dotted(Head::None, Head::Open)),
        "..|>" => (to, from, dotted(Head::Triangle, Head::None)),
        "<|.." => (from, to, dotted(Head::Triangle, Head::None)),
        "<.." => (to, from, dotted(Head::None, Head::Open)),
        ".." => (from, to, dotted(Head::None, Head::None)),
        _ => unreachable!("unknown arrow {arrow}"),
    };
    (src.to_string(), dst.to_string(), style)
}

/// `List~int~` → `List<int>`; tildes alternate open/close.
fn display_generics(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut open = false;
    for c in s.chars() {
        if c == '~' {
            out.push(if open { '>' } else { '<' });
            open = !open;
        } else {
            out.push(c);
        }
    }
    out
}

/// Truncate at `%%` (a `%%{...}%%` directive is skipped wholesale).
fn strip_comment(line: &str) -> &str {
    let Some(p) = line.find("%%") else { return line };
    if line[p..].starts_with("%%{")
        && let Some(e) = line[p..].find("}%%")
    {
        return &line[..p + e + 3];
    }
    &line[..p]
}

/// A whitespace-delimited line token; `quoted` marks text that came from a
/// `"..."` span (and may contain spaces).
#[derive(Debug, Clone)]
struct LTok<'a> {
    text: &'a str,
    quoted: bool,
}

/// Split a line into whitespace-separated tokens; quoted spans (possibly
/// containing spaces) become single quoted tokens.
fn line_tokens<'a>(s: &'a str) -> Vec<LTok<'a>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let c = s[i..].chars().next().unwrap();
        if c.is_whitespace() {
            i += c.len_utf8();
            continue;
        }
        if c == '"' {
            let rest = &s[i + 1..];
            match rest.find('"') {
                Some(e) => {
                    out.push(LTok { text: &s[i + 1..i + 1 + e], quoted: true });
                    i = i + 1 + e + 1;
                }
                None => {
                    out.push(LTok { text: &s[i..], quoted: false });
                    i = s.len();
                }
            }
        } else {
            let start = i;
            while i < s.len() && !s[i..].chars().next().unwrap().is_whitespace() {
                i += s[i..].chars().next().unwrap().len_utf8();
            }
            out.push(LTok { text: &s[start..i], quoted: false });
        }
    }
    out
}

/// Join the remaining tokens into one text line (labels may contain spaces).
fn text_of(toks: &[LTok]) -> String {
    toks.iter().map(|t| t.text).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_ok(src: &str) -> FlowDiagram {
        let mut w = Warnings::default();
        parse_class(src, false, &mut w).unwrap()
    }

    // Each arrow spelling maps to endpoints and style; inheritance and
    // realization swap so the parent/interface is the edge source and ranks
    // above.
    #[test]
    fn relations_map_to_edges() {
        let fd = parse_ok("classDiagram\nA <|-- B\nC --|> D\nE *-- F\nG ..> H\nI .. J\n");
        let get = |from: &str, to: &str| {
            fd.edges
                .iter()
                .find(|e| matches!(&e.from, Endpoint::Node(n) if n.0 == from) && matches!(&e.to, Endpoint::Node(n) if n.0 == to))
                .unwrap_or_else(|| panic!("no edge {from}->{to}"))
        };
        // Inheritance: parent is the edge source, triangle at the tail.
        let e = get("A", "B");
        assert_eq!(e.style.tail, Head::Triangle);
        assert_eq!(e.style.line, LineKind::Solid);
        // Reversed inheritance swaps the endpoints.
        let e = get("D", "C");
        assert_eq!(e.style.tail, Head::Triangle);
        // Composition: diamond at the whole.
        assert_eq!(get("E", "F").style.tail, Head::Diamond);
        // Dependency: dotted with an open head.
        let e = get("G", "H");
        assert_eq!(e.style.line, LineKind::Dotted);
        assert_eq!(e.style.head, Head::Open);
        // Dotted link: no heads.
        let e = get("I", "J");
        assert_eq!(e.style.head, Head::None);
        assert_eq!(e.style.tail, Head::None);
    }

    // Cardinalities and the label share the edge's single label slot, in
    // tail, label, head order.
    #[test]
    fn cardinalities_join_the_label() {
        let fd = parse_ok("classDiagram\nA \"1\" --> \"0..*\" B : label\n");
        assert_eq!(fd.edges[0].label.as_deref(), Some(&["1 label 0..*".to_string()][..]));
    }

    // Class bodies, `X : member` lines and `~T~` generics all feed the same
    // record node: title line, members, and dividers inserted when the
    // member kind changes.
    #[test]
    fn members_and_generics() {
        let fd = parse_ok(
            "classDiagram\nclass Square~Shape~ {\nint id\nsetPoints(List~int~ points)\n--\n}\nSquare : -List~string~ messages$\n",
        );
        let n = fd.node_index("Square").unwrap();
        let label = &fd.nodes[n].label;
        assert_eq!(label[0], "Square<Shape>");
        assert_eq!(label[1], "int id");
        assert_eq!(label[2], "setPoints(List<int> points)");
        // The explicit `--` divider lands after the last member at that
        // point (the title, the field, the method — index 2).
        let rec = fd.nodes[n].record.as_ref().unwrap();
        assert!(rec.dividers.contains(&(2, LineKind::Solid)));
    }

    // A quoted display name replaces the id as the title and the stereotype
    // line is prepended, so the title block spans two lines.
    #[test]
    fn display_name_and_stereotype() {
        let fd = parse_ok("classDiagram\nclass Duck[\"Duck label\"] <<interface>>\n");
        let n = fd.node_index("Duck").unwrap();
        assert_eq!(fd.nodes[n].label, vec!["<<interface>>".to_string(), "Duck label".to_string()]);
        assert_eq!(fd.nodes[n].record.as_ref().unwrap().title_lines, 2);
    }

    // A namespace lowers to a subgraph and claims the classes declared
    // inside it; relations still resolve across the boundary.
    #[test]
    fn namespaces_become_subgraphs() {
        let fd = parse_ok(
            "classDiagram\nnamespace P {\nclass A\n}\nclass B\nB --> A\n",
        );
        assert_eq!(fd.subgraphs.len(), 1);
        assert_eq!(fd.subgraphs[0].title.as_deref(), Some(&["P".to_string()][..]));
        let a = fd.node_index("A").unwrap();
        assert_eq!(fd.nodes[a].parent, Some(0));
        assert_eq!(fd.node_index("B").unwrap(), 1);
    }

    // In lenient mode a bad line becomes a warning and parsing continues
    // with the following lines.
    #[test]
    fn lenient_skips_bad_lines() {
        let mut w = Warnings::default();
        let fd = parse_class("classDiagram\nA <|\nA <|-- B\n", true, &mut w).unwrap();
        assert!(!w.is_empty());
        assert_eq!(fd.edges.len(), 1);
    }

    #[test]
    fn strict_rejects_bad_lines() {
        let mut w = Warnings::default();
        assert!(parse_class("classDiagram\nA <|\n", false, &mut w).is_err());
    }

    // Styling directives are dropped silently, matching the flowchart
    // parser's treatment of the same keywords.
    #[test]
    fn skip_keywords_are_ignored() {
        let fd = parse_ok(
            "classDiagram\nclassDef cls fill:#f9f\nstyle A fill:red\nclick A \"http://x\"\nA <|-- B\n",
        );
        assert_eq!(fd.edges.len(), 1);
    }
}
