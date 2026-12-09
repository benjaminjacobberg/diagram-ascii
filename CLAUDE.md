# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What this is

`diagram-ascii` converts text diagrams (Mermaid flowcharts, sequence diagrams, class diagrams) into ASCII/Unicode character art. Self-contained Rust workspace, no runtime dependencies, Rust 2024 edition. Two binaries: the `diagram-ascii` CLI and the `diagram-ascii-mcp` MCP server.

## Commands

```sh
cargo test --workspace                                 # unit + golden + corpus + CLI + MCP
cargo test -p pipeline --test golden golden_flow_basic # single golden test
UPDATE_GOLDEN=1 cargo test -p pipeline --test golden   # regenerate golden fixtures
cargo clippy --workspace --all-targets                 # lint every crate
cargo run -p diagram-ascii-cli -- diagram.mmd          # build + render a file
```

The workspace root is a virtual manifest (no `src/`), so plain `cargo test`
already runs every member; `--workspace` just says so explicitly.

## Golden fixtures are the visual contract

`crates/pipeline/tests/golden/*.txt` pin exact rendered output. When renderer or layout changes alter output, regenerate with `UPDATE_GOLDEN=1 cargo test -p pipeline --test golden` and **review the diff deliberately** — the fixtures are how rendering correctness is judged, so eyeball that each changed diagram still looks right. `crates/pipeline/tests/corpus/*.mmd` are smoke tests only (must parse and render non-empty; exact art not pinned).

## Architecture

Pipeline: `source → parse → Diagram (IR) → layout::build → Layout → render::paint → String`, orchestrated by `render_string` in `crates/pipeline/src/lib.rs` — the composition root, which owns format detection and the frontend registry.

One crate per bounded context under `crates/`; the dependency DAG `mermaid → diagram ← layout → render`, fed by `pipeline → {mermaid, diagram, layout, render}` and wrapped by `cli → pipeline ← mcp`, is compiler-enforced, so a frontend can never reach into layout or render:

- **`crates/diagram/`** — the shared kernel (depends on nothing but `thiserror`): frontend-agnostic IR. `DiagramBody::Flow(FlowDiagram)` or `Seq(SeqDiagram)`. Class diagrams are flow diagrams: classes are `Node`s with `Shape::Record` + `RecordSpec` (title lines, dividers), relations are `Edge`s with UML `Head` kinds (`Triangle`, `Diamond`, `HDiamond`). Also carries the shared vocabulary: `ParseError`/`Warnings` (`error.rs`) and the `Frontend` contract (`claims` + `parse`, `Output: Into<Diagram>`).
- **`crates/mermaid/`** — the one frontend: `lexer.rs` (tokenizer), `flow.rs` (flowchart grammar), `seq.rs`/`class.rs` (line scanners). New input formats (plantuml, dot) are new frontend crates implementing `diagram::Frontend` — never plumb format-specific types downstream.
- **`crates/layout/`** — `flow.rs` is Sugiyama-lite: ranking, barycenter ordering, channel-based orthogonal edge routing (the biggest file in the repo). `seq.rs` is a row/column model for sequence diagrams. `lib.rs` holds the layout data types (`NodeBox`, `EdgeRoute`, `FlowLayout`, `SeqLayout`) and the side-mask consts (`N`/`E`/`S`/`W`) the renderer's glyph tables index by.
- **`crates/render/`** — `canvas.rs` is a char grid; junctions (corners, tees, crossings) emerge from side-mask unions rather than explicit drawing. `charset.rs` switches Unicode box-drawing ↔ plain ASCII (`- | + v ^ < >`). `flow.rs`/`seq.rs` paint their respective layouts.
- **`crates/pipeline/`** — the composition root: format detection, the frontend registry and `render_string` orchestration. Its `tests/` hold the golden and corpus fixtures.
- **`crates/cli/`** — the `diagram-ascii` binary: a thin clap wrapper over `render_string`.
- **`crates/mcp/`** — the `diagram-ascii-mcp` binary: an MCP server (rmcp, stdio transport) exposing a single `render_diagram` tool. Parse errors are tool-level errors carrying 1-based line/col so callers can fix and retry; diagnostics go to stderr, stdout is protocol traffic only.

Keep the crate count at the number of genuinely separate models — a new frontend crate or a canvas extraction (when it gets a second consumer) are the expected next splits, not more crates for their own sake.

## Design patterns we follow

Practices from the Rust design patterns book. Structural patterns ease how entities relate; behavioural ones separate responsibilities. Follow these by default; deviate with a reason.

### Structural

**Compose structs** — split a large struct into smaller ones so parts can be borrowed independently. A borrow-checker fight between two fields of the same struct is the signal:

