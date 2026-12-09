//! Character sets for rendering: Unicode box-drawing (default) and plain
//! ASCII fallback.
//!
//! Line glyphs are indexed by the 4-bit side mask defined in [`layout`]
//! (re-exported here as [`N`], [`E`], [`S`], [`W`]): which directions a line
//! "extends" from a cell. The same tables drive both drawing and merging (see
//! [`super::canvas`]).

use diagram::{Head, LineKind};

pub use layout::{E, N, S, W};

/// 16-entry table: side mask -> glyph.
#[derive(Debug, Clone, Copy)]
pub struct GlyphTable {
    /// Glyph for the side mask given by the index (see the module docs).
    pub g: [char; 16],
}

impl GlyphTable {
    /// Pick the glyph for a side mask. Mask 0 (no sides) yields a space.
    pub fn get(&self, mask: u8) -> char {
        self.g[(mask & 0b1111) as usize]
    }
}

/// The glyph inventory a diagram is painted with: line tables, arrowheads
/// and shape ornaments.
#[derive(Debug, Clone, Copy)]
pub struct Charset {
    /// Line glyphs for solid lines.
    pub solid: GlyphTable,
    /// Line glyphs for dotted lines.
    pub dotted: GlyphTable,
    /// Line glyphs for thick lines.
    pub thick: GlyphTable,
    /// Box corners, order: top-left, top-right, bottom-left, bottom-right.
    pub rect_corners: [char; 4],
    /// Rounded corners, same order as [`Self::rect_corners`].
    pub rounded_corners: [char; 4],
    /// Filled arrowhead pointing right.
    pub arr_r: char,
    /// Filled arrowhead pointing left.
    pub arr_l: char,
    /// Filled arrowhead pointing up.
    pub arr_u: char,
    /// Filled arrowhead pointing down.
    pub arr_d: char,
    /// Open (thin) arrowhead pointing right.
    pub open_arr_r: char,
    /// Open (thin) arrowhead pointing left.
    pub open_arr_l: char,
    /// Open (thin) arrowhead pointing up.
    pub open_arr_u: char,
    /// Open (thin) arrowhead pointing down.
    pub open_arr_d: char,
    /// Cross arrowhead (mermaid `--x`).
    pub cross: char,
    /// Circle arrowhead (mermaid `--o`).
    pub circle: char,
    /// Hollow UML triangle (inheritance/realization) pointing right.
    pub tri_r: char,
    /// Hollow UML triangle pointing left.
    pub tri_l: char,
    /// Hollow UML triangle pointing up.
    pub tri_u: char,
    /// Hollow UML triangle pointing down.
    pub tri_d: char,
    /// Filled UML diamond (composition) — directionless.
    pub diamond: char,
    /// Hollow UML diamond (aggregation) — directionless.
    pub hdiamond: char,
    /// Activation bar fill (sequence diagrams).
    pub block: char,
    /// Forward slant (`╱`) for slanted shape sides.
    pub slash: char,
    /// Backward slant (`╲`) for slanted shape sides.
    pub backslash: char,
    /// Dot used for dotted vertical runs in some contexts.
    pub dot: char,
}

/// The default character set: Unicode box drawing.
pub const UNICODE: Charset = Charset {
    solid: GlyphTable {
        g: [
            ' ', '│', '─', '└', '│', '│', '┌', '├', '─', '┘', '─', '┴', '┐', '┤', '┬', '┼',
        ],
    },
    dotted: GlyphTable {
        g: [
            ' ', '┆', '┄', '╰', '┆', '┆', '╭', '├', '┄', '╯', '┄', '┴', '╮', '┤', '┬', '┼',
        ],
    },
    thick: GlyphTable {
        g: [
            ' ', '║', '═', '╚', '║', '║', '╔', '╠', '═', '╝', '═', '╦', '╗', '╣', '╩', '╬',
        ],
    },
    rect_corners: ['┌', '┐', '└', '┘'],
    rounded_corners: ['╭', '╮', '╰', '╯'],
    arr_r: '▶',
    arr_l: '◀',
    arr_u: '▲',
    arr_d: '▼',
    open_arr_r: '>',
    open_arr_l: '<',
    open_arr_u: '^',
    open_arr_d: 'v',
    cross: '×',
    circle: '○',
    tri_r: '▷',
    tri_l: '◁',
    tri_u: '△',
    tri_d: '▽',
    diamond: '◆',
    hdiamond: '◇',
    block: '█',
    slash: '╱',
    backslash: '╲',
    dot: '·',
};

