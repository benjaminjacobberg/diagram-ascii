# diagram-ascii

Convert text diagrams into ASCII/Unicode character art — render [Mermaid](https://mermaid.js.org) diagrams in your terminal, code comments, commit messages, and plain-text docs. No browser, no Node, no JavaScript: a single self-contained Rust binary.

```sh
$ diagram-ascii diagram.mmd
$ cargo run -- diagram.mmd        # local testing: build + run in one step
```

```text
  ┌────────────┐
  │   Source   │
  │.mmd / stdin│
  └────────────┘
        ┌┘
        ▼
   ┌─────────┐
   │ cli.rs  │
   │clap args│
   └─────────┘
        └─────┐
              ▼
       ┌─────────────┐
       │   lib.rs    │
       │render_string│
       └─────────────┘
              └ &str ──┐
               ┌───────┼───── crates/mermaid/ ───────────────────┐
               │       ▼                                         │
               │┌─────────────┐                                  │
               ││  lib.rs     │                                  │
               ││Mermaid claim│                                  │
               │└─────────────┘                                  │
               │       └────────────┐                            │
               │                    ▼                            │
               │           ┌────────────────┐                    │
               │           │    lexer.rs    │                    │
               │           │   tokenizer    │                    │
               │           └────────────────┘                    │
               │            └─────┐        └────────────┐        │
               │                  ▼                     ▼        │
               │         ┌─────────────────┐   ┌────────────────┐│
               │         │     flow.rs     │   │     seq.rs     ││
               │         │flowchart grammar│   │   and class.rs ││
               │         └─────────────────┘   └────────────────┘│
               └──────────────────┬─────────────────────┬────────┘
                             ┌────┘     ┌───────────────┘
                             ▼          ▼
                           ┌──────────────┐
                           │crates/diagram│
                           │ Diagram (IR) │
                           └──────────────┘
                       ┌─────┘ Diagram  └───┐
               ┌───────┼─ crates/layout/ ───┼─────────┐
               │       ▼                    ▼         │
               │┌─────────────┐   ┌──────────────────┐│
               ││   flow.rs   │   │      seq.rs      ││
               ││Sugiyama-lite│   │row / column model││
               │└─────────────┘   └──────────────────┘│
               └───────┬────────────────────┬─────────┘
                       │                    │
                 ┌─────┘ Layout─ Layout ────┘
           ┌── crates/render/ ─────┐
           │     ▼           ▼     │
           │ ┌───────┐   ┌──────┐  │
           │ │flow.rs│   │seq.rs│  │
           │ └───────┘   └──────┘  │
           │   ┌─┘           │     │
           │   ▼             ▼     │
           │  ┌───────────────┐    │
           │  │  charset.rs   │    │
           │  │Unicode / ASCII│    │
           │  └───────────────┘    │
           │          └┐           │
           │           ▼           │
           │┌─────────────────────┐│
           ││      canvas.rs      ││
           ││char grid + junctions││
           │└─────────────────────┘│
           └───────────┬───────────┘
                    ┌──┘ String
                    ▼
              ┌──────────┐
              │  stdout  │
              │or -o FILE│
              └──────────┘
``````

Sequence diagrams too — `sequence.mmd` draws this app's own pipeline with itself:

```sh
$ diagram-ascii sequence.mmd
```

```text
          ┌────────┐        ┌──────┐              ┌──────┐        ┌──────┐  ┌───────┐  ┌───────┐
          │terminal│        │cli.rs│              │lib.rs│        │parse/│  │layout/│  │render/│
          └────────┘        └──────┘              └──────┘        └──────┘  └───────┘  └───────┘
               │                │                     │               │         │          │
               1. FILE or stdin │                     │               │         │          │
               ├───────────────▶█                     │               │         │          │
               │                █                     │               │         │          │
               │                █2. render_string(src)│               │         │          │
               │                █────────────────────▶█               │         │          │
               │                █                     █               │         │          │
               │                █                     █ 3. parse(src) │         │          │
               │                █                     █──────────────▶█         │          │
               │                █                     █               █         │          │
               │                █                     █    ┌────────────────────┐          │
               │                █                     █    │detect, lex, grammar│          │
               │                █                     █    └────────────────────┘          │
               │                █                     █               █         │          │
               │                █                     █4. Diagram (IR)█         │          │
               │                █                     █◀┄┄┄┄┄┄┄┄┄┄┄┄┄┄█         │          │
               │                █                     █               │         │          │
               │                █                     █    5. build(Diagram)    │          │
               │                █                     █───────────────┼────────▶█          │
               │                █                     █               │         █          │
               │                █                     █        6. Layout        █          │
               │                █                     █◀┄┄┄┄┄┄┄┄┄┄┄┄┄┄┼┄┄┄┄┄┄┄┄┄█          │
               │                █                     █               │         │          │
               │                █                     █         7. paint(Layout)│          │
               │                █                     █───────────────┼─────────┼─────────▶█
               │                █                     █               │         │          █
               │                █                     █             8. String   │          █
               │                █                     █◀┄┄┄┄┄┄┄┄┄┄┄┄┄┄┼┄┄┄┄┄┄┄┄┄┼┄┄┄┄┄┄┄┄┄┄█
               │                █                     █               │         │          │
               │                █      9. String      █               │         │          │
               │                █◀┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄█               │         │          │
               │                █                     │               │         │          │
             ┌─┼─ alt: -o FILE ───┐                   │               │         │          │
             │ 10. write output █ │                   │               │         │          │
             │ │◀───────────────█ │                   │               │         │          │
             │ │                █ │                   │               │         │          │
             ├─┼──── stdout ──────┤                   │               │         │          │
             │ 11. print output █ │                   │               │         │          │
             │ │◀───────────────█ │                   │               │         │          │
             │ │                █ │                   │               │         │          │
             └─┼──────────────────┘                   │               │         │          │
               │  12. exit 0    █                     │               │         │          │
               │◀┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄█                     │               │         │          │
               │                │                     │               │         │          │
               │                │                     │               │         │          │
               │                │                     │               │         │          │
```

Class diagrams too — `class.mmd` is in this repo as well:

```sh
$ diagram-ascii class.mmd
```

```text

     ┌───┐
     │Zoo│
     └───┘
       ◇─────┐ 1 houses 0..*
             │
  ┌────────────────────┐
  │   <<interface>>    │
  │       Animal       │
  ├────────────────────┤
  │+String name        │
  ├────────────────────┤
  │+eat(Food food) bool│
  └────────────────────┘
   △────────────────┐ △
     ┌──────────────┴─┘
   ┌───┐   ┌────────────────┐
   │Cat│   │    Good Dog    │
   └───┘   ├────────────────┤
           │-bone_count: int│
           ├────────────────┤
           │+fetch()$       │
           └────────────────┘
               ┌────◆
               │
            ┌────┐
            │Bone│
            └────┘
```

## Usage

```
diagram-ascii [OPTIONS] [FILE]

Reads from stdin when FILE is omitted or "-".

  -f, --format <FORMAT>  Input format (auto|mermaid) [default: auto]
  -a, --ascii            ASCII-only characters (- | + v ^ < >) instead of
                         Unicode box drawing
  -d, --direction <DIR>  Override flowchart direction (TD, TB, LR, RL, BT)
  -w, --wrap <N>         Wrap labels at N display columns
  -o, --output <FILE>    Write output to FILE instead of stdout
      --lenient          Downgrade recoverable parse errors to warnings
  -h, --help             Print help
  -V, --version          Print version
```

Exit codes: `0` success, `1` parse error, `2` usage/IO/unknown format. Warnings
go to stderr; stdout stays pipe-clean.

```console
$ cat diagram.mmd | diagram-ascii --ascii        # dumb-terminal safe
$ diagram-ascii -d LR diagram.mmd                # force left-to-right
$ diagram-ascii -w 30 big-diagram.mmd -o out.txt # wrap long labels
```

## Supported Mermaid syntax

**Flowcharts** (`flowchart`/`graph`, directions `TD`/`TB`/`LR`/`RL`/`BT`):

- Node shapes: `[rect]`, `(round)`, `([stadium])`, `[[subroutine]]`, `((circle))`,
  `[(cylinder)]`, `{diamond}`, `{{hexagon}}`, `[/parallelogram/]`, `[\back\]`
- Edge styles: `-->`, `---`, `-.->`, `==>`, `~~~` (invisible), `--x`, `--o`, `<-->`
- Edge labels: `A -- text --> B` and `A -->|text| B`
- Chaining and conjunctions: `A --> B --> C`, `A --> B & C`, `A & B --> C`
- Subgraphs (nested, titled, edges to/from subgraph ids)
- Quoted labels with `<br>` line breaks, HTML entities, CJK (measured by
  display width)
- Parsed and ignored: `classDef`, `class`, `style`, `linkStyle`, `click`,
  `%%` comments, `%%{...}%%` directives

**Sequence diagrams** (`sequenceDiagram`):

- `participant`/`actor` with `as` aliases
- Messages: `->>`, `-->>`, `->`, `-->`, `-x`, `--x`, `-)`, `--)`, `<<->>`, `<<-->>`
- Activations: `+`/`-` markers and explicit `activate`/`deactivate`
- `Note left of` / `right of` / `over`
- Frames: `loop`, `alt`/`else`, `opt`, `par`/`and`, `critical`, `break`
- `autonumber [N]`

**Class diagrams** (`classDiagram`, directions `TB`/`BT`/`LR`/`RL`):

- `class` declarations: brace bodies, `X : member` lines, display names
  (`class Duck["Duck label"]`), generics (`class Square~Shape~` renders as
  `Square<Shape>`), stereotypes (`<<interface>>`, inline annotations)
- Members: visibility markers (`+` `-` `#` `~`), classifiers (`*` abstract,
  `$` static), fields and methods split into compartments; `--` / `..` in a
  class body insert solid/dotted dividers
