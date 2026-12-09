//! Tokenizer for mermaid flowchart syntax.
//!
//! Produces a flat token stream (including `Newline` tokens) that the
//! flowchart parser consumes line-oriented. Edge operators are resolved here
//! via an ordered production table; quoted strings, comments, and `%%{...}%%`
//! directives are handled wholesale. Statements recognized as ignorable
//! (`classDef`, `style`, …) are skipped at the lexer level because their
//! bodies are not valid token sequences (e.g. `fill:#f9f`).

use diagram::{Head, LineKind};
use diagram::error::ParseError;

/// Whether an edge operator is whole, or which half of a `-- text -->`
/// labeled link it covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Half {
    /// Complete link (`-->`, `-.->`, `~~~`, `<-->`).
    Full,
    /// Opening half of a labeled link (`--`, `==`, `-.`).
    Open,
    /// Closing half of a labeled link (`.->`).
    Close,
}

/// One resolved edge operator: line style, end marks, and whether it is
/// whole or half of a labeled link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkSpec {
    /// Line style: solid `---`, dotted `-.`, thick `==`, or invisible `~~~`.
    pub line: LineKind,
    /// Mark on the source end: none, arrow, circle (`--o`) or cross (`--x`).
    pub tail: Head,
    /// Mark on the target end, same options as [`LinkSpec::tail`].
    pub head: Head,
    /// Whole operator, or which half of a labeled link.
    pub half: Half,
}

impl LinkSpec {
    /// The written form of the link operator (canonical minimal spelling,
    /// used when a link token ends up inside reconstructed label text).
    pub fn text(&self) -> &'static str {
        match (self.line, self.half) {
            (LineKind::Invisible, _) => "~~~",
            (LineKind::Thick, Half::Full) => "==>",
            (LineKind::Thick, _) => "==",
            (LineKind::Dotted, Half::Full) => "-.->",
            (LineKind::Dotted, Half::Open) => "-.",
            (LineKind::Dotted, Half::Close) => ".->",
            (LineKind::Solid, Half::Full) => match (self.tail, self.head) {
                (Head::Arrow, Head::Arrow) => "<-->",
                (_, Head::Arrow) => "-->",
                (_, Head::Cross) => "--x",
                (_, Head::Circle) => "--o",
                _ => "---",
            },
            (LineKind::Solid, _) => "---",
        }
    }
}

/// One lexed token: an identifier, quoted string, shape bracket, edge
/// operator, or separator.
///
/// Shape brackets come in matched opener/closer pairs so the parser can
/// collect the text run inside them.
#[derive(Debug, Clone, PartialEq)]
pub enum TokKind {
    /// A run of identifier characters: node id, keyword, or unquoted label
    /// text. HTML entities are decoded into these.
    Ident(String),
    /// Double-quoted text, kept verbatim — operators and brackets inside are
    /// not tokens.
    Str(String),
    /// End of a line; the parser reads one statement per line.
    Newline,
    /// Rectangle opener: `[`.
    LRect,
    /// Rectangle closer: `]`.
    RRect,
    /// Rounded-rectangle opener: `(`.
    LRound,
    /// Rounded-rectangle closer: `)`.
    RRound,
    /// Stadium (pill) opener: `([`.
    LStadium,
    /// Stadium closer: `])`.
    RStadium,
    /// Subroutine-box opener: `[[`.
    LSub,
    /// Subroutine-box closer: `]]`.
    RSub,
    /// Circle opener: `((`.
    LCircle,
    /// Circle closer: `))`.
    RCircle,
    /// Cylinder (database) opener: `[(`.
    LCyl,
    /// Cylinder closer: `)]`.
    RCyl,
    /// Diamond (decision) opener: `{`.
    LDiamond,
    /// Diamond closer: `}`.
    RDiamond,
    /// Hexagon opener: `{{`.
    LHex,
    /// Hexagon closer: `}}`.
    RHex,
    /// Parallelogram opener: `[/`.
    LPara,
    /// Parallelogram closer: `/]`.
    RPara,
    /// Reverse parallelogram opener: `[\`.
    LParaBack,
    /// Reverse parallelogram closer: `\]`.
    RParaBack,
    /// An edge operator (`-->`, `-.`, `==>`, …) resolved into a
    /// [`LinkSpec`]; a labeled link appears as an open half, its label
    /// tokens, then a close half.
    Link(LinkSpec),
    /// `&` chaining nodes or edges on one line (`A & B --> C`).
    Amp,
    /// `|` delimiting an edge label (`A -->|text| B`).
    Pipe,
    /// `:` introducing a node's label text (`A: text`).
    Colon,
    /// `;` separating statements on one line.
    Semi,
    /// `<br>` variant inside unquoted label text.
    Br,
}

