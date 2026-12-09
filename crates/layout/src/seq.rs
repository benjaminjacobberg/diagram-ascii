//! Sequence diagram layout: participants as columns, statements as rows.
//!
//! Pure row/column arithmetic: participants get x positions sized by header
//! and message-label widths; a top-down simulation assigns rows to messages,
//! notes, activation spans and (recursively) frames.

use diagram::{FrameKind, NoteAnchor, SeqDiagram, SeqStmt};
use diagram::error::Warnings;

use super::geom::{str_width, wrap_lines};
use super::{FrameDraw, MessageDraw, NoteDraw, Rect, SeqLayout};

/// Lay out a sequence diagram: participants as columns, statements as rows.
///
/// Recoverable problems (e.g. deactivating an inactive participant) are
/// appended to `warnings`.
pub fn layout_seq(sd: &SeqDiagram, opts: &LayoutOpts, warnings: &mut Warnings) -> SeqLayout {
    let np = sd.participants.len();
    if np == 0 {
        return SeqLayout {
            width: 0,
            height: 0,
            headers: Vec::new(),
            lifelines: Vec::new(),
            messages: Vec::new(),
            activations: Vec::new(),
            notes: Vec::new(),
            frames: Vec::new(),
        };
    }

    let disp: Vec<Vec<String>> =
        sd.participants.iter().map(|p| wrap_lines(&p.display, opts.wrap)).collect();
    let hw: Vec<i32> = disp
        .iter()
        .map(|l| (l.iter().map(|s| str_width(s)).max().unwrap_or(1) as i32 + 2).max(3))
        .collect();

    // Required width per adjacent pair from direct messages.
    let mut pair_need: HashMap<(usize, usize), i32> = HashMap::new();
    let mut spanning: Vec<(usize, usize, i32)> = Vec::new(); // (from, to, label width)
    collect_message_widths(&sd.statements, &mut pair_need, &mut spanning, opts.wrap);

    let mut base_gap = vec![0i32; np.saturating_sub(1)];
    let mut x = vec![0i32; np];
    x[0] = hw[0] / 2;
    for i in 1..np {
        let min_gap = (hw[i - 1] + hw[i]) / 2 + 2;
        let need = pair_need.get(&(i - 1, i)).copied().unwrap_or(0) + 4;
        base_gap[i - 1] = min_gap.max(need);
        x[i] = x[i - 1] + base_gap[i - 1];
    }
    // Spanning messages distribute their deficit across the gaps they cover.
    for _ in 0..2 {
        let mut gap_inc = vec![0i32; np.saturating_sub(1)];
        let mut changed = false;
        for &(a, b, lw) in &spanning {
            let (lo, hi) = (a.min(b), a.max(b));
            if hi == lo {
                continue;
            }
            let span = x[hi] - x[lo];
            let need = lw + 4;
            if span < need {
                changed = true;
                let deficit = need - span;
                let gaps = (hi - lo) as i32;
                let add = deficit / gaps;
                let rem = deficit % gaps;
                for (g, gi) in gap_inc.iter_mut().enumerate().skip(lo).take(hi - lo) {
                    *gi += add + if ((g - lo) as i32) < rem { 1 } else { 0 };
                }
            }
        }
        if !changed {
            break;
        }
        for i in 1..np {
            x[i] = x[i - 1] + base_gap[i - 1] + gap_inc[i - 1];
        }
    }

    let header_h: usize = disp.iter().map(|l| l.len() + 2).max().unwrap_or(0);
    let mut sim = Sim {
        y: header_h + 1,
        x: x.clone(),
        act_depth: vec![0; np],
        open_act: vec![None; np],
        activations: Vec::new(),
        messages: Vec::new(),
        notes: Vec::new(),
        frames: Vec::new(),
        counter: sd.autonumber.unwrap_or(1),
        autonumber: sd.autonumber.is_some(),
        wrap: opts.wrap,
        min_x: 0,
        max_x: 0,
        names: sd.participants.iter().map(|p| p.id.clone()).collect(),
        warn: Vec::new(),
    };
    sim.stmts(&sd.statements);
    let last_row = sim.y;
    // Close any activations left open.
    for p in 0..np {
        if sim.act_depth[p] > 0 {
            sim.deactivate(p, last_row);
        }
    }
    for w in sim.warn.drain(..) {
        warnings.push(w);
    }

    // Shift everything right if notes pushed past the left edge.
    let dx = -sim.min_x.min(0);
    if dx > 0 {
        for m in &mut sim.messages {
            m.x_from += dx;
            m.x_to += dx;
        }
        for n in &mut sim.notes {
            n.rect.x += dx;
        }
        for f in &mut sim.frames {
            f.rect.x += dx;
        }
        for xv in &mut sim.x {
            *xv += dx;
        }
    }

    // Header boxes.
    let headers: Vec<(Rect, Vec<String>)> = (0..np)
        .map(|i| {
            let h = disp[i].len() + 2;
            (Rect { x: sim.x[i] - hw[i] / 2, y: 0, w: hw[i] as usize, h }, disp[i].clone())
        })
        .collect();
    let header_h = headers.iter().map(|(r, _)| r.h).max().unwrap_or(0);

    let lifelines: Vec<(i32, usize, usize)> =
        (0..np).map(|i| (sim.x[i], header_h, last_row + 1)).collect();

    // Header boxes overhang their lifeline by half their width; the canvas
    // width is otherwise driven by messages/notes/frames and can end inside
    // the last header box (headers use the already-shifted sim.x, so no dx).
    let header_max = headers.iter().map(|(r, _)| r.x + r.w as i32).max().unwrap_or(0);
    let width = (sim.max_x + dx as i32 + 1).max(header_max + 1).max(1) as usize;
    let height = last_row + 3;

    SeqLayout {
        width,
        height,
        headers,
        lifelines,
        messages: sim.messages,
        activations: sim.activations,
        notes: sim.notes,
        frames: sim.frames,
    }
}

