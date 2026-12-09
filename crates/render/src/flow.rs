//! Flowchart rendering: containers, node shapes, edge routes, arrowheads,
//! edge labels. Draw order matters — later passes merge/overwrite earlier
//! ones.

use unicode_width::UnicodeWidthStr;

use super::canvas::Canvas;
use super::charset::{Charset, E, N, S, W};
use diagram::{Head, LineKind, RecordSpec, Shape};
use layout::{FlowLayout, Rect};

/// Draw margin so borders/anchors at the grid edge are not clipped.
const MARGIN: i32 = 2;

/// Paint a flowchart layout onto a new [`Canvas`].
///
/// Sized from the real extents of nodes, containers, routes and labels —
/// labels can overflow the nominal layout dimensions — plus a blank
/// margin on every side.
pub fn paint_flow(fl: &FlowLayout, cs: &Charset) -> Canvas {
    // Size the canvas from the real extents (labels can overflow the layout
    // dimensions).
    let mut w = fl.width as i32;
    let mut h = fl.height as i32;
    for n in &fl.nodes {
        w = w.max(n.rect.x + n.rect.w as i32);
        h = h.max(n.rect.y + n.rect.h as i32);
    }
    for c in &fl.containers {
        if !c.skip_border {
            w = w.max(c.rect.x + c.rect.w as i32);
            h = h.max(c.rect.y + c.rect.h as i32);
        }
    }
    for e in &fl.edges {
        for s in &e.segments {
            w = w.max(s.x1.max(s.x2));
            h = h.max(s.y1.max(s.y2));
        }
        if let (Some((lx, ly)), Some(lines)) = (e.label_pos, &e.label) {
            let lw = lines.iter().map(|l| UnicodeWidthStr::width(l.as_str())).max().unwrap_or(0);
            w = w.max(lx + lw as i32 + 1);
            h = h.max(ly + lines.len() as i32);
        }
    }
    let mut cv = Canvas::new(w as usize + MARGIN as usize * 2, h as usize + MARGIN as usize * 2);
    let ox = MARGIN;
    let oy = MARGIN;

    // 1. Containers (borders behind everything).
    for c in &fl.containers {
        if !c.skip_border {
            draw_container(&mut cv, c.rect.shift(ox, oy), cs);
        }
    }
    // 2. Node boxes.
    for n in &fl.nodes {
        draw_node(&mut cv, n.rect.shift(ox, oy), &n.label, n.shape, n.record.as_ref(), cs);
    }
    // 3. Edge routes (segments merge with borders/crossings).
    for e in &fl.edges {
        if e.style.line == LineKind::Invisible {
            continue;
        }
        for s in &e.segments {
            let s = s.shift(ox, oy);
            if s.x1 == s.x2 {
                cv.vseg(s.x1, s.y1, s.y2, e.style.line, cs);
            } else {
                cv.hseg(s.x1, s.x2, s.y1, e.style.line, cs);
            }
        }
    }
    // 3a. Bend corners for absorbed zero-length verticals (line attach).
    for e in &fl.edges {
        if e.style.line == LineKind::Invisible {
            continue;
        }
        for (x, y, bit) in &e.corners {
            cv.merge(x + ox, y + oy, *bit, e.style.line, cs);
        }
    }
    // 3b. Container titles: over route crossings, but under arrowheads so
    // heads still visibly hit the container.
    for c in &fl.containers {
        if !c.skip_border
            && let Some(t) = &c.title {
                draw_container_title(&mut cv, c.rect.shift(ox, oy), t);
            }
    }
    // 4. Arrowheads (at the explicit anchor cells, not segment ends).
    for e in &fl.edges {
        if e.style.line == LineKind::Invisible {
            continue;
        }
        draw_head(&mut cv, e.head_cell.0 + ox, e.head_cell.1 + oy, e.head_dir, e.style.head, cs);
        if e.style.tail != Head::None {
            draw_head(&mut cv, e.tail_cell.0 + ox, e.tail_cell.1 + oy, e.tail_dir, e.style.tail, cs);
        }
    }
    // 5. Edge labels.
    for e in &fl.edges {
        let Some((lx, ly)) = e.label_pos else { continue };
        let Some(lines) = &e.label else { continue };
        let px = lx + ox;
        let py = ly + oy;
        for (i, line) in lines.iter().enumerate() {
            let y = py + i as i32;
            let embedded = e.label_embedded == Some(i);
            if embedded {
                // Pad with spaces so the line glyphs split around the text —
                // but keep junction and corner cells: on a short run the
                // padding would otherwise blank the bend that connects the
                // line to its box.
                let padded = format!(" {line} ");
                let mut x = px - 1;
                for ch in padded.chars() {
                    if ch == ' '
                        && let Some(existing) = cv.get(x, y)
                    {
                        let m = cs.mask_of(existing);
                        let plain = existing == ' ' || (m & !(E | W) == 0 && m & (E | W) != 0);
                        if !plain {
                            x += 1;
                            continue;
                        }
                    }
                    cv.put(x, y, ch);
                    x += 1;
                }
            } else {
                cv.text(px, y, line);
            }
        }
    }
    cv
}

