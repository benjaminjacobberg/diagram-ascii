//! Character-grid canvas with junction-merging line primitives.

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::charset::{Charset, E, N, S, W};
use diagram::LineKind;

/// Continuation cell for wide (double-width) characters. Skipped on output —
/// the terminal has already advanced past the wide char.
pub const WIDE_CONT: char = '\u{0}';

/// A rectangular character grid. All coordinates are `(x, y)` with `x` growing
/// right and `y` growing down; out-of-bounds writes are ignored.
#[derive(Debug, Clone)]
pub struct Canvas {
    w: usize,
    h: usize,
    cells: Vec<Vec<char>>,
    /// Exact side mask per cell (see [`super::charset`]); put() zeroes it,
    /// line writes accumulate it. This keeps junction glyphs exact even when
    /// a glyph (like `─`) maps to several masks.
    masks: Vec<Vec<u8>>,
}

impl Canvas {
    /// New blank grid, every cell a space.
    pub fn new(w: usize, h: usize) -> Self {
        Self { w, h, cells: vec![vec![' '; w]; h], masks: vec![vec![0; w]; h] }
    }

    /// Size as `(width, height)`.
    pub fn size(&self) -> (usize, usize) {
        (self.w, self.h)
    }

    fn in_bounds(&self, x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h
    }

    /// Direct write: overwrite whatever is in the cell (mask reset to 0).
    pub fn put(&mut self, x: i32, y: i32, ch: char) {
        self.put_masked(x, y, ch, 0);
    }

    /// Direct write that also contributes a side mask (box corners).
    pub fn put_masked(&mut self, x: i32, y: i32, ch: char, mask: u8) {
        if self.in_bounds(x, y) {
            self.cells[y as usize][x as usize] = ch;
            self.masks[y as usize][x as usize] = mask;
        }
    }

    /// Cell contents, or `None` if out of bounds.
    pub fn get(&self, x: i32, y: i32) -> Option<char> {
        if self.in_bounds(x, y) {
            Some(self.cells[y as usize][x as usize])
        } else {
            None
        }
    }

    /// Write text starting at `x`, advancing by display width. Wide chars
    /// occupy two cells (second cell holds a continuation marker).
    pub fn text(&mut self, x: i32, y: i32, s: &str) {
        let mut cx = x;
        for ch in s.chars() {
            let w = UnicodeWidthChar::width(ch).unwrap_or(1);
            if w == 0 {
                continue;
            }
            self.put(cx, y, ch);
            for i in 1..w {
                self.put(cx + i as i32, y, WIDE_CONT);
            }
            cx += w as i32;
        }
    }

    /// Write text horizontally centered on column `cx`.
    pub fn text_centered(&mut self, cx: i32, y: i32, s: &str) {
        let w = UnicodeWidthStr::width(s) as i32;
        self.text(cx - w / 2, y, s);
    }

    /// Write text horizontally centered within an interior span that starts
    /// one cell right of `x0` and is `interior_w` cells wide (left-aligned
    /// when the text does not fit).
    pub fn text_centered_in(&mut self, x0: i32, interior_w: i32, y: i32, s: &str) {
        let w = UnicodeWidthStr::width(s) as i32;
        self.text(x0 + 1 + (interior_w - w).max(0) / 2, y, s);
    }

    /// Draw a rectangular border with the given corner glyphs (top-left,
    /// top-right, bottom-left, bottom-right). Corner cells carry their
    /// side masks; border cells connect both ways, so a line or arrowhead
    /// puncturing the border merges into a tee (┬/┴), not a corner.
    pub fn box_border(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, corners: [char; 4], cs: &Charset) {
        self.put_masked(x0, y0, corners[0], S | E);
        self.put_masked(x1, y0, corners[1], S | W);
        self.put_masked(x0, y1, corners[2], N | E);
        self.put_masked(x1, y1, corners[3], N | W);
        if x1 > x0 + 1 {
            for x in (x0 + 1)..=(x1 - 1) {
                self.merge(x, y0, E | W, LineKind::Solid, cs);
                self.merge(x, y1, E | W, LineKind::Solid, cs);
            }
        }
        if y1 > y0 + 1 {
            self.vseg(x0, y0 + 1, y1 - 1, LineKind::Solid, cs);
            self.vseg(x1, y0 + 1, y1 - 1, LineKind::Solid, cs);
        }
    }

    /// Merge-write a line glyph: the cell's side mask is unioned with
    /// `mask` and the resulting junction glyph (─ │ ┌ ┼ …) is written.
    pub fn merge(&mut self, x: i32, y: i32, mask: u8, kind: LineKind, cs: &Charset) {
        if !self.in_bounds(x, y) || mask == 0 {
            return;
        }
        let union = self.masks[y as usize][x as usize] | mask;
        // The junction glyph adopts the incoming line's style family.
        let ch = cs.glyphs(kind).get(union);
        if self.in_bounds(x, y) {
            self.cells[y as usize][x as usize] = ch;
            self.masks[y as usize][x as usize] = union;
        }
    }

    /// Draw an axis-aligned segment. Endpoint cells carry only their
    /// along-direction bit, so bends merging with a perpendicular segment
    /// produce corner glyphs (└ ┌ ┐ ┘) and crossings produce ┼.
    pub fn seg(&mut self, x1: i32, y1: i32, x2: i32, y2: i32, kind: LineKind, cs: &Charset) {
        if x1 == x2 {
            self.vseg(x1, y1, y2, kind, cs);
        } else if y1 == y2 {
            self.hseg(x1, x2, y1, kind, cs);
        }
    }

    /// Horizontal line (single cell allowed).
    pub fn hseg(&mut self, x1: i32, x2: i32, y: i32, kind: LineKind, cs: &Charset) {
        let (lo, hi) = (x1.min(x2), x1.max(x2));
        for x in lo..=hi {
            let mask = if x == lo {
                E
            } else if x == hi {
                W
            } else {
                E | W
            };
            self.merge(x, y, mask, kind, cs);
        }
    }

    /// Vertical line (single cell allowed).
    pub fn vseg(&mut self, x: i32, y1: i32, y2: i32, kind: LineKind, cs: &Charset) {
        let (lo, hi) = (y1.min(y2), y1.max(y2));
        for y in lo..=hi {
            let mask = if y == lo {
                S
            } else if y == hi {
                N
            } else {
                N | S
            };
            self.merge(x, y, mask, kind, cs);
        }
    }

    /// Render to a string: wide-char continuation cells are dropped and
    /// trailing blanks are trimmed per row and per column.
    pub fn into_string(self) -> String {
        let mut lines: Vec<String> = Vec::with_capacity(self.h);
        for row in &self.cells {
            let mut line = String::with_capacity(self.w);
            for &c in row {
                if c != WIDE_CONT {
                    line.push(c);
                }
            }
            lines.push(line.trim_end().to_string());
        }
        while lines.last().is_some_and(|l| l.is_empty()) {
            lines.pop();
        }
        lines.join("\n")
    }
}
