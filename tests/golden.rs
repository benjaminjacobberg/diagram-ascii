//! Golden tests: rendered output is compared against checked-in fixtures in
//! `tests/golden/`. Regenerate with `UPDATE_GOLDEN=1 cargo test --test golden`.

use diagram_ascii::{render_string, Options};

fn check(name: &str, src: &str, opts: Options) {
    let mut warnings = diagram_ascii::error::Warnings::default();
    let out = render_string(src, &opts, &mut warnings).expect("fixture must parse");
    let path = format!("tests/golden/{name}.txt");
    if std::env::var("UPDATE_GOLDEN").is_ok() {
        std::fs::write(&path, &out).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path).unwrap_or_default();
    assert_eq!(out, expected, "golden mismatch for {name} (UPDATE_GOLDEN=1 refreshes)");
}

fn plain(_src: &str) -> Options {
    Options::default()
}

fn ascii(_src: &str) -> Options {
    Options { ascii: true, ..Default::default() }
}

const FLOW_BASIC: &str = "flowchart TD\nA --> B --> C\nA --> D\n";
const FLOW_LR: &str = "flowchart LR\nA --> B --> C\nB --> D\n";
const FLOW_SHAPES: &str = "flowchart TD\nA[rect] --> B(round)\nB --> C{decision}\nC -->|yes| D[(db)]\nC -->|no| E[/para/]\nF{{hex}} --> A\nG((circle)) --> F\nI[[subroutine]]\nJ[\\back\\]\nE --> I\nJ --> D\n";
const FLOW_EDGE_STYLES: &str = "flowchart TD\nA -.-> B\nB ==> C\nC --x D\nD --o E\nE <--> F\nA ~~~ G\nG --- H\n";
const FLOW_EDGE_LABELS: &str = "flowchart TD\nA -- yes --> B\nC -->|no| D\nE == maybe ==> F\nG -. perhaps .-> H\nI -->|multi word label| J\n";
const FLOW_CHAIN_AMP: &str = "flowchart TD\nA --> B & C\nA & D --> E\nA --> B --> C --> D\n";
const FLOW_SUBGRAPH: &str = "flowchart TD\nA --> B\nA --> C\nsubgraph inner [Inner Title]\nB\nC\nend\nD --> inner\nsubgraph outer\nD\nend\n";
const FLOW_CYCLE: &str = "flowchart TD\nA --> B\nB --> C\nC --> A\n";
const FLOW_QUOTED: &str = "flowchart TD\nA[\"hello (world) --> ok\"] --> B[\"line1<br>line2\"]\nB --> C{选择?}\nC -->|是| D[結果]\n";
const FLOW_IGNORED: &str = "flowchart TD\nclassDef cls fill:#f9f\nstyle A fill:red\nclick A \"http://example.com\"\nA --> B\nlinkStyle 0 stroke:red\n%% a comment\n%%{init: {'theme': 'dark'}}%%\nB --> C\n";
const SEQ_BASIC: &str = "sequenceDiagram\nparticipant Alice\nparticipant Bob\nAlice->>Bob: Hello\nBob-->>Alice: Hi\nA->B: open\nC-->D: dotted open\n";
const SEQ_NOTES_ACTS: &str = "sequenceDiagram\nAlice->>+John: Hello John?\nNote right of John: thinking\nJohn-->>-Alice: Great!\nJohn->>John: self check\nNote over Alice,John: done\n";
const SEQ_FRAMES: &str = "sequenceDiagram\nautonumber\nA->>B: ping\nloop every minute\nA->>B: ping\nalt ok\nB-->>A: pong\nelse bad\nB-->>A: error\nend\nend\nopt extra\nB->>A: thanks\nend\n";
// Nothing extends right of the last lifeline except its header box; the
// canvas must grow to fit it (regression: the box used to be clipped).
const SEQ_RIGHT_EDGE: &str = "sequenceDiagram\nparticipant A\nparticipant B\nparticipant C\nA->>B: x\nB->>C: y\n";
const ASCII_BASIC: &str = FLOW_BASIC;
const CLASS_BASIC: &str = "classDiagram\nAnimal <|-- Dog\nAnimal <|-- Fish\nDog *-- Bone\nFish o-- Water\nDog --> Bone : chews\nAnimal ..> Food\nclass Animal {\n<<interface>>\n+String name\n+eat(Food food) bool\n}\nclass Dog[\"Good Dog\"] {\n-bone_count: int\n}\n";
const CLASS_MEMBERS: &str = "classDiagram\nclass Square~Shape~ {\nint id\nList~int~ position\nsetPoints(List~int~ points)\ngetPoints() List~int~\n--\n-private helper()$\n}\nSquare : -List~string~ messages$\nSquare : +setMessages(List~string~ messages)*\nclass Duck[\"Duck label\"] <<interface>>\n";
const CLASS_REL_STYLES: &str = "classDiagram\nA <|-- B\nB --|> C\nD *-- E\nE --* F\nG o-- H\nH --o I\nJ --> K\nK -- L\nM ..> N\nN ..|> O\nO <|.. P\nQ <.. R\nS .. T\nU \"1\" --> \"0..*\" V : label\n";
const CLASS_NAMESPACE: &str = "classDiagram\nnamespace Platform {\nnamespace Auth {\nclass UserService {\n+login()\n}\n}\nclass Gateway {\n+route()\n}\n}\nGateway --> UserService : delegates\nnote for Gateway \"Entry point\"\nnote \"Standalone note\"\n";
const CLASS_LR: &str = "classDiagram\ndirection LR\nA <|-- B\nB *-- C\n";

