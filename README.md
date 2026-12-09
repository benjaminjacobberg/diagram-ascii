# diagram-ascii

Converts [Mermaid](https://mermaid.js.org) flowchart, sequence, and class diagrams into ASCII/Unicode character art. Two binaries: `diagram-ascii` (CLI) and `diagram-ascii-mcp` (MCP server over stdio).

## Contents

- [Examples](#examples)
- [Downloads](#downloads)
- [Usage](#usage)
- [MCP server](#mcp-server)
- [Supported syntax](#supported-syntax)
- [Architecture](#architecture)
- [Development](#development)
- [Known limitations](#known-limitations)

## Downloads

Download the archive for your platform from [GitHub Releases](https://github.com/benjaminjacobberg/diagram-ascii/releases).
Archives include both `diagram-ascii` and `diagram-ascii-mcp`.

| Platform | Archive |
| --- | --- |
| macOS (Apple silicon) | `diagram-ascii-macos-arm64.tar.gz` |
| macOS (Intel) | `diagram-ascii-macos-x86_64.tar.gz` |
| Linux (x86-64) | `diagram-ascii-linux-x86_64.tar.gz` |
| Windows (x86-64) | `diagram-ascii-windows-x86_64.zip` |

## Examples

```sh
$ diagram-ascii diagram.mmd   # its own architecture, drawn with itself
```

```text


  ┌────────────┐   ┌──────────────┐
  │   Source   │   │  MCP client  │
  │.mmd / stdin│   │render_diagram│
  └────────────┘   └──────────────┘
         │              ┌──┘
         ▼              ▼
   ┌──────────┐   ┌──────────┐
   │crates/cli│   │crates/mcp│
   │clap args │   │MCP server│
   └──────────┘   └──────────┘
         └┐             │
          ▼             ▼
         ┌───────────────┐
         │crates/pipeline│
         │ render_string │
         └───────────────┘
                 └────┐ &str
            ┌─────────┼────── crates/mermaid/ ────────────────┐
            │         ▼                                       │
            │┌────────────────┐                               │
            ││     lib.rs     │                               │
            ││Mermaid frontend│                               │
            │└────────────────┘                               │
            │         └─────┐                                 │
            │               ▼                                 │
            │          ┌─────────┐                            │
            │          │lexer.rs │                            │
            │          │tokenizer│                            │
            │          └─────────┘                            │
            │           └──┐    └──────────────────┐          │
            │              ▼                       ▼          │
            │     ┌─────────────────┐   ┌────────────────────┐│
            │     │     flow.rs     │   │  seq.rs, class.rs  ││
            │     │flowchart grammar│   │seq + class scanners││
            │     └─────────────────┘   └────────────────────┘│
            └──────────────┬───────────────────────┬──────────┘
                        ┌──┘         ┌─────────────┘
                        ▼            ▼
                       ┌──────────────┐
                       │crates/diagram│
                       │ Diagram (IR) │
                       └──────────────┘
                  ┌─────┘ Diagram    └─┐
          ┌───────┼─── crates/layout/ ─┼─────────┐
          │       ▼                    ▼         │
          │┌─────────────┐   ┌──────────────────┐│
          ││   flow.rs   │   │      seq.rs      ││
          ││Sugiyama-lite│   │row / column model││
          │└─────────────┘   └──────────────────┘│
          └───────┬────────────────────┬─────────┘
                  │                    │
            ┌─────┘ Layout─ Layout ────┘
       ┌──── crates/render/ ─────┐
       │    ▼           ▼        │
       │┌───────┐   ┌──────┐     │
       ││flow.rs│   │seq.rs│     │
       │└───────┘   └──────┘     │
       │  ┌─┘           │        │
       │  ▼             ▼        │
       │ ┌───────────────┐       │
       │ │  charset.rs   │       │
       │ │Unicode / ASCII│       │
       │ └───────────────┘       │
       │         └───┐           │
       │             ▼           │
       │  ┌─────────────────────┐│
       │  │      canvas.rs      ││
       │  │char grid + junctions││
       │  └─────────────────────┘│
       └─────────────┬───────────┘
                    ┌┘ String
                    ▼
           ┌────────────────┐
           │stdout / -o FILE│
           │or MCP response │
           └────────────────┘
```

```sh
$ diagram-ascii sequence.mmd   # the pipeline, drawn with itself
```

```text


          ┌────────┐         ┌────┐              ┌─────────┐     ┌────────┐  ┌───────┐  ┌───────┐
          │terminal│         │cli/│              │pipeline/│     │mermaid/│  │layout/│  │render/│
          └────────┘         └────┘              └─────────┘     └────────┘  └───────┘  └───────┘
               │                │                     │               │          │          │
               1. FILE or stdin │                     │               │          │          │
               ├───────────────▶█                     │               │          │          │
               │                █                     │               │          │          │
               │                █2. render_string(src)│               │          │          │
               │                █────────────────────▶█               │          │          │
               │                █                     █               │          │          │
               │                █                     █ 3. parse(src) │          │          │
               │                █                     █──────────────▶█          │          │
               │                █                     █               █          │          │
               │                █                     █    ┌────────────────────┐│          │
               │                █                     █    │detect, lex, grammar││          │
               │                █                     █    └────────────────────┘│          │
               │                █                     █               █          │          │
               │                █                     █4. Diagram (IR)█          │          │
               │                █                     █◀┄┄┄┄┄┄┄┄┄┄┄┄┄┄█          │          │
               │                █                     █               │          │          │
               │                █                     █    5. build(Diagram)     │          │
               │                █                     █───────────────┼─────────▶█          │
               │                █                     █               │          █          │
               │                █                     █        6. Layout         █          │
               │                █                     █◀┄┄┄┄┄┄┄┄┄┄┄┄┄┄┼┄┄┄┄┄┄┄┄┄┄█          │
               │                █                     █               │          │          │
               │                █                     █          7. paint(Layout)│          │
               │                █                     █───────────────┼──────────┼─────────▶█
               │                █                     █               │          │          █
               │                █                     █              8. String   │          █
               │                █                     █◀┄┄┄┄┄┄┄┄┄┄┄┄┄┄┼┄┄┄┄┄┄┄┄┄┄┼┄┄┄┄┄┄┄┄┄┄█
               │                █                     █               │          │          │
               │                █      9. String      █               │          │          │
               │                █◀┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄█               │          │          │
               │                █                     │               │          │          │
             ┌─┼─ alt: -o FILE ───┐                   │               │          │          │
             │ 10. write output █ │                   │               │          │          │
             │ │◀───────────────█ │                   │               │          │          │
             │ │                █ │                   │               │          │          │
             ├─┼──── stdout ──────┤                   │               │          │          │
             │ 11. print output █ │                   │               │          │          │
             │ │◀───────────────█ │                   │               │          │          │
             │ │                █ │                   │               │          │          │
             └─┼──────────────────┘                   │               │          │          │
               │  12. exit 0    █                     │               │          │          │
               │◀┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄█                     │               │          │          │
               │                │                     │               │          │          │
               │                │                     │               │          │          │
               │                │                     │               │          │          │
```

```sh
$ diagram-ascii class.mmd   # class diagrams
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

## MCP server

`diagram-ascii-mcp` speaks the [Model Context Protocol](https://modelcontextprotocol.io) over stdio. Register it:

```sh
claude mcp add diagram-ascii -- cargo run -q -p diagram-ascii-mcp   # serve the working tree, from this repo
# or install once, works anywhere:
#   cargo install --path crates/mcp
#   claude mcp add diagram-ascii -- diagram-ascii-mcp
```

One tool, `render_diagram`: mermaid `source` plus optional `ascii`, `wrap`,
`lenient`, `direction`, `format`, `line_prefix`. Warnings return as extra
content blocks; malformed source is a tool error naming the 1-based
line/column, so the caller can fix and retry. `"format": "markdown"` wraps the
snippet in a fenced block; `line_prefix` prefixes every line, fences included.
This renders an indented Rust doc comment:

```json
{
  "source": "flowchart TD\nA --> B",
  "format": "markdown",
  "line_prefix": "    /// "
}
```

Diagnostics go to stderr; stdout carries only protocol traffic.

## Supported syntax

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
- Members: visibility (`+` `-` `#` `~`), classifiers (`*` abstract, `$` static),
  fields and methods in separate compartments; `--`/`..` insert solid/dotted
  dividers
- Relations: `<|--`, `--|>`, `*--`, `--*`, `o--`, `--o`, `-->`, `--`, `..>`,
  `..|>`, `<|..`, `<..`, `..`, with `: label` and quoted cardinalities.
  Inheritance/realization run parent → child so parents rank above
- `namespace` blocks (nested; class names resolve globally), `note for X "..."`
  and `note "..."`
- Parsed and ignored: `classDef`, `cssClass`, `style`, `linkStyle`, `click`,
  `callback`, `classList`, `%%` comments, `%%{...}%%` directives

Not supported yet: styling is ignored, `direction` inside namespaces warns,
exotic syntax fails with a line/column error (try `--lenient`).

## Development

```sh
cargo build --release                             # both binaries
cargo run -p diagram-ascii-cli -- diagram.mmd     # build + run in one step
cargo test --workspace                            # unit + golden + corpus + CLI + MCP tests
UPDATE_GOLDEN=1 cargo test -p pipeline --test golden   # regenerate golden fixtures
cargo clippy --workspace --all-targets            # lint
```

Golden fixtures in `crates/pipeline/tests/golden/` are the visual contract;
regenerate deliberately and review the diff.

### Publishing a release

Push a version tag such as `v0.1.0` on the commit you want to release.

```sh
git tag -a v0.1.0 -m 'Release v0.1.0'
git push origin v0.1.0
```

GitHub Actions tests and builds the tagged code on each platform, then publishes
the archives and generated release notes. Tags such as `v0.1.0-rc.1` publish as
prereleases.

## Architecture

One crate per bounded context. The dependency DAG
`mermaid → diagram ← layout → render`, fed by `pipeline` and wrapped by
`cli`/`mcp`, is compiler-enforced: a frontend can never reach into layout or
render. Pipeline: `parse → IR → layout → render`; new formats are new frontend
crates over the shared IR.

- `crates/diagram/`: the kernel. Frontend-agnostic IR, `ParseError`/`Warnings`,
  the `Frontend` contract
- `crates/mermaid/`: the Mermaid frontend (tokenizer, flowchart grammar,
  sequence and class line scanners)
- `crates/layout/`: Sugiyama-lite flowchart layout (ranking, barycenter
  ordering, orthogonal edge routing) and the sequence row/column model
- `crates/render/`: char-grid canvas; corners, tees and crossings emerge from
  side-mask unions. Unicode and ASCII charsets
- `crates/pipeline/`: the composition root. Format detection, the frontend
  registry, `render_string`; golden and corpus fixtures in `tests/`
- `crates/cli/`: the `diagram-ascii` binary, a thin clap wrapper
- `crates/mcp/`: the `diagram-ascii-mcp` binary, an MCP server over stdio
  exposing one `render_diagram` tool

## Known limitations

- Edge labels beside straight vertical edges reserve their own channel row;
  very long labels may still overlap neighbouring nodes.
- Subgraphs whose members interleave with unrelated nodes omit their border
  (with a warning) rather than draw a wrong box.
- Wide characters in terminals vary; all measurements use
  [unicode-width](https://crates.io/crates/unicode-width) display width.
