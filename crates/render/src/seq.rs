//! Sequence diagram rendering: headers, lifelines, activations, messages,
//! notes and frames.

use super::canvas::Canvas;
use super::charset::{Charset, E, N, S, W};
use diagram::{Head, LineKind, MsgStyle};
use layout::{Rect, SeqLayout};

const MARGIN: i32 = 2;

/// Paint a sequence diagram layout onto a new [`Canvas`].
///
/// The grid is the layout size plus a blank margin on every side.
pub fn paint_seq(sl: &SeqLayout, cs: &Charset) -> Canvas {
    let mut cv = Canvas::new(sl.width + MARGIN as usize * 2, sl.height + MARGIN as usize * 2);
    let ox = MARGIN;
    let oy = MARGIN;

    // Participant header boxes.
    for (r, lines) in &sl.headers {
        let r = r.shift(ox, oy);
        let (x0, y0, x1, y1) = (r.x, r.y, r.x1(), r.y1());
        cv.box_border(x0, y0, x1, y1, cs.rect_corners, cs);
        let interior = (x1 - x0 - 1).max(0);
        for (i, line) in lines.iter().enumerate() {
            cv.text_centered_in(x0, interior, y0 + 1 + i as i32, line);
        }
    }
    // Lifelines first (messages cross them and merge).
    for (x, y0, y1) in &sl.lifelines {
        let (x, y0, y1) = (*x, *y0 as i32, *y1 as i32);
        if y1 > y0 {
            cv.vseg(x + ox, y0 + oy, y1 + oy, LineKind::Solid, cs);
        }
    }
    // Activation bars.
    for (p, y0, y1) in &sl.activations {
        let Some((x, _, _)) = sl.lifelines.get(*p) else { continue };
        for y in *y0..=*y1 {
            cv.put(x + ox, y as i32 + oy, cs.block);
        }
    }
    // Frames (borders behind notes/messages).
    for f in &sl.frames {
        draw_frame(&mut cv, f.rect.shift(ox, oy), f.title.as_deref(), &f.dividers, oy, cs);
    }
    // Notes.
    for n in &sl.notes {
        draw_note(&mut cv, n.rect.shift(ox, oy), &n.text, cs);
    }
    // Messages.
    for m in &sl.messages {
        // Label rows.
        let cx = if m.self_message { m.x_from + 2 } else { (m.x_from + m.x_to) / 2 };
        let (yl, ya) = (m.y_label as i32, m.y_arrow as i32);
        for (i, line) in m.text.iter().enumerate() {
            cv.text_centered(cx + ox, yl + i as i32 + oy, line);
        }
        if m.self_message {
            draw_self_message(&mut cv, m.x_from + ox, ya + oy, m.style, cs);
        } else {
            draw_message(&mut cv, m.x_from + ox, m.x_to + ox, ya + oy, m.style, cs);
        }
    }
    cv
}

fn draw_frame(
    cv: &mut Canvas,
    r: Rect,
    title: Option<&str>,
    dividers: &[(usize, Option<String>)],
    oy: i32,
    cs: &Charset,
) {
    if r.w < 2 || r.h < 2 {
        return;
    }
    let (x0, y0, x1, y1) = (r.x, r.y, r.x1(), r.y1());
    cv.box_border(x0, y0, x1, y1, cs.rect_corners, cs);
    // Top border with embedded title (written over the border line).
    if let Some(t) = title {
        let padded = format!(" {t} ");
        cv.text_centered_in(x0, x1 - x0 - 1, y0, &padded);
    }
    // Dividers between branches.
    for (row, label) in dividers {
        let y = *row as i32 + oy;
        cv.put(x0, y, cs.solid.get(N | S | E));
        cv.put(x1, y, cs.solid.get(N | S | W));
        if x1 > x0 + 1 {
            cv.hseg(x0 + 1, x1 - 1, y, LineKind::Solid, cs);
        }
        if let Some(l) = label {
            let padded = format!(" {l} ");
            cv.text_centered_in(x0, x1 - x0 - 1, y, &padded);
        }
    }
}

fn draw_note(cv: &mut Canvas, r: Rect, lines: &[String], cs: &Charset) {
    if r.w < 2 || r.h < 2 {
        return;
    }
    let (x0, y0, x1, y1) = (r.x, r.y, r.x1(), r.y1());
    cv.box_border(x0, y0, x1, y1, cs.rect_corners, cs);
    for (i, line) in lines.iter().enumerate() {
        cv.text(x0 + 1, y0 + 1 + i as i32, line);
    }
}

/// Horizontal message arrow between two lifelines. `x_from` is the tail cell,
/// `x_to` the head cell — one column short of the target lifeline, so the
/// arrowhead's tip touches it without replacing it.
fn draw_message(cv: &mut Canvas, x_from: i32, x_to: i32, y: i32, style: MsgStyle, cs: &Charset) {
    if x_from == x_to {
        return;
    }
    let d = (x_to - x_from).signum();
    let head_x = x_to;
    let line_end = head_x - d;
    if line_end != x_from {
        cv.hseg(x_from, line_end, y, style.line, cs);
    } else {
        // Single-cell line: draw just the tail cell.
        cv.hseg(x_from, x_from, y, style.line, cs);
    }
    draw_head(cv, head_x, y, (d, 0), style.head, cs);
}

fn draw_self_message(cv: &mut Canvas, x: i32, y0: i32, style: MsgStyle, cs: &Charset) {
    // Two rows: `─┐` then the head pointing back into the lifeline: `◀┘`.
    cv.hseg(x, x, y0, style.line, cs);
    cv.put(x + 1, y0, cs.solid.get(S | W));
    cv.put(x + 1, y0 + 1, cs.solid.get(N | W));
    let head = match style.head {
        Head::Arrow => cs.arr_l,
        Head::Open => cs.open_arr_l,
        Head::Cross => cs.cross,
        Head::Circle => cs.circle,
        // Class-diagram heads never occur on sequence messages.
        Head::Triangle | Head::Diamond | Head::HDiamond => ' ',
        Head::None => ' ',
    };
    cv.put(x, y0 + 1, head);
}

fn draw_head(cv: &mut Canvas, x: i32, y: i32, dir: (i32, i32), head: Head, cs: &Charset) {
    if let Some(ch) = cs.head_glyph(head, dir) {
        cv.put(x, y, ch);
    }
}
