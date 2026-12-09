//! MCP integration tests: drive the server binary over stdio with
//! newline-delimited JSON-RPC, the way an MCP client does.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{Value, json};

/// A live server session: JSON-RPC request in, response out.
struct Session {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

impl Session {
    /// Spawn the server and complete the MCP handshake.
    fn start() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_diagram-ascii-mcp"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn mcp server");
        let stdin = child.stdin.take().expect("server stdin");
        let stdout = BufReader::new(child.stdout.take().expect("server stdout"));
        let mut session = Session { child, stdin, stdout, next_id: 1 };
        let init = session.request(
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "mcp-test", "version": "0.0.0"},
            }),
        );
        assert_eq!(
            init["result"]["serverInfo"]["name"],
            "diagram-ascii",
            "initialize handshake: {init}"
        );
        session.notify("notifications/initialized");
        session
    }

    fn send(&mut self, value: &Value) {
        writeln!(self.stdin, "{value}").expect("write to server stdin");
    }

    /// Send a notification: no id, no response expected.
    fn notify(&mut self, method: &str) {
        self.send(&json!({"jsonrpc": "2.0", "method": method}));
    }

    /// Send a request and read its response (matched by id).
    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        loop {
            let mut line = String::new();
            let n = self.stdout.read_line(&mut line).expect("read server stdout");
            assert!(n > 0, "server closed stdout before responding to id {id}");
            let msg: Value = serde_json::from_str(&line).expect("server sent a JSON line");
            if msg.get("id").and_then(Value::as_u64) == Some(id) {
                return msg;
            }
        }
    }

    /// Call the render_diagram tool.
    fn render(&mut self, arguments: Value) -> Value {
        self.request("tools/call", json!({"name": "render_diagram", "arguments": arguments}))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

const FLOW: &str = "flowchart TD\nA --> B\n";

// The handshake must advertise the diagram-ascii identity and the one tool.
#[test]
fn initialize_and_tools_list() {
    let mut s = Session::start();
    let resp = s.request("tools/list", json!({}));
    let tools = resp["result"]["tools"].as_array().expect("tools array");
    assert_eq!(tools.len(), 1, "exactly one tool: {tools:?}");
    assert_eq!(tools[0]["name"], "render_diagram");
    assert_eq!(
        tools[0]["inputSchema"]["required"],
        json!(["source"]),
        "source is the only required argument"
    );
}

// A successful render comes back as character art in the first content block.
#[test]
fn tool_call_renders_a_flowchart() {
    let mut s = Session::start();
    let resp = s.render(json!({"source": FLOW}));
    assert_eq!(resp["result"]["isError"], json!(false), "{resp}");
    let text = resp["result"]["content"][0]["text"].as_str().expect("text block");
    assert!(text.contains('A') && text.contains('B'), "{text}");
}

#[test]
fn markdown_and_line_prefix_produce_a_paste_ready_doc_comment() {
    let mut s = Session::start();
    let raw = s.render(json!({"source": FLOW}));
    let art = raw["result"]["content"][0]["text"]
        .as_str()
        .expect("raw art");
    let response = s.render(json!({
        "source": FLOW,
        "format": "markdown",
        "line_prefix": "    /// "
    }));
    let expected = format!("```text\n{}\n```", art.strip_suffix('\n').unwrap_or(art))
        .lines()
        .map(|line| format!("    /// {line}"))
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(response["result"]["isError"], json!(false), "{response}");
    assert_eq!(response["result"]["content"][0]["text"], json!(expected));
}

// `ascii: true` must reach the renderer and switch charsets.
#[test]
fn ascii_option_switches_charset() {
    let mut s = Session::start();
    let resp = s.render(json!({"source": FLOW, "ascii": true}));
    let text = resp["result"]["content"][0]["text"].as_str().expect("text block");
    assert!(text.contains("+-+"), "{text}");
}

// Malformed source is a tool-level error carrying the 1-based position, so a
// model caller can fix the diagram and retry.
#[test]
fn parse_error_reports_line_and_column() {
    let mut s = Session::start();
    let resp = s.render(json!({"source": "flowchart TD\nA -->\n"}));
    assert_eq!(resp["result"]["isError"], json!(true), "{resp}");
    let text = resp["result"]["content"][0]["text"].as_str().expect("text block");
    assert!(text.contains("line 2"), "{text}");
}
