//! Sequence diagram parser: line-oriented scanner -> [`SeqDiagram`].
//!
//! Sequence syntax is `ident op ident : free-text-to-EOL`, so this is a plain
//! line scanner rather than a token-stream parser. Arrow operators are matched
//! longest-first at the earliest position.

use std::collections::HashMap;

use super::flow::process_label;
use diagram::{
    Act, Branch, FrameKind, Head, LineKind, MsgStyle, NoteAnchor, Participant, PartKind, SeqDiagram, SeqStmt,
};
use diagram::error::{ParseError, Warnings};

/// Parse a sequence diagram source into a [`SeqDiagram`].
///
/// Line-oriented: the first significant line must be the `sequenceDiagram`
/// header and each following line is one statement (message, note,
/// participant, frame keyword, ...). Participants mentioned only in
/// messages are created on first use. With `lenient` a statement that fails
/// to parse becomes a warning and parsing continues, otherwise the first
/// error aborts.
///
/// # Errors
///
/// Returns a [`ParseError`] with 1-based line/col on malformed input,
/// including an unterminated frame block. Recoverable problems in lenient
/// mode are collected in `warnings` instead.
pub fn parse_seq(src: &str, lenient: bool, warnings: &mut Warnings) -> Result<SeqDiagram, ParseError> {
    let mut p = SeqParser {
        participants: Vec::new(),
        pidx: HashMap::new(),
        top: Vec::new(),
        frames: Vec::new(),
        autonumber: None,
        lenient,
        warnings,
    };
    p.run(src)?;
    Ok(SeqDiagram { participants: p.participants, statements: p.top, autonumber: p.autonumber })
}

/// Accumulates branches while a `loop`/`alt`/... block is open; popped as
/// one [`SeqStmt::Frame`] when `end` closes it.
struct FrameBuilder {
    kind: FrameKind,
    branches: Vec<Branch>,
}

/// Line-scanner state for one sequence diagram; [`SeqParser::frames`] holds
/// the open block builders so nested statements route into the right branch.
struct SeqParser<'a> {
    participants: Vec<Participant>,
    pidx: HashMap<String, usize>,
    top: Vec<SeqStmt>,
    frames: Vec<FrameBuilder>,
    autonumber: Option<u32>,
    lenient: bool,
    warnings: &'a mut Warnings,
}

/// Arrow operators, longest first: scanning left to right, the first byte
/// position with any match takes the longest operator there (so `-->>` beats
/// the `-->` nested inside it).
const OPS: [&str; 10] = ["<<-->>", "<<->>", "-->>", "->>", "-->", "--x", "--)", "->", "-x", "-)"];

/// Locate the first arrow operator in `left` (see [`OPS`]): the earliest
/// byte position with any match wins, longest operator at that position.
fn find_op(left: &str) -> Option<(usize, &'static str)> {
    for (i, _) in left.char_indices() {
        for op in OPS {
            if left[i..].starts_with(op) {
                return Some((i, op));
            }
        }
    }
    None
}