use std::collections::HashMap;

use super::LayoutOpts;

fn collect_message_widths(
    stmts: &[SeqStmt],
    pair_need: &mut HashMap<(usize, usize), i32>,
    spanning: &mut Vec<(usize, usize, i32)>,
    wrap: Option<usize>,
) {
    for s in stmts {
        match s {
            SeqStmt::Message { from, to, text, .. } => {
                let lines = wrap_lines(text, wrap);
                let lw = lines.iter().map(|l| str_width(l) as i32).max().unwrap_or(1);
                if from.abs_diff(*to) <= 1 {
                    let key = (*from.min(to), *from.max(to));
                    let e = pair_need.entry(key).or_insert(0);
                    *e = (*e).max(lw);
                } else {
                    spanning.push((*from, *to, lw));
                }
            }
            SeqStmt::Frame { branches, .. } => {
                for b in branches {
                    collect_message_widths(&b.stmts, pair_need, spanning, wrap);
                }
            }
            _ => {}
        }
    }
}

struct Sim {
    x: Vec<i32>,
    y: usize,
    act_depth: Vec<i32>,
    open_act: Vec<Option<usize>>,
    activations: Vec<(usize, usize, usize)>,
    messages: Vec<MessageDraw>,
    notes: Vec<NoteDraw>,
    frames: Vec<FrameDraw>,
    counter: u32,
    autonumber: bool,
    wrap: Option<usize>,
    min_x: i32,
    max_x: i32,
    names: Vec<String>,
    warn: Vec<String>,
}

impl Sim {
    fn mark_x(&mut self, x0: i32, x1: i32) {
        self.min_x = self.min_x.min(x0);
        self.max_x = self.max_x.max(x1);
    }