fn draw_container(cv: &mut Canvas, r: Rect, cs: &Charset) {
    if r.w < 2 || r.h < 2 {
        return;
    }
    cv.box_border(r.x, r.y, r.x1(), r.y1(), cs.rect_corners, cs);
}

/// Embed a title in the container's top border (centered).
fn draw_container_title(cv: &mut Canvas, r: Rect, t: &str) {
    let padded = format!(" {t} ");
    cv.text_centered_in(r.x, r.x1() - r.x - 1, r.y, &padded);
}

fn draw_node(
    cv: &mut Canvas,
    r: Rect,
    label: &[String],
    shape: Shape,
    record: Option<&RecordSpec>,
    cs: &Charset,
) {
    let (x0, y0, x1, y1) = (r.x, r.y, r.x1(), r.y1());
    match shape {
        Shape::Rect | Shape::Record | Shape::Subroutine => {
            cv.box_border(x0, y0, x1, y1, cs.rect_corners, cs);
        }
        Shape::Round | Shape::Stadium | Shape::Circle => {
            cv.box_border(x0, y0, x1, y1, cs.rounded_corners, cs);
        }
        Shape::Cylinder => {
            cv.box_border(x0, y0, x1, y1, cs.rounded_corners, cs);
            // Seam row under the top border.
            if y1 > y0 + 2 {
                cv.put_masked(x0, y0 + 1, cs.solid.get(N | S | E), N | S | E);
                cv.put_masked(x1, y0 + 1, cs.solid.get(N | S | W), N | S | W);
                cv.hseg(x0 + 1, x1 - 1, y0 + 1, LineKind::Solid, cs);
            }
        }
        Shape::Diamond => {
            // ╭───╮ / ╱   ╲ / < label > / ╲   ╱ / ╰───╯
            cv.put_masked(x0 + 1, y0, cs.rounded_corners[0], S | E);
            cv.put_masked(x1 - 1, y0, cs.rounded_corners[1], S | W);
            cv.hseg(x0 + 2, x1 - 2, y0, LineKind::Solid, cs);
            cv.put(x0, y0 + 1, cs.slash);
            cv.put(x1, y0 + 1, cs.backslash);
            cv.put(x0, y1 - 1, cs.backslash);
            cv.put(x1, y1 - 1, cs.slash);
            cv.put_masked(x0 + 1, y1, cs.rounded_corners[2], N | E);
            cv.put_masked(x1 - 1, y1, cs.rounded_corners[3], N | W);
            cv.hseg(x0 + 2, x1 - 2, y1, LineKind::Solid, cs);
        }
        Shape::Hexagon => {
            cv.put(x0 + 1, y0, cs.slash);
            cv.put(x1 - 1, y0, cs.backslash);
            cv.hseg(x0 + 2, x1 - 2, y0, LineKind::Solid, cs);
            cv.put(x0 + 1, y1, cs.backslash);
            cv.put(x1 - 1, y1, cs.slash);
            cv.hseg(x0 + 2, x1 - 2, y1, LineKind::Solid, cs);
        }
        Shape::Para => {
            cv.put(x0 + 1, y0, cs.slash);
            cv.put(x1, y0, cs.slash);
            cv.hseg(x0 + 2, x1 - 1, y0, LineKind::Solid, cs);
            cv.put(x0, y1, cs.backslash);
            cv.put(x1 - 1, y1, cs.backslash);
            cv.hseg(x0 + 1, x1 - 2, y1, LineKind::Solid, cs);
        }
        Shape::ParaBack => {
            cv.put(x0, y0, cs.backslash);
            cv.put(x1 - 1, y0, cs.backslash);
            cv.hseg(x0 + 1, x1 - 2, y0, LineKind::Solid, cs);
            cv.put(x0 + 1, y1, cs.slash);
            cv.put(x1, y1, cs.slash);
            cv.hseg(x0 + 2, x1 - 1, y1, LineKind::Solid, cs);
        }
    }

    // Vertical sides. Diamonds have none (slants and < > flanks instead);
    // cylinders start below the seam row.
    let sides_y0 = match shape {
        Shape::Cylinder => y0 + 2,
        _ => y0 + 1,
    };
    let sides_y1 = y1 - 1;
    let draw_sides = match shape {
        Shape::Diamond => false,
        _ => sides_y1 >= sides_y0,
    };
    if draw_sides {
        // Side cells connect both ways (the corner cells continue the line);
        // bare vseg endpoint masks would turn a puncturing line into a
        // corner glyph instead of a tee.
        for y in sides_y0..=sides_y1 {
            cv.merge(x0, y, N | S, LineKind::Solid, cs);
            cv.merge(x1, y, N | S, LineKind::Solid, cs);
        }
    }

    // Shape-specific label-row ornaments. Diamonds start their label rows
    // below the top slant row (╱ ╲).
    let label_y0 = match shape {
        Shape::Cylinder | Shape::Diamond => y0 + 2,
        _ => y0 + 1,
    };
    let label_rows = 0..label.len() as i32;
    match shape {
        Shape::Subroutine => {
            for i in label_rows.clone() {
                cv.put_masked(x0 + 1, label_y0 + i, '│', N | S);
                cv.put_masked(x1 - 1, label_y0 + i, '│', N | S);
            }
        }
        Shape::Circle => {
            for i in label_rows.clone() {
                cv.put(x0, label_y0 + i, '(');
                cv.put(x1, label_y0 + i, ')');
            }
        }
        _ => {}
    }

    // Label text: record boxes lay out compartments (centered title lines,
    // left-aligned members, divider rows between); every other shape centers
    // all lines within the interior.
    let interior_w = (x1 - x0 - 1).max(0);
    if let Some(spec) = record {
        let divmap: std::collections::HashMap<usize, LineKind> =
            spec.dividers.iter().copied().collect();
        let mut row = y0 + 1;
        for (i, line) in label.iter().enumerate() {
            if i < spec.title_lines {
                cv.text_centered_in(x0, interior_w, row, line);
            } else {
                cv.text(x0 + 1, row, line);
            }
            row += 1;
            if let Some(kind) = divmap.get(&i) {
                // Span the full width so the divider tees into the sides.
                cv.hseg(x0, x1, row, *kind, cs);
                row += 1;
            }
        }
    } else {
        for (i, line) in label.iter().enumerate() {
            cv.text_centered_in(x0, interior_w, label_y0 + i as i32, line);
        }
    }
    // Diamond label rows are flanked by < >.
    if shape == Shape::Diamond {
        for i in label_rows {
            cv.put(x0, label_y0 + i, '<');
            cv.put(x1, label_y0 + i, '>');
        }
    }
}

fn draw_head(cv: &mut Canvas, x: i32, y: i32, dir: (i32, i32), head: Head, cs: &Charset) {
    if let Some(ch) = cs.head_glyph(head, dir) {
        cv.put(x, y, ch);
    }
}