/// One token with its source position and surrounding whitespace.
#[derive(Debug, Clone, PartialEq)]
pub struct Tok {
    /// Which token this is; any payload rides in the variant.
    pub kind: TokKind,
    /// 1-based line in the source.
    pub line: u32,
    /// 1-based column in the source.
    pub col: u32,
    /// Whitespace immediately preceded this token, kept so label text
    /// reassembled from tokens preserves its spacing.
    pub space_before: bool,
}

impl Tok {
    /// Human-readable text of the token (for labels and error messages).
    pub fn text(&self) -> String {
        match &self.kind {
            TokKind::Ident(s) => s.clone(),
            TokKind::Str(s) => s.clone(),
            TokKind::Br => "<br>".into(),
            TokKind::Colon => ":".into(),
            TokKind::Amp => "&".into(),
            TokKind::Pipe => "|".into(),
            TokKind::Link(l) => l.text().into(),
            TokKind::Newline => "\n".into(),
            TokKind::Semi => ";".into(),
            _ => String::new(),
        }
    }

    /// Is this token an edge operator?
    pub fn is_link(&self) -> bool {
        matches!(self.kind, TokKind::Link(_))
    }
}

/// Keywords whose entire line is skipped by the lexer (their bodies are not
/// valid token streams). Only recognized at the start of a line.
const SKIP_LINE_KEYWORDS: [&str; 7] =
    ["classDef", "class", "style", "linkStyle", "click", "accTitle", "accDescr"];

struct Lexer {
    chars: Vec<char>,
    pos: usize,
    line: u32,
    col: u32,
    /// No token emitted yet on the current line; whole-line skipping of
    /// `classDef`/`style`/… only applies at line start.
    at_line_start: bool,
    toks: Vec<Tok>,
}

/// Tokenize mermaid flowchart source into a flat token stream.
///
/// [`TokKind::Newline`] tokens are kept so consumers can read the source
/// line-oriented. Ignorable statement lines (`classDef`, `style`, …) are
/// dropped here because their bodies are not valid token sequences (e.g.
/// `fill:#f9f`).
///
/// # Errors
///
/// Returns [`ParseError`] with 1-based line/col for malformed link
/// operators (`->`, `=>`, a lone `~`), unexpected characters, and
/// unterminated strings or `%%{...}%%` directives.
///
/// # Examples
///
/// ```
/// let toks = mermaid::lexer::tokenize("A --> B")?;
/// assert_eq!(toks.len(), 3); // identifier, link, identifier
/// # Ok::<(), diagram::error::ParseError>(())
/// ```
pub fn tokenize(src: &str) -> Result<Vec<Tok>, ParseError> {
    let mut lx = Lexer {
        chars: src.chars().collect(),
        pos: 0,
        line: 1,
        col: 1,
        at_line_start: true,
        toks: Vec::new(),
    };
    lx.run()?;
    Ok(lx.toks)
}

impl Lexer {
    fn peek(&self, k: usize) -> Option<char> {
        self.chars.get(self.pos + k).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.chars.get(self.pos).copied()?;
        self.pos += 1;
        if c == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        Some(c)
    }

    fn err(&self, msg: impl Into<String>) -> ParseError {
        ParseError::new(self.line, self.col, msg)
    }

    fn push(&mut self, kind: TokKind, line: u32, col: u32, space: bool) {
        self.toks.push(Tok { kind, line, col, space_before: space });
        self.at_line_start = false;
    }

