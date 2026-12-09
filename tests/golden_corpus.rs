//! Corpus smoke tests: real-world-style diagrams must parse and render
//! (exit 0, non-empty output) without pinning their exact art.

use diagram_ascii::{render_string, Options};

fn smoke(name: &str) {
    let src = std::fs::read_to_string(format!("tests/corpus/{name}.mmd")).unwrap();
    let mut warnings = diagram_ascii::error::Warnings::default();
    let out = render_string(&src, &Options { lenient: true, ..Default::default() }, &mut warnings)
        .unwrap_or_else(|e| panic!("{name} failed to parse: {e}"));
    assert!(!out.trim().is_empty(), "{name} rendered empty output");
}

#[test]
fn corpus_microservices() {
    smoke("microservices");
}

#[test]
fn corpus_sequence_order() {
    smoke("sequence_order");
}

#[test]
fn corpus_pipeline() {
    smoke("pipeline");
}

#[test]
fn corpus_class_system() {
    smoke("class_system");
}