#[test]
fn golden_flow_basic() {
    check("flow_basic", FLOW_BASIC, plain(FLOW_BASIC));
}

#[test]
fn golden_flow_lr() {
    check("flow_lr", FLOW_LR, plain(FLOW_LR));
}

#[test]
fn golden_flow_shapes() {
    check("flow_shapes", FLOW_SHAPES, plain(FLOW_SHAPES));
}

#[test]
fn golden_flow_edge_styles() {
    check("flow_edge_styles", FLOW_EDGE_STYLES, plain(FLOW_EDGE_STYLES));
}

#[test]
fn golden_flow_edge_labels() {
    check("flow_edge_labels", FLOW_EDGE_LABELS, plain(FLOW_EDGE_LABELS));
}

#[test]
fn golden_flow_chain_amp() {
    check("flow_chain_amp", FLOW_CHAIN_AMP, plain(FLOW_CHAIN_AMP));
}

#[test]
fn golden_flow_subgraph() {
    check("flow_subgraph", FLOW_SUBGRAPH, plain(FLOW_SUBGRAPH));
}

#[test]
fn golden_flow_cycle() {
    check("flow_cycle", FLOW_CYCLE, plain(FLOW_CYCLE));
}

#[test]
fn golden_flow_quoted() {
    check("flow_quoted", FLOW_QUOTED, plain(FLOW_QUOTED));
}

#[test]
fn golden_flow_ignored() {
    check("flow_ignored", FLOW_IGNORED, plain(FLOW_IGNORED));
}

#[test]
fn golden_seq_basic() {
    check("seq_basic", SEQ_BASIC, plain(SEQ_BASIC));
}

#[test]
fn golden_seq_notes_acts() {
    check("seq_notes_acts", SEQ_NOTES_ACTS, plain(SEQ_NOTES_ACTS));
}

#[test]
fn golden_seq_frames() {
    check("seq_frames", SEQ_FRAMES, plain(SEQ_FRAMES));
}

#[test]
fn golden_seq_right_edge() {
    check("seq_right_edge", SEQ_RIGHT_EDGE, plain(SEQ_RIGHT_EDGE));
}

#[test]
fn golden_ascii_basic() {
    check("ascii_basic", ASCII_BASIC, ascii(ASCII_BASIC));
}

#[test]
fn golden_class_basic() {
    check("class_basic", CLASS_BASIC, plain(CLASS_BASIC));
}

#[test]
fn golden_class_members() {
    check("class_members", CLASS_MEMBERS, plain(CLASS_MEMBERS));
}

#[test]
fn golden_class_rel_styles() {
    check("class_rel_styles", CLASS_REL_STYLES, plain(CLASS_REL_STYLES));
}

#[test]
fn golden_class_namespace() {
    check("class_namespace", CLASS_NAMESPACE, plain(CLASS_NAMESPACE));
}

#[test]
fn golden_class_lr() {
    check("class_lr", CLASS_LR, plain(CLASS_LR));
}