    fn run(&mut self) -> Result<(), ParseError> {
        loop {
            let mut space = false;
            while matches!(self.peek(0), Some(' ') | Some('\t')) {
                space = true;
                self.bump();
            }
            let Some(c) = self.peek(0) else { break };
            let (line, col) = (self.line, self.col);
            match c {
                '\r' => {
                    self.bump();
                }
                '\n' => {
                    self.bump();
                    self.toks.push(Tok { kind: TokKind::Newline, line, col, space_before: false });
                    self.at_line_start = true;
                }
                '%' => self.comment()?,
                '"' => self.string(line, col)?,
                '&' => self.amp_or_entity(line, col, space),
                '|' => {
                    self.bump();
                    self.push(TokKind::Pipe, line, col, space);
                }
                ':' => {
                    self.bump();
                    self.push(TokKind::Colon, line, col, space);
                }
                ';' => {
                    self.bump();
                    self.push(TokKind::Semi, line, col, space);
                }
                '<' => self.lt(line, col, space)?,
                '~' => self.tilde(line, col, space)?,
                '=' => self.eq_run(line, col, space)?,
                '-' => self.dash_run(line, col, space)?,
                '.' => self.dot_or_ident(line, col, space)?,
                '[' => self.open_bracket(line, col, space),
                '(' => self.open_paren(line, col, space),
                '{' => self.open_brace(line, col, space),
                ']' => self.close_bracket(line, col, space),
                ')' => self.close_paren(line, col, space),
                '}' => self.close_brace(line, col, space),
                '/' => {
                    // Closing half of a parallelogram shape: '/]'
                    if self.peek(1) == Some(']') {
                        self.bump();
                        self.bump();
                        self.push(TokKind::RPara, line, col, space);
                    } else {
                        return Err(self.err("unexpected '/'"));
                    }
                }
                '\\' => {
                    // Closing halves: '\]' (para-back) — also '[' openers were
                    // handled above.
                    if self.peek(1) == Some(']') {
                        self.bump();
                        self.bump();
                        self.push(TokKind::RParaBack, line, col, space);
                    } else {
                        return Err(self.err("unexpected '\\'"));
                    }
                }
                _ => self.ident(line, col, space)?,
            }
        }
        Ok(())
    }

    fn comment(&mut self) -> Result<(), ParseError> {
        // self.peek(0) == '%'
        if self.peek(1) == Some('%') && self.peek(2) == Some('{') {
            // Directive: skip to '}%%'
            self.bump();
            self.bump();
            loop {
                match self.peek(0) {
                    None => return Err(self.err("unterminated %%{...}%% directive")),
                    Some('}') if self.peek(1) == Some('%') && self.peek(2) == Some('%') => {
                        self.bump();
                        self.bump();
                        self.bump();
                        return Ok(());
                    }
                    Some(_) => {
                        self.bump();
                    }
                }
            }
        }
        if self.peek(1) == Some('%') {
            while self.peek(0).is_some() && self.peek(0) != Some('\n') {
                self.bump();
            }
            return Ok(());
        }
        Err(self.err("unexpected '%'"))
    }

    fn string(&mut self, line: u32, col: u32) -> Result<(), ParseError> {
        self.bump(); // opening quote
        let mut s = String::new();
        loop {
            match self.bump() {
                None => return Err(self.err("unterminated string")),
                Some('"') => break,
                Some('\\') => match self.bump() {
                    Some('"') => s.push('"'),
                    Some('\\') => s.push('\\'),
                    Some(c) => {
                        s.push('\\');
                        s.push(c);
                    }
                    None => return Err(self.err("unterminated string")),
                },
                Some(c) => s.push(c),
            }
        }
        self.push(TokKind::Str(s), line, col, !self.at_line_start || self.toks.last().is_some_and(|t| !matches!(t.kind, TokKind::Newline)));
        Ok(())
    }