/// The plain-ASCII fallback character set.
pub const ASCII: Charset = Charset {
    solid: ascii_table('-', '|'),
    dotted: ascii_table('.', ':'),
    thick: ascii_table('=', '#'),
    rect_corners: ['+', '+', '+', '+'],
    rounded_corners: ['+', '+', '+', '+'],
    arr_r: '>',
    arr_l: '<',
    arr_u: '^',
    arr_d: 'v',
    open_arr_r: '>',
    open_arr_l: '<',
    open_arr_u: '^',
    open_arr_d: 'v',
    cross: 'x',
    circle: 'o',
    tri_r: '>',
    tri_l: '<',
    tri_u: '^',
    tri_d: 'v',
    diamond: '*',
    hdiamond: 'o',
    block: '#',
    slash: '/',
    backslash: '\\',
    dot: '.',
};

const fn ascii_table(h: char, v: char) -> GlyphTable {
    let mut g = [' '; 16];
    let mut mask = 1usize;
    while mask < 16 {
        let m = mask as u8;
        let has_v = m & (N | S) != 0;
        let has_h = m & (E | W) != 0;
        g[mask] = if has_v && has_h { '+' } else if has_v { v } else { h };
        mask += 1;
    }
    GlyphTable { g }
}

impl Charset {
    /// Line glyph table for `kind`; [`LineKind::Invisible`] falls back to
    /// the solid table.
    pub fn glyphs(&self, kind: LineKind) -> &GlyphTable {
        match kind {
            LineKind::Solid => &self.solid,
            LineKind::Dotted => &self.dotted,
            LineKind::Thick => &self.thick,
            LineKind::Invisible => &self.solid,
        }
    }

    /// Glyph for an arrowhead pointing in direction `dir` (only the signs
    /// matter). `None` for [`Head::None`] and for directions that have no
    /// distinct glyph; directionless heads (cross, circle, diamonds) ignore
    /// `dir`.
    pub fn head_glyph(&self, head: Head, dir: (i32, i32)) -> Option<char> {
        let (dx, dy) = (dir.0.signum(), dir.1.signum());
        match head {
            Head::None => None,
            Head::Cross => Some(self.cross),
            Head::Circle => Some(self.circle),
            Head::Diamond => Some(self.diamond),
            Head::HDiamond => Some(self.hdiamond),
            Head::Arrow => match (dx, dy) {
                (1, 0) => Some(self.arr_r),
                (-1, 0) => Some(self.arr_l),
                (0, 1) => Some(self.arr_d),
                (0, -1) => Some(self.arr_u),
                _ => None,
            },
            Head::Open => match (dx, dy) {
                (1, 0) => Some(self.open_arr_r),
                (-1, 0) => Some(self.open_arr_l),
                (0, 1) => Some(self.open_arr_d),
                (0, -1) => Some(self.open_arr_u),
                _ => None,
            },
            Head::Triangle => match (dx, dy) {
                (1, 0) => Some(self.tri_r),
                (-1, 0) => Some(self.tri_l),
                (0, 1) => Some(self.tri_d),
                (0, -1) => Some(self.tri_u),
                _ => None,
            },
        }
    }

    /// Reverse lookup: which sides does an existing line glyph represent?
    /// Ambiguous glyphs (e.g. `│` appears at masks N, S and N|S) contribute
    /// the union of all their masks. Returns 0 for non-line characters.
    pub fn mask_of(&self, ch: char) -> u8 {
        let mut mask = 0u8;
        for table in [&self.solid, &self.dotted, &self.thick] {
            for (m, &g) in table.g.iter().enumerate() {
                if g != ' ' && g == ch {
                    mask |= m as u8;
                }
            }
        }
        // Shape corners also carry line masks so routes merging into a box
        // corner produce sensible junctions.
        for (i, &g) in self.rect_corners.iter().enumerate() {
            if g == ch && g != '+' {
                mask |= corner_mask(i);
            }
        }
        for (i, &g) in self.rounded_corners.iter().enumerate() {
            if g == ch {
                mask |= corner_mask(i);
            }
        }
        mask
    }
}

fn corner_mask(i: usize) -> u8 {
    match i {
        0 => S | E, // top-left: extends right and down
        1 => S | W, // top-right
        2 => N | E, // bottom-left
        _ => N | W, // bottom-right
    }
}