- Relations: `<|--`, `--|>`, `*--`, `--*`, `o--`, `--o`, `-->`, `--`, `..>`,
  `..|>`, `<|..`, `<..`, `..`, with `: label` and quoted cardinalities
  (rendered inline with the edge label). Inheritance/realization run
  parent → child so parents rank above.
- `namespace` blocks (nested; class names resolve globally across them),
  `note for X "..."` and `note "..."` (attached with an invisible edge)
- Parsed and ignored: `classDef`, `cssClass`, `style`, `linkStyle`, `click`,
  `callback`, `classList`, `%%` comments, `%%{...}%%` directives

Not (yet) supported: styling is ignored, `direction` statements inside
namespaces are ignored with a warning, and exotic syntax fails with a
line/column error (try `--lenient` to skip past it).

## Building

```
cargo build --release
```

Runtime dependencies: none. Rust 2024 edition.

## Development

```
cargo test                                   # unit + golden + CLI + corpus tests
UPDATE_GOLDEN=1 cargo test --test golden     # regenerate golden fixtures
cargo clippy --all-targets                   # lint
```

Golden fixtures live in `tests/golden/` — they are the visual contract for the
renderer; regenerate deliberately and review the diff.

## Architecture

A Cargo workspace, one crate per bounded context; the dependency DAG
`mermaid → diagram ← layout → render` is compiler-enforced. The pipeline is
`parse → IR → layout → render`, with formats pluggable as frontends over a
shared intermediate representation:

- `crates/diagram/` — the shared kernel: frontend-agnostic IR, the
  `ParseError`/`Warnings` vocabulary, and the `Frontend` contract every
  input format implements
- `crates/mermaid/` — the Mermaid frontend (tokenizer, flowchart grammar,
  sequence and class line scanners); new graph languages are new frontend
  crates alongside it
- `crates/layout/` — Sugiyama-lite flowchart layout (ranking, barycenter
  ordering, channel-based orthogonal edge routing) and the sequence
  row/column model
- `crates/render/` — character-grid canvas with junction merging (corners,
  tees and crossings fall out of side-mask unions), Unicode and ASCII
  charsets
- `src/` — the composition root: format detection, the frontend registry,
  pipeline orchestration (`render_string`) and the clap CLI

## Known limitations

- Edge labels beside straight vertical edges reserve their own channel row;
  very long labels may still overlap neighbouring nodes.
- Subgraphs whose members interleave with unrelated nodes omit their border
  (with a warning) rather than draw a wrong box.
- Wide characters in terminals vary; all measurements use
  [unicode-width](https://crates.io/crates/unicode-width) display width.