    fn open_bracket(&mut self, line: u32, col: u32, space: bool) {
        self.bump();
        let kind = match self.peek(0) {
            Some('(') => {
                self.bump();
                TokKind::LCyl
            }
            Some('[') => {
                self.bump();
                TokKind::LSub
            }
            Some('/') => {
                self.bump();
                TokKind::LPara
            }
            Some('\\') => {
                self.bump();
                TokKind::LParaBack
            }
            _ => TokKind::LRect,
        };
        self.push(kind, line, col, space);
    }

    fn open_paren(&mut self, line: u32, col: u32, space: bool) {
        self.bump();
        let kind = match self.peek(0) {
            Some('(') => {
                self.bump();
                TokKind::LCircle
            }
            Some('[') => {
                self.bump();
                TokKind::LStadium
            }
            _ => TokKind::LRound,
        };
        self.push(kind, line, col, space);
    }

    fn open_brace(&mut self, line: u32, col: u32, space: bool) {
        self.bump();
        let kind = if self.peek(0) == Some('{') {
            self.bump();
            TokKind::LHex
        } else {
            TokKind::LDiamond
        };
        self.push(kind, line, col, space);
    }

    fn close_bracket(&mut self, line: u32, col: u32, space: bool) {
        self.bump();
        let kind = match self.peek(0) {
            Some(')') => {
                self.bump();
                TokKind::RStadium
            }
            Some(']') => {
                self.bump();
                TokKind::RSub
            }
            Some('/') => {
                self.bump();
                TokKind::RPara
            }
            Some('\\') => {
                self.bump();
                TokKind::RParaBack
            }
            _ => TokKind::RRect,
        };
        self.push(kind, line, col, space);
    }

    fn close_paren(&mut self, line: u32, col: u32, space: bool) {
        self.bump();
        let kind = match self.peek(0) {
            Some(')') => {
                self.bump();
                TokKind::RCircle
            }
            Some(']') => {
                self.bump();
                TokKind::RCyl
            }
            _ => TokKind::RRound,
        };
        self.push(kind, line, col, space);
    }

    fn close_brace(&mut self, line: u32, col: u32, space: bool) {
        self.bump();
        let kind = if self.peek(0) == Some('}') {
            self.bump();
            TokKind::RHex
        } else {
            TokKind::RDiamond
        };
        self.push(kind, line, col, space);
    }

    fn amp_or_entity(&mut self, line: u32, col: u32, space: bool) {
        const ENTITIES: [(&str, char); 5] = [
            ("&amp;", '&'),
            ("&lt;", '<'),
            ("&gt;", '>'),
            ("&quot;", '"'),
            ("&nbsp;", ' '),
        ];
        let rest: String = self.chars[self.pos..].iter().take(6).collect();
        for (pat, ch) in ENTITIES {
            if rest.starts_with(pat) {
                for _ in 0..pat.len() {
                    self.bump();
                }
                self.push(TokKind::Ident(ch.to_string()), line, col, space);
                return;
            }
        }
        self.bump();
        self.push(TokKind::Amp, line, col, space);
    }

    fn lt(&mut self, line: u32, col: u32, space: bool) -> Result<(), ParseError> {
        // Bidirectional link: <-->
        if self.peek(1) == Some('-') && self.peek(2) == Some('-') && self.peek(3) == Some('>') {
            for _ in 0..4 {
                self.bump();
            }
            self.push(
                TokKind::Link(LinkSpec { line: LineKind::Solid, tail: Head::Arrow, head: Head::Arrow, half: Half::Full }),
                line,
                col,
                space,
            );
            return Ok(());
        }
        // <br> variants (case-insensitive)
        let rest: String = self.chars[self.pos..].iter().take(7).collect();
        let lower = rest.to_lowercase();
        for pat in ["<br>", "<br/>", "<br />"] {
            if lower.starts_with(pat) {
                for _ in 0..pat.chars().count() {
                    self.bump();
                }
                self.push(TokKind::Br, line, col, space);
                return Ok(());
            }
        }
        Err(self.err("unexpected '<' (bidirectional links are written '<-->')"))
    }