    fn stmts(&mut self, stmts: &[SeqStmt]) {
        for s in stmts {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, s: &SeqStmt) {
        match s {
            SeqStmt::Message { from, to, text, style, act_from, act_to } => {
                let lines = wrap_lines(text, self.wrap);
                let lw = lines.iter().map(|l| str_width(l) as i32).max().unwrap_or(1);
                if from == to {
                    // Self-message: label rows then a 2-row loop back.
                    let y0 = self.y;
                    let nlines = lines.len();
                    let cx = self.x[*from] + 2;
                    let number = self.take_number();
                    self.messages.push(MessageDraw {
                        y_label: y0,
                        y_arrow: y0 + nlines,
                        x_from: self.x[*from],
                        x_to: self.x[*from],
                        text: prefixed(lines, number),
                        style: *style,
                        number,
                        self_message: true,
                    });
                    self.mark_x(self.x[*from], cx + lw / 2 + 1);
                    self.y = y0 + nlines + 2 + 1;
                    self.apply_act(*from, *act_from, y0 + nlines);
                    self.apply_act(*to, *act_to, y0 + nlines);
                } else {
                    let d = (self.x[*to] - self.x[*from]).signum();
                    let tail = self.x[*from] + d * if self.act_depth[*from] > 0 { 1 } else { 0 };
                    // The head stops one column short of the target: its tip
                    // touches the lifeline or activation block without
                    // piercing it.
                    let mut head = self.x[*to] - d;
                    if head == tail {
                        // Degenerate one-column gap: keep a minimal line
                        // (head on the lifeline).
                        head = self.x[*to];
                    }
                    let y0 = self.y;
                    let nlines = lines.len();
                    let ya = y0 + nlines;
                    let number = self.take_number();
                    self.messages.push(MessageDraw {
                        y_label: y0,
                        y_arrow: ya,
                        x_from: tail,
                        x_to: head,
                        text: prefixed(lines, number),
                        style: *style,
                        number,
                        self_message: false,
                    });
                    let lo = tail.min(head);
                    let hi = tail.max(head);
                    self.mark_x(lo - lw.max(0), hi + 1);
                    self.y = ya + 2; // arrow row + spacer
                    self.apply_act(*from, *act_from, ya);
                    self.apply_act(*to, *act_to, ya);
                }
            }
            SeqStmt::Note { anchor, text } => {
                let lines = wrap_lines(text, self.wrap);
                let w = (lines.iter().map(|l| str_width(l) as i32).max().unwrap_or(1) + 2).max(3);
                let h = lines.len() + 2;
                let x0 = match anchor {
                    NoteAnchor::Left(p) => self.x[*p] - 2 - w + 1,
                    NoteAnchor::Right(p) => self.x[*p] + 2,
                    NoteAnchor::Over(p, None) => self.x[*p] - w / 2,
                    NoteAnchor::Over(p, Some(q)) => (self.x[*p] + self.x[*q]) / 2 - w / 2,
                };
                let rect = Rect { x: x0, y: self.y as i32, w: w as usize, h };
                self.notes.push(NoteDraw { rect, text: lines });
                self.mark_x(x0, x0 + w - 1);
                self.y += h + 1;
            }
            SeqStmt::Frame { kind, branches } => {
                let y_top = self.y;
                self.y += 1; // top border row
                let mut dividers: Vec<(usize, Option<String>)> = Vec::new();
                let body_empty = branches.iter().all(|b| b.stmts.is_empty());
                for (bi, branch) in branches.iter().enumerate() {
                    if bi > 0 {
                        dividers.push((self.y, branch.label.as_ref().map(|l| l.join(" ")).filter(|s| !s.is_empty())));
                        self.y += 1;
                    }
                    self.stmts(&branch.stmts);
                }
                if body_empty {
                    self.y += 1;
                }
                let y_bot = self.y;
                self.y += 1; // bottom border row
                // Extent: participants referenced by items inside the frame.
                let mut lo = i32::MAX;
                let mut hi = i32::MIN;
                for m in &self.messages {
                    if m.y_arrow > y_top && m.y_arrow < y_bot {
                        let lw = m.text.iter().map(|l| str_width(l) as i32).max().unwrap_or(0);
                        let cx = if m.self_message { m.x_from + 2 } else { (m.x_from + m.x_to) / 2 };
                        lo = lo.min((cx - lw / 2).min(m.x_from.min(m.x_to)));
                        hi = hi.max((cx + lw / 2 + 1).max(m.x_from.max(m.x_to)));
                    }
                }
                for n in &self.notes {
                    if n.rect.y >= y_top as i32 && n.rect.y < y_bot as i32 {
                        lo = lo.min(n.rect.x);
                        hi = hi.max(n.rect.x1());
                    }
                }
                for f in &self.frames {
                    if f.rect.y >= y_top as i32 && f.rect.y < y_bot as i32 {
                        lo = lo.min(f.rect.x);
                        hi = hi.max(f.rect.x1());
                    }
                }
                if lo > hi {
                    lo = *self.x.iter().min().unwrap_or(&0);
                    hi = *self.x.iter().max().unwrap_or(&0);
                }
                let rect = Rect {
                    x: lo - 2,
                    y: y_top as i32,
                    w: (hi - lo + 5) as usize,
                    h: (y_bot - y_top + 1),
                };
                let title = frame_title(*kind, branches.first().and_then(|b| b.label.clone()));
                let mut rect = rect;
                if let Some(t) = &title {
                    let need = str_width(t) + 4;
                    if need > rect.w {
                        let extra = (need - rect.w) as i32;
                        rect.x -= extra / 2;
                        rect.w = need;
                    }
                }
                self.frames.push(FrameDraw { rect, title, dividers });
                self.mark_x(rect.x, rect.x1());
            }
            SeqStmt::Activate(p) => self.activate(*p, self.y),
            SeqStmt::Deactivate(p) => self.deactivate(*p, self.y),
        }
    }

    fn take_number(&mut self) -> Option<u32> {
        if self.autonumber {
            let n = self.counter;
            self.counter += 1;
            Some(n)
        } else {
            None
        }
    }

    fn apply_act(&mut self, p: usize, act: diagram::Act, row: usize) {
        match act {
            diagram::Act::Activate => self.activate(p, row),
            diagram::Act::Deactivate => self.deactivate(p, row),
            diagram::Act::None => {}
        }
    }

    fn activate(&mut self, p: usize, row: usize) {
        self.act_depth[p] += 1;
        if self.open_act[p].is_none() {
            self.open_act[p] = Some(self.activations.len());
            self.activations.push((p, row, row));
        }
    }

    fn deactivate(&mut self, p: usize, row: usize) {
        if self.act_depth[p] == 0 {
            let name = self
                .names
                .get(p)
                .cloned()
                .unwrap_or_else(|| (p + 1).to_string());
            self.warn.push(format!("deactivate of inactive participant '{name}'"));
            return;
        }
        self.act_depth[p] -= 1;
        if self.act_depth[p] == 0
            && let Some(idx) = self.open_act[p].take() {
                self.activations[idx].2 = row;
            }
    }
}

fn prefixed(lines: Vec<String>, number: Option<u32>) -> Vec<String> {
    match number {
        Some(n) if !lines.is_empty() => {
            let mut out = lines;
            out[0] = format!("{n}. {}", out[0]);
            out
        }
        _ => lines,
    }
}

fn frame_title(kind: FrameKind, label: Option<Vec<String>>) -> Option<String> {
    let kw = match kind {
        FrameKind::Loop => "loop",
        FrameKind::Opt => "opt",
        FrameKind::Alt => "alt",
        FrameKind::Par => "par",
        FrameKind::Critical => "critical",
        FrameKind::Break => "break",
        FrameKind::Transparent => return None,
    };
    match label {
        Some(l) if !l.is_empty() => Some(format!("{kw}: {}", l.join(" "))),
        _ => Some(kw.to_string()),
    }
}