impl<'a> SeqParser<'a> {
    fn run(&mut self, src: &str) -> Result<(), ParseError> {
        let mut first = true;
        for (i, raw) in src.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with("%%") {
                continue;
            }
            let lineno = (i + 1) as u32;
            if first {
                first = false;
                if line != "sequenceDiagram" {
                    return Err(ParseError::new(lineno, 1, "expected 'sequenceDiagram' header"));
                }
                continue;
            }
            if let Err(e) = self.statement(line, lineno) {
                if self.lenient {
                    self.warnings.push(format!("line {}: {} (skipped)", e.line, e.msg));
                } else {
                    return Err(e);
                }
            }
        }
        if first {
            return Err(ParseError::new(1, 1, "expected 'sequenceDiagram' header"));
        }
        if !self.frames.is_empty() {
            return Err(ParseError::new(src.lines().count() as u32, 1, "unterminated block (missing 'end')"));
        }
        Ok(())
    }

    fn statement(&mut self, line: &str, lineno: u32) -> Result<(), ParseError> {
        let (word, rest) = match line.split_once(' ') {
            Some((w, r)) => (w, r.trim()),
            None => (line, ""),
        };
        // Keywords are matched case-insensitively (mermaid accepts both).
        let word = word.to_lowercase();
        let kind_of = |w: &str| if w == "actor" { PartKind::Actor } else { PartKind::Participant };
        match word.as_str() {
            "participant" | "actor" => {
                let kind = kind_of(word.as_str());
                let (id, display) = match rest.split_once(" as ") {
                    Some((id, alias)) => (id.trim(), process_label(alias)),
                    None => (rest, Vec::new()),
                };
                if id.is_empty() {
                    return Err(ParseError::new(lineno, 1, format!("expected a name after '{word}'")));
                }
                match self.pidx.get(id) {
                    Some(&i) => {
                        if !display.is_empty() {
                            self.participants[i].display = display;
                        }
                        self.participants[i].kind = kind;
                    }
                    None => {
                        let display = if display.is_empty() { vec![id.to_string()] } else { display };
                        self.pidx.insert(id.to_string(), self.participants.len());
                        self.participants.push(Participant { id: id.to_string(), display, kind });
                    }
                }
                Ok(())
            }
            "autonumber" => {
                let start = if rest.is_empty() {
                    1
                } else {
                    rest.parse::<u32>().map_err(|_| ParseError::new(lineno, 1, "autonumber expects a number"))?
                };
                self.autonumber = Some(start);
                Ok(())
            }
            "activate" | "deactivate" => {
                let idx = self.participant(rest, lineno)?;
                let s = if word == "activate" { SeqStmt::Activate(idx) } else { SeqStmt::Deactivate(idx) };
                self.push(s);
                Ok(())
            }
            "note" => self.note(rest, lineno),
            "loop" => self.frame_start(FrameKind::Loop, rest),
            "opt" => self.frame_start(FrameKind::Opt, rest),
            "alt" => self.frame_start(FrameKind::Alt, rest),
            "par" => self.frame_start(FrameKind::Par, rest),
            "critical" => self.frame_start(FrameKind::Critical, rest),
            "break" => self.frame_start(FrameKind::Break, rest),
            "rect" => self.frame_start(FrameKind::Transparent, ""),
            "else" | "and" | "option" => {
                if self.frames.is_empty() {
                    return Err(ParseError::new(lineno, 1, format!("'{word}' outside of a block")));
                }
                let label = if rest.is_empty() { None } else { Some(process_label(rest)) };
                self.frames.last_mut().unwrap().branches.push(Branch { label, stmts: Vec::new() });
                Ok(())
            }
            "end" => {
                let f = self.frames.pop().ok_or_else(|| ParseError::new(lineno, 1, "unexpected 'end'"))?;
                self.push(SeqStmt::Frame { kind: f.kind, branches: f.branches });
                Ok(())
            }
            "title" => Ok(()), // ignored in v1
            _ => self.message(line, lineno),
        }
    }

    fn frame_start(&mut self, kind: FrameKind, label: &str) -> Result<(), ParseError> {
        let label = if label.is_empty() { None } else { Some(process_label(label)) };
        self.frames.push(FrameBuilder { kind, branches: vec![Branch { label, stmts: Vec::new() }] });
        Ok(())
    }

    /// Append a statement to the top level, or to the innermost open
    /// branch when inside a frame.
    fn push(&mut self, s: SeqStmt) {
        match self.frames.last_mut() {
            None => self.top.push(s),
            Some(f) => f.branches.last_mut().unwrap().stmts.push(s),
        }
    }

    fn participant(&mut self, id: &str, lineno: u32) -> Result<usize, ParseError> {
        if id.is_empty() {
            return Err(ParseError::new(lineno, 1, "expected a participant name"));
        }
        Ok(self.get_or_create(id))
    }

    fn get_or_create(&mut self, id: &str) -> usize {
        if let Some(&i) = self.pidx.get(id) {
            return i;
        }
        let i = self.participants.len();
        self.pidx.insert(id.to_string(), i);
        self.participants.push(Participant {
            id: id.to_string(),
            display: vec![id.to_string()],
            kind: PartKind::Participant,
        });
        i
    }

    fn note(&mut self, rest: &str, lineno: u32) -> Result<(), ParseError> {
        let Some((anchor_part, text)) = rest.split_once(':') else {
            return Err(ParseError::new(lineno, 1, "expected ':' in Note (e.g. 'Note over A: text')"));
        };
        let anchor_part = anchor_part.trim();
        let anchor = if let Some(r) = anchor_part.strip_prefix("left of ") {
            NoteAnchor::Left(self.participant(r.trim(), lineno)?)
        } else if let Some(r) = anchor_part.strip_prefix("right of ") {
            NoteAnchor::Right(self.participant(r.trim(), lineno)?)
        } else if let Some(r) = anchor_part.strip_prefix("over") {
            let ids: Vec<&str> = r.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
            match ids.as_slice() {
                [a] => NoteAnchor::Over(self.participant(a, lineno)?, None),
                [a, b] => NoteAnchor::Over(self.participant(a, lineno)?, Some(self.participant(b, lineno)?)),
                _ => {
                    return Err(ParseError::new(
                        lineno,
                        1,
                        "'Note over' expects one or two participants",
                    ))
                }
            }
        } else {
            return Err(ParseError::new(
                lineno,
                1,
                "expected 'left of', 'right of' or 'over' after 'Note'",
            ));
        };
        self.push(SeqStmt::Note { anchor, text: process_label(text) });
        Ok(())
    }

    fn message(&mut self, line: &str, lineno: u32) -> Result<(), ParseError> {
        let Some((left, text)) = line.split_once(':') else {
            return Err(ParseError::new(
                lineno,
                1,
                format!("expected a message like 'A->>B: text' (got '{line}')"),
            ));
        };
        // Leftmost position, longest operator at that position.
        let Some((idx, op)) = find_op(left) else {
            return Err(ParseError::new(lineno, 1, format!("expected a message operator in '{left}'")));
        };
        let from_id = left[..idx].trim();
        let mut to_id = left[idx + op.len()..].trim();
        if from_id.is_empty() || to_id.is_empty() {
            return Err(ParseError::new(lineno, 1, "message needs a participant on both sides of the arrow"));
        }
        // Activation markers prefix the target. Mermaid's stacked-activation
        // example ('Alice->>+John' twice, then two 'John-->>-Alice' replies)
        // only works if '+' activates the target and '-' deactivates the
        // SOURCE, so that is what we implement.
        let (act_from, act_to) = if to_id.starts_with('+') {
            (Act::None, Act::Activate)
        } else if to_id.starts_with('-') {
            (Act::Deactivate, Act::None)
        } else {
            (Act::None, Act::None)
        };
        to_id = to_id.trim_start_matches(['+', '-']);
        let (from, to) = (self.get_or_create(from_id), self.get_or_create(to_id));
        let style = match op {
            "->>" => MsgStyle { line: LineKind::Solid, head: Head::Arrow },
            "-->>" => MsgStyle { line: LineKind::Dotted, head: Head::Arrow },
            "->" => MsgStyle { line: LineKind::Solid, head: Head::Open },
            "-->" => MsgStyle { line: LineKind::Dotted, head: Head::Open },
            "-x" | "--x" => MsgStyle { line: if op == "-x" { LineKind::Solid } else { LineKind::Dotted }, head: Head::Cross },
            "-)" | "--)" => MsgStyle { line: if op == "-)" { LineKind::Solid } else { LineKind::Dotted }, head: Head::Open },
            "<<->>" => MsgStyle { line: LineKind::Solid, head: Head::Arrow },
            "<<-->>" => MsgStyle { line: LineKind::Dotted, head: Head::Arrow },
            _ => unreachable!(),
        };
        self.push(SeqStmt::Message { from, to, text: process_label(text), style, act_from, act_to });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use diagram::{FrameKind, NoteAnchor, PartKind};

    fn parse(src: &str) -> SeqDiagram {
        let mut w = Warnings::default();
        parse_seq(src, false, &mut w).unwrap()
    }

    // Operator spellings map to their line kind and head; participants are
    // created implicitly from message lines.
    #[test]
    fn basic_messages() {
        let d = parse("sequenceDiagram\nAlice->>Bob: Hello\nBob-->>Alice: Hi\nA->B: open\nC-->D: dotted open");
        assert_eq!(d.participants.len(), 6); // Alice, Bob, A, B, C, D
        assert_eq!(d.statements.len(), 4);
        let SeqStmt::Message { style, .. } = &d.statements[0] else { panic!() };
        assert_eq!(style.line, LineKind::Solid);
        assert_eq!(style.head, Head::Arrow);
        let SeqStmt::Message { style, .. } = &d.statements[1] else { panic!() };
        assert_eq!(style.line, LineKind::Dotted);
        let SeqStmt::Message { style, .. } = &d.statements[2] else { panic!() };
        assert_eq!(style.head, Head::Open);
    }

    // Without a declaration block, participants appear in first-use order —
    // the layout relies on it for lifeline placement.
    #[test]
    fn implied_participants_in_order() {
        let d = parse("sequenceDiagram\nA->>B: hi\nC->>A: yo");
        let ids: Vec<&str> = d.participants.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, vec!["A", "B", "C"]);
    }

    // 'as' sets the display name while the id stays the reference messages
    // use; 'actor' records the participant kind.
    #[test]
    fn aliases() {
        let d = parse("sequenceDiagram\nparticipant A as Alice\nactor B as Bob\nA->>B: hi");
        assert_eq!(d.participants[0].display, vec!["Alice"]);
        assert_eq!(d.participants[1].kind, PartKind::Actor);
        assert_eq!(d.participants[0].id, "A");
    }

    // Activation markers: '+' after the arrow activates the target, '-'
    // deactivates the SOURCE (mermaid's stacked-activation semantics); note
    // anchors cover 'over', 'left of' and 'right of'.
    #[test]
    fn activations_and_notes() {
        let d = parse("sequenceDiagram\nA->>+B: hi\nNote over A,B: shared\nNote left of A: L\nNote right of B: R\nB-->>-A: yo");
        let SeqStmt::Message { act_to, .. } = &d.statements[0] else { panic!() };
        assert_eq!(*act_to, Act::Activate);
        let SeqStmt::Note { anchor, .. } = &d.statements[1] else { panic!() };
        assert_eq!(*anchor, NoteAnchor::Over(0, Some(1)));
        let SeqStmt::Note { anchor, .. } = &d.statements[2] else { panic!() };
        assert_eq!(*anchor, NoteAnchor::Left(0));
        // 'B-->>-A' deactivates the SOURCE (B), per mermaid's stacked
        // activation example.
        let SeqStmt::Message { act_from, .. } = &d.statements[4] else { panic!() };
        assert_eq!(*act_from, Act::Deactivate);
    }

    // Frames nest: statements route into the innermost branch, 'else' opens
    // a new branch, and each 'end' closes one level.
    #[test]
    fn frames_nested() {
        let d = parse(
            "sequenceDiagram\nloop every minute\nA->>B: ping\nalt ok\nB-->>A: pong\nelse bad\nB-->>A: err\nend\nend\nA->>B: done",
        );
        assert_eq!(d.statements.len(), 2);
        let SeqStmt::Frame { kind, branches } = &d.statements[0] else { panic!() };
        assert_eq!(*kind, FrameKind::Loop);
        assert_eq!(branches.len(), 1);
        assert_eq!(branches[0].stmts.len(), 2);
        let SeqStmt::Frame { kind, branches } = &branches[0].stmts[1] else { panic!() };
        assert_eq!(*kind, FrameKind::Alt);
        assert_eq!(branches.len(), 2);
        assert_eq!(branches[1].label.as_deref(), Some(&["bad".to_string()][..]));
    }

    #[test]
    fn autonumber() {
        let d = parse("sequenceDiagram\nautonumber 5\nA->>B: hi");
        assert_eq!(d.autonumber, Some(5));
        let d = parse("sequenceDiagram\nautonumber\nA->>B: hi");
        assert_eq!(d.autonumber, Some(1));
    }

    // 'title' and 'rect' blocks are accepted and dropped in v1 — but rect
    // still pushes a frame so its 'end' consumes the block's statements.
    #[test]
    fn rect_and_title_ignored() {
        let d = parse("sequenceDiagram\ntitle My Title\nrect rgb(200, 150, 255)\nA->>B: hi\nend\nA->>B: yo");
        assert_eq!(d.statements.len(), 2);
    }

    #[test]
    fn cross_and_async_heads() {
        let d = parse("sequenceDiagram\nA-x B: c1\nA--x B: c2\nA-) B: c3\nA--) B: c4");
        let heads: Vec<Head> = d
            .statements
            .iter()
            .filter_map(|s| match s {
                SeqStmt::Message { style, .. } => Some(style.head),
                _ => None,
            })
            .collect();
        assert_eq!(heads, vec![Head::Cross, Head::Cross, Head::Open, Head::Open]);
        let lines: Vec<LineKind> = d
            .statements
            .iter()
            .filter_map(|s| match s {
                SeqStmt::Message { style, .. } => Some(style.line),
                _ => None,
            })
            .collect();
        assert_eq!(lines, vec![LineKind::Solid, LineKind::Dotted, LineKind::Solid, LineKind::Dotted]);
    }

    #[test]
    fn bidirectional() {
        let d = parse("sequenceDiagram\nA<<->>B: hi");
        assert_eq!(d.statements.len(), 1);
    }

    // Header and message-shape errors, an unterminated frame (error at end
    // of input) and 'else' outside any block must all fail in strict mode.
    #[test]
    fn errors() {
        let mut w = Warnings::default();
        assert!(parse_seq("flowchart TD\nA-->B", false, &mut w).is_err());
        assert!(parse_seq("sequenceDiagram\nA B: no arrow", false, &mut w).is_err());
        assert!(parse_seq("sequenceDiagram\nA->>B no colon", false, &mut w).is_err());
        assert!(parse_seq("sequenceDiagram\nloop x\nA->>B: hi", false, &mut w).is_err());
        assert!(parse_seq("sequenceDiagram\nelse x", false, &mut w).is_err());
    }

    #[test]
    fn comment_and_blank_lines() {
        let d = parse("sequenceDiagram\n%% comment\n\nA->>B: hi");
        assert_eq!(d.statements.len(), 1);
    }
}