    fn tilde(&mut self, line: u32, col: u32, space: bool) -> Result<(), ParseError> {
        let mut n = 0;
        while self.peek(0) == Some('~') {
            self.bump();
            n += 1;
        }
        if n >= 3 {
            self.push(
                TokKind::Link(LinkSpec { line: LineKind::Invisible, tail: Head::None, head: Head::None, half: Half::Full }),
                line,
                col,
                space,
            );
            Ok(())
        } else {
            Err(self.err("invalid link (invisible links are written '~~~')"))
        }
    }

    fn eq_run(&mut self, line: u32, col: u32, space: bool) -> Result<(), ParseError> {
        let mut n = 0;
        while self.peek(0) == Some('=') {
            self.bump();
            n += 1;
        }
        if self.peek(0) == Some('>') {
            if n < 2 {
                return Err(self.err("invalid link '=>' (thick links are written '==>')"));
            }
            self.bump();
            self.push(
                TokKind::Link(LinkSpec { line: LineKind::Thick, tail: Head::None, head: Head::Arrow, half: Half::Full }),
                line,
                col,
                space,
            );
        } else if n >= 2 {
            self.push(
                TokKind::Link(LinkSpec { line: LineKind::Thick, tail: Head::None, head: Head::None, half: Half::Open }),
                line,
                col,
                space,
            );
        } else {
            return Err(self.err("invalid link '=' (thick links are written '==>')"));
        }
        Ok(())
    }

    fn dash_run(&mut self, line: u32, col: u32, space: bool) -> Result<(), ParseError> {
        let mut n = 0;
        while self.peek(0) == Some('-') {
            self.bump();
            n += 1;
        }
        match self.peek(0) {
            Some('>') => {
                if n < 2 {
                    return Err(self.err("invalid link '->' (arrows are written '-->')"));
                }
                self.bump();
                self.push(
                    TokKind::Link(LinkSpec { line: LineKind::Solid, tail: Head::None, head: Head::Arrow, half: Half::Full }),
                    line,
                    col,
                    space,
                );
            }
            Some('x') => {
                if n < 2 {
                    return Err(self.err("invalid link '-x' (cross links are written '--x')"));
                }
                self.bump();
                self.push(
                    TokKind::Link(LinkSpec { line: LineKind::Solid, tail: Head::None, head: Head::Cross, half: Half::Full }),
                    line,
                    col,
                    space,
                );
            }
            Some('o') => {
                if n < 2 {
                    return Err(self.err("invalid link '-o' (circle links are written '--o')"));
                }
                self.bump();
                self.push(
                    TokKind::Link(LinkSpec { line: LineKind::Solid, tail: Head::None, head: Head::Circle, half: Half::Full }),
                    line,
                    col,
                    space,
                );
            }
            Some('.') => {
                // Dotted family: '-.' then optional dashes then '>' (full),
                // or open half for the label form '-. text .->'
                self.bump(); // '.'
                while self.peek(0) == Some('-') {
                    self.bump();
                }
                if self.peek(0) == Some('>') {
                    self.bump();
                    self.push(
                        TokKind::Link(LinkSpec { line: LineKind::Dotted, tail: Head::None, head: Head::Arrow, half: Half::Full }),
                        line,
                        col,
                        space,
                    );
                } else {
                    self.push(
                        TokKind::Link(LinkSpec { line: LineKind::Dotted, tail: Head::None, head: Head::None, half: Half::Open }),
                        line,
                        col,
                        space,
                    );
                }
            }
            _ => {
                // A lone '-' between idents is an open link (mermaid parses
                // A-B as A --- B).
                self.push(
                    TokKind::Link(LinkSpec { line: LineKind::Solid, tail: Head::None, head: Head::None, half: Half::Open }),
                    line,
                    col,
                    space,
                );
            }
        }
        Ok(())
    }

    fn dot_or_ident(&mut self, line: u32, col: u32, space: bool) -> Result<(), ParseError> {
        // Closing half of a dotted labeled link: '.->'
        if self.peek(1) == Some('-') && self.peek(2) == Some('>') {
            for _ in 0..3 {
                self.bump();
            }
            self.push(
                TokKind::Link(LinkSpec { line: LineKind::Dotted, tail: Head::None, head: Head::Arrow, half: Half::Close }),
                line,
                col,
                space,
            );
            return Ok(());
        }
        self.ident(line, col, space)
    }

