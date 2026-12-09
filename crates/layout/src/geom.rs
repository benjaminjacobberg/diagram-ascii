//! Geometry helpers: display-width label wrapping and direction transforms.
//!
//! Flowchart layout is computed in a canonical top-down space (ranks stack
//! downward, order runs left-to-right) and mapped to screen space per
//! [`Direction`] at the end.

use unicode_width::UnicodeWidthChar;

use super::Rect;
use diagram::Direction;

/// Wrap label lines to `wrap` display columns (greedy, word-based, long
/// words hard-broken). `None` returns the lines unchanged.
pub fn wrap_lines(lines: &[String], wrap: Option<usize>) -> Vec<String> {
    match wrap {
        None => lines.to_vec(),
        Some(n) if n < 3 => lines.to_vec(),
        Some(n) => lines.iter().flat_map(|l| wrap_line(l, n)).collect(),
    }
}

fn wrap_line(line: &str, n: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut cur_w = 0usize;
    for word in line.split(' ') {
        let ww = str_width(word);
        if ww > n {
            // Hard-break the long word.
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
                cur_w = 0;
            }
            for chunk in hard_break(word, n) {
                out.push(chunk);
            }
            continue;
        }
        if cur.is_empty() {
            cur = word.to_string();
            cur_w = ww;
        } else if cur_w + 1 + ww > n {
            out.push(std::mem::take(&mut cur));
            cur = word.to_string();
            cur_w = ww;
        } else {
            cur.push(' ');
            cur.push_str(word);
            cur_w += 1 + ww;
        }
    }
    if !cur.is_empty() || out.is_empty() {
        out.push(cur);
    }
    out
}

fn hard_break(word: &str, n: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut w = 0usize;
    for ch in word.chars() {
        let cw = UnicodeWidthChar::width(ch).unwrap_or(1);
        if w + cw > n {
            out.push(std::mem::take(&mut cur));
            w = 0;
        }
        cur.push(ch);
        w += cw;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Display width of `s` in terminal cells (wide characters count two).
pub fn str_width(s: &str) -> usize {
    unicode_width::UnicodeWidthStr::width(s)
}

/// Screen-space mapping from canonical top-down space.
///
/// Mapping methods take `th`, the total height of the canonical space, as
/// the flip axis for [`Xform::Bt`] and [`Xform::Rl`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Xform {
    /// Identity: canonical top-down space is already screen space.
    Td,
    /// Bottom-up: rows are flipped vertically.
    Bt,
    /// Left-right: rows and columns swap.
    Lr,
    /// Right-left: rows and columns swap, then rows flip.
    Rl,
}

impl Xform {
    /// Transform for a diagram direction.
    pub fn of(d: Direction) -> Self {
        match d {
            Direction::Td => Xform::Td,
            Direction::Bt => Xform::Bt,
            Direction::Lr => Xform::Lr,
            Direction::Rl => Xform::Rl,
        }
    }

    /// Screen size for a canonical `w x h` grid.
    pub fn size(&self, w: usize, h: usize) -> (usize, usize) {
        match self {
            Xform::Td | Xform::Bt => (w, h),
            Xform::Lr | Xform::Rl => (h, w),
        }
    }

    /// Map a canonical rect to screen space.
    pub fn rect(&self, r: Rect, th: usize) -> Rect {
        match self {
            Xform::Td => r,
            Xform::Bt => Rect { x: r.x, y: th as i32 - r.y - r.h as i32, w: r.w, h: r.h },
            Xform::Lr => Rect { x: r.y, y: r.x, w: r.h, h: r.w },
            Xform::Rl => Rect {
                x: th as i32 - r.y - r.h as i32,
                y: r.x,
                w: r.h,
                h: r.w,
            },
        }
    }

    /// Map a canonical point to screen space.
    pub fn point(&self, x: i32, y: i32, th: usize) -> (i32, i32) {
        match self {
            Xform::Td => (x, y),
            Xform::Bt => (x, th as i32 - 1 - y),
            Xform::Lr => (y, x),
            Xform::Rl => (th as i32 - 1 - y, x),
        }
    }

    /// Transform a direction vector (signs only matter).
    pub fn dir_vec(&self, dx: i32, dy: i32) -> (i32, i32) {
        match self {
            Xform::Td => (dx, dy),
            Xform::Bt => (dx, -dy),
            Xform::Lr => (dy, dx),
            Xform::Rl => (-dy, dx),
        }
    }

    /// Map a canonical segment to screen space.
    pub fn segment(&self, s: super::Segment, th: usize) -> super::Segment {
        let (x1, y1) = self.point(s.x1, s.y1, th);
        let (x2, y2) = self.point(s.x2, s.y2, th);
        super::Segment { x1, y1, x2, y2 }
    }
}