```rust
struct Chart { canvas: Canvas, title: String }

let title = &mut chart.title;
paint_header(&chart);         // ERROR: &chart borrows the whole struct
```

Decompose, then borrow only the part a function needs:

```rust
struct Title(String);
struct Chart { canvas: Canvas, title: Title }

let title = &mut chart.title;
paint_header(&chart.canvas);  // fine: disjoint borrows
```

This usually reveals better factoring too — but if the smaller pieces aren't good abstractions, fix the design rather than forcing the split.

**Prefer small crates** — one thing well per crate. This repo realizes that as a Cargo workspace: one crate per bounded context under a single self-contained binary. Keep runtime dependencies minimal (the `diagram` kernel crate has none), and extract a piece as its own crate when it generalizes (e.g. the char-grid canvas getting a second consumer) rather than growing a grab-bag. Mind the trade-offs: crates.io is uncurated, mismatched versions of a crate are incompatible types, and the compiler does no LTO across crates by default.

**Contain unsafety in small modules** — there is no `unsafe` in this codebase; keep it that way. If one becomes unavoidable, put every `unsafe` block in the smallest module that can uphold the invariant, and expose only a safe API on top:

```rust
// unsafety confined to one auditable module...
pub(crate) mod raw {
    /// SAFETY: `i < buf.len()`.
    pub(crate) unsafe fn put(buf: &mut [char], i: usize, c: char) {
        *buf.get_unchecked_mut(i) = c;
    }
}
// ...behind a safe wrapper that upholds the invariant
impl Canvas {
    pub fn set(&mut self, x: usize, y: usize, c: char) {
        let i = y * self.width + x;
        if i < self.buf.len() {
            unsafe { raw::put(&mut self.buf, i, c) }
        }
    }
}
```

**Custom traits for complex bounds** — when a bound grows long or repeats on every struct/impl (especially `Fn` traits), name it as a trait and fold type parameters into an associated type with a blanket impl:

```rust
// Instead of repeating F: FnMut(&str) -> Result<T, ParseError>, T: Into<Diagram> everywhere:
trait Frontend {
    type Output: Into<Diagram>;
    fn parse(&mut self, src: &str) -> Result<Self::Output, ParseError>;
}

impl<F, T> Frontend for F
where
    F: FnMut(&str) -> Result<T, ParseError>,
    T: Into<Diagram>,
{
    type Output = T;
    fn parse(&mut self, src: &str) -> Result<Self::Output, ParseError> {
        self(src)
    }
}
```

Callers keep using plain closures; the codebase gets one named abstraction to hang behavior on.

### Behavioural

**Command** — model actions as data so they can be stored, ordered, replayed, or undone:

```rust
trait Stmt {
    fn apply(&self, d: &mut FlowDiagram);
}

struct AddEdge(Edge);
impl Stmt for AddEdge {
    fn apply(&self, d: &mut FlowDiagram) { /* ... */ }
}

// A script is Vec<Box<dyn Stmt>>; play it forward, or in reverse to undo.
```

The frontends already work this way: each flow statement / `SeqStmt` is a command the layout executes. Keep new statement types as IR data (see gotchas below), not logic scattered through render.

**Interpreter** — for a recurring problem, define a small language plus an interpreter for its instances rather than hand-solving each one. This is the pipeline itself: `source → lexer → grammar (flow.rs) → Diagram IR → layout/render interpret the IR`. New input formats are new frontends interpreting into the same IR. Unlike the book's toy example, never panic on malformed input — return `ParseError` with 1-based line/col or push to `Warnings`.

**Newtype** — wrap primitives in single-field tuple structs to get distinct, zero-cost types; unlike `type` aliases they cannot be confused with the wrapped type:

```rust
pub struct NodeId(pub String);   // already done in diagram.rs

pub struct Col(pub usize);
pub struct Row(pub usize);
fn route(from: (Col, Row), to: (Col, Row)) { /* can't swap x and y by accident */ }
```

Use newtypes for ids, units, and coordinates. Keep the inner field private unless deliberately open; expose methods instead of the raw value (see `Warnings` in `error.rs`).

**RAII guards** — tie finalisation to `Drop` and mediate all access through a guard object, so release happens even on `?` or panic, and use-after-release is impossible by construction:

```rust
pub struct Guard<'a, T> { data: &'a mut T /* plus lock / file / ... */ }

impl<T> Drop for Guard<'_, T> {
    fn drop(&mut self) { /* release / flush / unlock */ }
}

impl<T> Deref for Guard<'_, T> { type Target = T; } // ergonomic access; optional
```

Any resource needing finalisation (lock, temp file, buffered flush) should be a guard, not a call-site obligation.