    fn ident(&mut self, line: u32, col: u32, space: bool) -> Result<(), ParseError> {
        let mut s = String::new();
        while let Some(c) = self.peek(0) {
            if !is_ident_char(c) {
                break;
            }
            // '.->' terminates an ident (dotted close link).
            if c == '.' && self.peek(1) == Some('-') && self.peek(2) == Some('>') {
                break;
            }
            s.push(c);
            self.bump();
        }
        if s.is_empty() {
            let c = self.peek(0).unwrap_or(' ');
            return Err(self.err(format!("unexpected character '{c}'")));
        }
        // Skippable statement lines (classDef, style, ...) are dropped here:
        // their bodies contain characters that are not valid tokens.
        if self.at_line_start && SKIP_LINE_KEYWORDS.contains(&s.as_str()) {
            while self.peek(0).is_some() && self.peek(0) != Some('\n') {
                self.bump();
            }
            return Ok(());
        }
        self.push(TokKind::Ident(s), line, col, space);
        Ok(())
    }
}

/// Characters allowed inside an identifier run: alphanumerics, a few
/// punctuation marks that occur in labels, and any non-ASCII character that
/// is not itself a token (so CJK label text lexes as one run).
fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric()
        || matches!(c, '_' | '.' | '?' | '!' | '\'' | ',' | '@' | '#' | '*' | '+')
        || (!c.is_ascii() && !"[](){}|&;<>~=\"'%".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;
    use diagram::{Head, LineKind};

    fn toks(src: &str) -> Vec<Tok> {
        tokenize(src).unwrap()
    }

    fn kinds(src: &str) -> Vec<TokKind> {
        toks(src).into_iter().map(|t| t.kind).collect()
    }

    fn link(src: &str) -> LinkSpec {
        match kinds(src).into_iter().find(|k| matches!(k, TokKind::Link(_))) {
            Some(TokKind::Link(l)) => l,
            other => panic!("no link in {other:?}"),
        }
    }

    // Dash runs of any length collapse to one operator; without a head
    // character they are the open half used by labeled links.
    #[test]
    fn solid_arrows() {
        assert_eq!(link("-->"), LinkSpec { line: LineKind::Solid, tail: Head::None, head: Head::Arrow, half: Half::Full });
        assert_eq!(link("---->"), LinkSpec { line: LineKind::Solid, tail: Head::None, head: Head::Arrow, half: Half::Full });
        assert_eq!(link("--"), LinkSpec { line: LineKind::Solid, tail: Head::None, head: Head::None, half: Half::Open });
        assert_eq!(link("---"), LinkSpec { line: LineKind::Solid, tail: Head::None, head: Head::None, half: Half::Open });
    }

    // Dotted and thick mirror solid: `-.`/`==` are open halves for labeled
    // links, otherwise the full arrow.
    #[test]
    fn dotted_and_thick() {
        assert_eq!(link("-.->"), LinkSpec { line: LineKind::Dotted, tail: Head::None, head: Head::Arrow, half: Half::Full });
        assert_eq!(link("-.-->"), LinkSpec { line: LineKind::Dotted, tail: Head::None, head: Head::Arrow, half: Half::Full });
        assert_eq!(link("-."), LinkSpec { line: LineKind::Dotted, tail: Head::None, head: Head::None, half: Half::Open });
        assert_eq!(link(".->"), LinkSpec { line: LineKind::Dotted, tail: Head::None, head: Head::Arrow, half: Half::Close });
        assert_eq!(link("==>"), LinkSpec { line: LineKind::Thick, tail: Head::None, head: Head::Arrow, half: Half::Full });
        assert_eq!(link("=="), LinkSpec { line: LineKind::Thick, tail: Head::None, head: Head::None, half: Half::Open });
    }

    // Operators that carry their own end marks instead of a plain arrow.
    #[test]
    fn special_links() {
        assert_eq!(link("~~~"), LinkSpec { line: LineKind::Invisible, tail: Head::None, head: Head::None, half: Half::Full });
        assert_eq!(link("<-->"), LinkSpec { line: LineKind::Solid, tail: Head::Arrow, head: Head::Arrow, half: Half::Full });
        assert_eq!(link("--x"), LinkSpec { line: LineKind::Solid, tail: Head::None, head: Head::Cross, half: Half::Full });
        assert_eq!(link("--o"), LinkSpec { line: LineKind::Solid, tail: Head::None, head: Head::Circle, half: Half::Full });
    }

    // Mermaid needs at least two dashes: `->`, lone `~` and `=` must be
    // lex errors, not silently-shortened links.
    #[test]
    fn invalid_links() {
        assert!(tokenize("A -> B").is_err());
        assert!(tokenize("A ~ B").is_err());
        assert!(tokenize("A = B").is_err());
    }

    #[test]
    fn single_dash_is_open_link() {
        assert_eq!(
            link("A-B"),
            LinkSpec { line: LineKind::Solid, tail: Head::None, head: Head::None, half: Half::Open }
        );
    }

    // Every shape family lexes its brackets as distinct open/close tokens so
    // the parser can match the text run between them.
    #[test]
    fn shapes_and_idents() {
        assert_eq!(
            kinds("A[text] B(round) C([stadium]) D[[sub]] E((circle)) F[(cyl)] G{diamond} H{{hex}} I[/para/] J[\\back\\]"),
            vec![
                TokKind::Ident("A".into()),
                TokKind::LRect,
                TokKind::Ident("text".into()),
                TokKind::RRect,
                TokKind::Ident("B".into()),
                TokKind::LRound,
                TokKind::Ident("round".into()),
                TokKind::RRound,
                TokKind::Ident("C".into()),
                TokKind::LStadium,
                TokKind::Ident("stadium".into()),
                TokKind::RStadium,
                TokKind::Ident("D".into()),
                TokKind::LSub,
                TokKind::Ident("sub".into()),
                TokKind::RSub,
                TokKind::Ident("E".into()),
                TokKind::LCircle,
                TokKind::Ident("circle".into()),
                TokKind::RCircle,
                TokKind::Ident("F".into()),
                TokKind::LCyl,
                TokKind::Ident("cyl".into()),
                TokKind::RCyl,
                TokKind::Ident("G".into()),
                TokKind::LDiamond,
                TokKind::Ident("diamond".into()),
                TokKind::RDiamond,
                TokKind::Ident("H".into()),
                TokKind::LHex,
                TokKind::Ident("hex".into()),
                TokKind::RHex,
                TokKind::Ident("I".into()),
                TokKind::LPara,
                TokKind::Ident("para".into()),
                TokKind::RPara,
                TokKind::Ident("J".into()),
                TokKind::LParaBack,
                TokKind::Ident("back".into()),
                TokKind::RParaBack,
            ]
        );
    }

    // A labeled dotted link is open half, label, close half: `-.` must not
    // swallow the following text, and `.->` must terminate the label.
    #[test]
    fn dotted_label_form_tokens() {
        // A -. text .-> B
        let ks = kinds("A -. text .-> B");
        assert_eq!(
            ks,
            vec![
                TokKind::Ident("A".into()),
                TokKind::Link(LinkSpec { line: LineKind::Dotted, tail: Head::None, head: Head::None, half: Half::Open }),
                TokKind::Ident("text".into()),
                TokKind::Link(LinkSpec { line: LineKind::Dotted, tail: Head::None, head: Head::Arrow, half: Half::Close }),
                TokKind::Ident("B".into()),
            ]
        );
    }

    #[test]
    fn ident_with_dash_is_link() {
        // A-B is a link, matching mermaid.
        let ks = kinds("A-B");
        assert_eq!(ks[0], TokKind::Ident("A".into()));
        assert!(matches!(ks[1], TokKind::Link(_)));
        assert_eq!(ks[2], TokKind::Ident("B".into()));
    }

    // `.` is an ident character (dotted node ids), so only the `.->`
    // sequence may break a run.
    #[test]
    fn idents_with_dots() {
        assert_eq!(kinds("a.b_c1"), vec![TokKind::Ident("a.b_c1".into())]);
    }

    // Quoted text is verbatim: operators and brackets inside a label must
    // not become tokens.
    #[test]
    fn quoted_strings() {
        let ks = kinds(r#"A["hello (world) --> ok"]"#);
        assert_eq!(ks[1], TokKind::LRect);
        assert_eq!(ks[2], TokKind::Str("hello (world) --> ok".into()));
        assert_eq!(ks[3], TokKind::RRect);
    }

    // `\"` and `\\` fold to their single character; any other `\c` keeps
    // both, since label text may legitimately contain backslashes.
    #[test]
    fn escaped_quote() {
        let ks = kinds(r#"A["say \"hi\""]"#);
        assert_eq!(ks[2], TokKind::Str(r#"say "hi""#.into()));
    }

    // `%%` comments and `%%{...}%%` directives vanish, but each still ends
    // at its line break — hence the doubled Newline before `C`.
    #[test]
    fn comments_skipped() {
        let ks = kinds("%% a comment\nA --> B %% trailing\n%%{init: {'a':1}}%%\nC");
        assert_eq!(
            ks,
            vec![
                TokKind::Newline,
                TokKind::Ident("A".into()),
                TokKind::Link(LinkSpec { line: LineKind::Solid, tail: Head::None, head: Head::Arrow, half: Half::Full }),
                TokKind::Ident("B".into()),
                TokKind::Newline,
                TokKind::Newline,
                TokKind::Ident("C".into()),
            ]
        );
    }

    // Ignorable statements are dropped whole — `fill:#f9f` would not lex —
    // but their line breaks remain as Newline tokens.
    #[test]
    fn skip_keywords_wholesale() {
        let ks = kinds("style A fill:#f9f,stroke:#333\nclassDef cls color:red\nA --> B");
        assert_eq!(
            ks,
            vec![
                TokKind::Newline,
                TokKind::Newline,
                TokKind::Ident("A".into()),
                TokKind::Link(LinkSpec { line: LineKind::Solid, tail: Head::None, head: Head::Arrow, half: Half::Full }),
                TokKind::Ident("B".into()),
            ]
        );
    }

    // HTML entities are decoded and lexed as ordinary ident characters.
    #[test]
    fn entities_decoded() {
        let ks = kinds("A[a &amp; b]");
        assert_eq!(ks[2], TokKind::Ident("a".into()));
        assert_eq!(ks[3], TokKind::Ident("&".into()));
        assert_eq!(ks[4], TokKind::Ident("b".into()));
    }

    // `<br>` matches case-insensitively and with an optional space before
    // the slash (`<Br />`).
    #[test]
    fn br_token() {
        let ks = kinds("A[foo<br>bar]");
        assert_eq!(ks[3], TokKind::Br);
        let ks = kinds("A[foo<Br />bar]");
        assert_eq!(ks[3], TokKind::Br);
    }

    // Spacing decides whether reassembled label text gains a space, so it
    // must be recorded even where it changes nothing visually (`A  -->B`).
    #[test]
    fn space_before_tracked() {
        let ts = toks("A --> B");
        assert!(!ts[0].space_before);
        assert!(ts[1].space_before);
        assert!(ts[2].space_before);
        let ts = toks("A  -->B");
        assert!(!ts[2].space_before); // B is glued to the link
    }

    // Positions feed ParseError, whose line/col are 1-based by convention.
    #[test]
    fn positions_are_one_based() {
        let ts = toks("A -->\n  B");
        assert_eq!((ts[0].line, ts[0].col), (1, 1));
        assert_eq!((ts[3].line, ts[3].col), (2, 3));
    }

    #[test]
    fn semicolon_separator() {
        assert_eq!(kinds("A;B"), vec![TokKind::Ident("A".into()), TokKind::Semi, TokKind::Ident("B".into())]);
    }

    #[test]
    fn link_text_reconstruction() {
        // Link tokens inside reconstructed label text render their operator,
        // not a placeholder.
        assert_eq!(toks("A -->|x -->| B")[4].text(), "-->");
        assert_eq!(toks("A ==> B")[1].text(), "==>");
    }
}
