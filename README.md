# diagram-ascii

Render Mermaid flowcharts, sequence diagrams, and class diagrams as ASCII or Unicode with the `diagram-ascii` CLI or the `diagram-ascii-mcp` server.

## MCP server

### Hosted server

The public endpoint uses Streamable HTTP and requires no API key.

```sh
claude mcp add --transport http diagram-ascii https://diagram-ascii-mcp.benjaminjacobberg.com/mcp
claude mcp get diagram-ascii
```

### Local stdio

```sh
claude mcp add diagram-ascii -- cargo run -q -p diagram-ascii-mcp   # serve the working tree, from this repo
# or install once, works anywhere:
#   cargo install --path crates/mcp
#   claude mcp add diagram-ascii -- diagram-ascii-mcp
```

### The `render_diagram` tool

`render_diagram` takes Mermaid `source` and optional `ascii`, `wrap`, `lenient`, `direction`, `format`, and `line_prefix` arguments.

- Warnings appear as extra content blocks, and parse errors report a 1-based line and column.
- Set `format` to `markdown` for a fenced block and `line_prefix` to prefix every line, including the fences.

These arguments produce an indented Rust doc comment.

```json
{
  "source": "flowchart TD\nA --> B",
  "format": "markdown",
  "line_prefix": "    /// "
}
```

In stdio mode, diagnostics go to stderr and protocol traffic goes to stdout.

### Self-hosted Streamable HTTP

Start the server in one terminal and register it in Claude Code from another.

```sh
cargo run -q -p diagram-ascii-mcp -- --http
claude mcp add --transport http diagram-ascii http://127.0.0.1:8080/mcp
```

- The binary listens on `127.0.0.1:8080` by default, and the Docker image listens on all interfaces on port 8080.
- Set `MCP_BIND` for the listen address and `MCP_ALLOWED_HOSTS` for comma-separated public hostnames.
- Check server health with `GET /health`.

Run `flyctl deploy --remote-only --ha=false` to redeploy using [fly.toml](fly.toml).

## Development

```sh
cargo build --release                             # both binaries
cargo run -p diagram-ascii-cli -- diagram.mmd     # build + run in one step
cargo test --workspace                            # unit + golden + corpus + CLI + MCP tests
UPDATE_GOLDEN=1 cargo test -p pipeline --test golden   # regenerate golden fixtures
cargo clippy --workspace --all-targets            # lint
```

Review changes to the golden fixtures in `crates/pipeline/tests/golden/` after regenerating them.

### Publishing a release

Push a version tag such as `v0.1.0` on the commit you want to release.

```sh
git tag -a v0.1.0 -m 'Release v0.1.0'
git push origin v0.1.0
```

- GitHub Actions tests and builds the tag on each platform and publishes the archives with generated release notes.
- Tags such as `v0.1.0-rc.1` publish as prereleases.

## Contents

- [MCP server](#mcp-server)
- [Development](#development)
- [Downloads](#downloads)
- [Examples](#examples)
- [Usage](#usage)
- [Supported syntax](#supported-syntax)
- [Architecture](#architecture)
- [Known limitations](#known-limitations)

## Downloads

Each platform archive includes both `diagram-ascii` and `diagram-ascii-mcp`. [GitHub Releases](https://github.com/benjaminjacobberg/diagram-ascii/releases)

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

- Exit codes are `0` for success, `1` for parse errors, and `2` for usage errors, I/O errors, or unknown formats.
- Warnings go to stderr, and diagram output goes to stdout by default.

```console
$ cat diagram.mmd | diagram-ascii --ascii        # dumb-terminal safe
$ diagram-ascii -d LR diagram.mmd                # force left-to-right
$ diagram-ascii -w 30 big-diagram.mmd -o out.txt # wrap long labels
```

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

## Architecture

- The pipeline parses input into a shared IR, computes layout, and renders character art.
- Frontend crates implement input formats against the shared IR, and workspace dependencies keep layout and rendering outside those crates.

- `crates/diagram/` defines the shared IR, `ParseError`, `Warnings`, and the `Frontend` contract.
- `crates/mermaid/` tokenizes Mermaid source and parses flowchart, sequence, and class diagrams.
- `crates/layout/` uses ranking, barycenter ordering, and orthogonal routing for flowcharts and a row and column model for sequence diagrams.
- `crates/render/` draws layouts on a character grid with ASCII or Unicode characters, merging line segments at junctions.
- `crates/pipeline/` detects formats, registers frontends, and exposes `render_string`, with golden and corpus fixtures in its tests.
- `crates/cli/` provides the `diagram-ascii` binary through clap.
- `crates/mcp/` exposes `render_diagram` over stdio and Streamable HTTP.

## Known limitations

- Very long labels on straight vertical edges may overlap neighbouring nodes despite having a dedicated channel row.
- Subgraphs whose members interleave with unrelated nodes omit their border
  (with a warning) rather than draw a wrong box.
- Wide characters in terminals vary; all measurements use
  [unicode-width](https://crates.io/crates/unicode-width) display width.