**Strategy** — keep the algorithm skeleton fixed and swap implementations behind one interface. `charset.rs` is the example: render paints the same skeleton against `&Charset` (the `UNICODE` or `ASCII` table). For behaviour rather than data, use a trait or a closure. Prefer generic static dispatch (`fn paint<C: Charset>(...)`); reach for `dyn` only when implementations must be mixed at runtime.

**Visitor** — layer algorithms over heterogeneous data without changing the data. Our ASTs are the enums in `diagram.rs` (`DiagramBody`, `SeqStmt`, `Shape`, …); write visitors plus shared `walk_*` traversal functions instead of duplicating match arms:

```rust
trait Visitor {
    fn visit_flow(&mut self, f: &FlowDiagram);
    fn visit_seq(&mut self, s: &SeqDiagram);
}

fn walk(body: &DiagramBody, v: &mut dyn Visitor) {
    match body {
        DiagramBody::Flow(f) => v.visit_flow(f),
        DiagramBody::Seq(s) => v.visit_seq(s),
    }
}
```

Visitors can be stateful (carry information between nodes). Use for validation, stats, or future exporters.

## Documentation

All code gets docs: public items always, private items whenever the *why* isn't obvious from the code. The references are the rustdoc book's "How to write documentation" and the rustc-dev-guide's "Best Practices" for tests — the rules below distill them.

**Public API docs follow a fixed shape** — one-line summary, detail, at least one copy-pasteable example, advanced notes:

````rust
/// Renders `src` as a diagram and paints it to an ASCII/Unicode string.
///
/// Runs the full pipeline — parse, layout, paint — measuring all text by
/// display width, so CJK and wide characters stay aligned.
///
/// # Errors
///
/// Returns [`ParseError`] with 1-based line/col on malformed input.
/// Recoverable problems are collected in `warnings` instead.
///
/// # Examples
///
/// ```
/// let mut warnings = Warnings::new();
/// let art = render_string("flowchart TD\n  A --> B", &Options::default(), &mut warnings)?;
/// assert!(art.contains("A --> B"));
/// ```
pub fn render_string(src: &str, opts: &Options, warnings: &mut Warnings) -> Result<String, ParseError>
````

Everything before the first blank line is the summary — rustdoc reuses it in module overviews and search results, so keep it to one line. Don't restate types in prose; the signature is already hyperlinked:

```rust
/// Returns the width (usize) of the box.     // BAD: restates the signature
/// Width of the box, including padding.      // GOOD: says what the signature can't
fn width(&self) -> usize
```

Document reachable panics under `# Panics` and error cases under `# Errors`. In this crate malformed input is a `ParseError`/`Warnings`, never a panic, so `# Panics` is rare — reserved for genuine invariant panics (indexing, unwraps). Use `//!` at the top of a module, `///` on items, and intra-doc links (`` [`ParseError`] ``) instead of raw paths.

**Examples do the teaching** — real inputs a reader can copy, paste, and run with no edits; no `...` where the real thing is one line away. Prefer doctests over pseudo-code so examples can't rot silently: they run under `cargo test` like any other test.

**Tests are documented code too.** Name tests after what they exercise, never bare issue numbers — the issue reference belongs in a comment. Every non-trivial test carries a comment saying what it guards and why the trigger looks the way it does. Keep tests minimal (no unrelated noise; suppress irrelevant warnings) and treat flakiness as a defect — arguably worse than no test at all:

```rust
#[test]
fn test_12345() { /* ... */ }   // BAD: the name says nothing

// #12345 — with autonumber off, message lines must stay unnumbered.
#[test]
fn seq_autonumber_off_leaves_lines_unnumbered() { /* ... */ }   // GOOD
```

Comments inside code explain *why*, never *where* — see Anti-patterns: decorative banner comments. `///` carries the contract for rustdoc; `//` carries intent for the next maintainer.

## Commit style

Commits follow Conventional Commits. The message skeleton:

```
<type>[optional scope][!]: <description>

[optional body]

[optional footer(s)]
```

- **Type** — a lowercase noun: `feat` for new functionality, `fix` for a bug fix. Where they fit, also `docs`, `style`, `refactor`, `perf`, `test`, `build`, `ci`, `chore`, `revert` (a revert puts `This reverts commit <sha>.` in the body).
- **Scope** — optional; a noun naming the affected area in parentheses: `fix(mermaid):`, `feat(layout):`. Use the crate name when the change is contained to one crate.
- **Description** — a short imperative summary immediately after the colon + space; no trailing period.
- **Body** — optional, one blank line after the description; free-form paragraphs giving context and rationale.
- **Footers** — optional, one blank line after the body. Each footer is a word token (hyphens in place of spaces) followed by `: ` or ` #` and a value, e.g. `Refs: #133`, `Reviewed-by: Z`; values may span lines.

Only `feat`, `fix`, the `!` marker, and `BREAKING CHANGE` carry machine meaning — and map to semver: `fix` → patch, `feat` → minor, breaking → major. Every other type and footer token is for humans only.

**No attribution footers** — never append `Co-Authored-By` or any other generated-by trailer; the git author line is the only attribution.

**Breaking changes** go in the prefix as `!` immediately before the colon, or in a `BREAKING CHANGE: <description>` footer (`BREAKING-CHANGE` is the hyphenated synonym; never both). With `!` the footer may be omitted and the description explains the break:

```
feat(layout)!: collapse edge routing behind a single entry point

BREAKING CHANGE: `layout::flow::route_edges` is gone; call `layout::build` instead.
```

```
fix(mermaid): normalize `TB` to `Direction::Td` at parse time

Refs: #133
```

## Anti-patterns

A recurring problem "solved" in a way that is ineffective and risks being counterproductive. Knowing how *not* to solve a problem is as valuable as knowing how.

**Clone to satisfy the borrow checker** — never add `.clone()` just to make a borrow error go away. A clone makes a copy; mutations through it never reach the original, so the "fix" usually hides a real bug:

```rust
let mut x = 5;
let y = &mut (x.clone()); // clone erases the compile error...
*y += 1;                  // ...but mutates the copy; x is still 5
println!("{x}");
```

Clones must be deliberate, with cost and aliasing understood (the exception is `Rc`/`Arc`, whose clones share data). When borrows collide, restructure instead: compose structs (above), or `mem::{take, replace}` to mutate while keeping ownership. `cargo clippy --all-targets` flags some unnecessary clones — that is our lint gate.

**`#![deny(warnings)]` in the crate root** — do not do this:

```rust
#![deny(warnings)] // breaks the build whenever a warning lint becomes a hard error
```

Warning-level lints are a grace period before new hard errors and deprecations; denying all of them opts out of that stability guarantee and also blocks Clippy. Enforce a warning-free build in CI instead, decoupled from the source:

```sh
RUSTFLAGS="-D warnings" cargo build
```

**Deref polymorphism** — never use `Deref` to emulate inheritance between structs and "inherit" methods:

```rust
struct FlowLayouter { canvas: Canvas }

impl Deref for FlowLayouter {
    type Target = Canvas;
    fn deref(&self) -> &Canvas { &self.canvas }
}

layouter.set(x, y, c); // compiles via implicit deref — surprising to readers
```

It is implicit and unexpected; traits implemented for `Canvas` do not apply to `FlowLayouter` (no subtyping, so generic code breaks); methods see the inner type, not the wrapper; and it only fakes single inheritance. Instead, use traits or explicit facade methods (`fn set(&mut self, x: usize, y: usize, c: char) { self.canvas.set(x, y, c) }`). `Deref` is reserved for genuine pointer types — the RAII guards above and collections like `Vec` → slice.

**Decorative banner comments** — never write section-divider comments, in any form:

```rust
// ---------------------------------------------------------------------------
// Containers and nodes
// ---------------------------------------------------------------------------

    // -- finish --------------------------------------------------------------
```

Full-width banners and inline `// -- title -----` dividers alike, at any indentation: a rule of dashes plus a heading restates file geography the editor already shows; it goes stale as code moves and carries no information the structure doesn't. If a file genuinely needs a label that prominent, that is a signal to split it into a module instead. Comments should say what code cannot: doc comments (`///`) state contracts, inline comments explain *why* — never *where* you are in the file.

## Conventions and gotchas

- **Errors carry 1-based line/col** (`ParseError` in `error.rs`); recoverable problems become entries in the `Warnings` accumulator threaded through the pipeline (printed to stderr; stdout stays pipe-clean). `--lenient` downgrades recoverable errors to warnings.
- **Text is measured by display width** via `unicode-width`, not byte/char count — CJK and wide characters must go through it. Any new text-measuring code must too.
- Mermaid `TB` normalizes to `Direction::Td` at parse time; `--direction` CLI flag applies to flowcharts only (warning otherwise).
- Sequence `autonumber`, activations (`+`/`-`), and frames (`loop`/`alt`/`opt`/…) are modeled as `SeqStmt` variants in the IR and handled in layout/render separately — check both when adding a statement type.
- Exit codes (CLI): 0 success, 1 parse error, 2 usage/IO/unknown format. The MCP server exits 0 on clean shutdown, 2 on server error.
- Inline `#[cfg(test)]` unit tests live at the bottom of each `crates/mermaid/src/*.rs` file; parser changes should extend those, not just golden fixtures.
