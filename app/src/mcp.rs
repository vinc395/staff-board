//! The AI assistant's side: the Model Context Protocol, spoken with the old handshake and without
//! one (2026-07-28), and the relay every computer runs.
//!
//! An AI app starts `staff-board mcp` on its own computer. That program holds nothing: it passes
//! each message to where the records are ([`Relay`]) with the key of the person who connected it,
//! and the main copy answers (web::ai). So it is the same on the main copy and on every other
//! computer. The tools themselves are in web::assistant.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

use crate::office::{self, Place};
use crate::tls::{self, Trouble};
use crate::web::assistant;

/// Versions that start with a handshake, newest first.
const WITH_HANDSHAKE: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
/// Versions where every request says its own.
const WITHOUT: &[&str] = &["2026-07-28"];

const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";
const ABILITIES_KEY: &str = "io.modelcontextprotocol/clientCapabilities";
const SERVER_KEY: &str = "io.modelcontextprotocol/serverInfo";

pub const VERSION_HEADER: &str = "mcp-protocol-version";
pub const METHOD_HEADER: &str = "mcp-method";
pub const NAME_HEADER: &str = "mcp-name";

/// How long an AI app may keep what doesn't change (the list of tools).
const KEEP_MS: u64 = 5 * 60 * 1000;

pub const PARSE: i64 = -32700;
pub const NO_METHOD: i64 = -32601;
pub const BAD_PARAMS: i64 = -32602;
pub const HEADERS: i64 = -32020;
const VERSION: i64 = -32022;

/// An answer: the HTTP status and the message, when one is due.
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub status: u16,
    pub body: Option<Value>,
}

impl Reply {
    const NONE: Reply = Reply { status: 202, body: None };
}

/// Whether a request is of the kind that says its version itself.
pub fn says_version(msg: &Value) -> Option<&str> {
    msg.get("params")?.get("_meta")?.get(VERSION_KEY)?.as_str()
}

pub fn error(msg: &Value, status: u16, code: i64, message: &str, data: Option<Value>) -> Reply {
    // (A notification gets no answer, not even that it was wrong.)
    let Some(id) = msg.get("id").filter(|i| !i.is_null()) else { return Reply::NONE };
    let mut e = json!({"code": code, "message": message});
    if let Some(d) = data {
        e["data"] = d;
    }
    // The newer version says it with the HTTP status too; older apps expect 200.
    let status = if says_version(msg).is_some() { status } else { 200 };
    Reply { status, body: Some(json!({"jsonrpc": "2.0", "id": id, "error": e})) }
}

pub fn unreadable(e: &serde_json::Error) -> Value {
    json!({"jsonrpc": "2.0", "id": null, "error": {"code": PARSE, "message": format!("This isn't a JSON message: {e}")}})
}

fn server_info() -> Value {
    json!({"name": "staff-board", "title": crate::APP_NAME, "version": env!("CARGO_PKG_VERSION")})
}

fn finished(msg: &Value, mut result: Value) -> Reply {
    let Some(id) = msg.get("id").filter(|i| !i.is_null()) else { return Reply::NONE };
    if says_version(msg).is_some() {
        result["resultType"] = json!("complete");
        result["_meta"] = json!({SERVER_KEY: server_info()});
    }
    Reply { status: 200, body: Some(json!({"jsonrpc": "2.0", "id": id, "result": result})) }
}

/// What a tool found, or in words why it didn't.
pub fn told(msg: &Value, result: Result<Value, String>) -> Reply {
    finished(
        msg,
        match result {
            // (Once, as text: every assistant reads that, and a large board isn't sent twice.)
            Ok(v) => json!({"content": [{"type": "text", "text": v.to_string()}], "isError": false}),
            Err(why) => json!({"content": [{"type": "text", "text": why}], "isError": true}),
        },
    )
}

pub enum Asked {
    /// Answered: it needs nobody's records.
    Answered(Reply),
    /// A tool, by name, with what it was given.
    Tool(String, Value),
}

/// Read one message, and answer what is the same for everyone: which versions, which tools.
pub fn look(msg: &Value) -> Asked {
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
    if method.is_empty() || msg.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        // An answer to something never asked, or no message at all.
        let nothing = msg.get("result").is_some() || msg.get("error").is_some();
        return Asked::Answered(if nothing { Reply::NONE } else { error(msg, 400, -32600, "This isn't a JSON-RPC request.", None) });
    }
    let own_version = says_version(msg).map(str::to_string);
    if let Some(v) = &own_version {
        if !WITHOUT.contains(&v.as_str()) {
            return Asked::Answered(error(msg, 400, VERSION, "Unsupported protocol version", Some(json!({"supported": WITHOUT, "requested": v}))));
        }
        if !params["_meta"].get(ABILITIES_KEY).is_some_and(Value::is_object) {
            return Asked::Answered(error(msg, 400, BAD_PARAMS, &format!("_meta needs {ABILITIES_KEY}."), None));
        }
    }
    let keep = |mut v: Value| {
        if own_version.is_some() {
            v["ttlMs"] = json!(KEEP_MS);
            v["cacheScope"] = json!("private");
        }
        v
    };
    Asked::Answered(match method {
        m if m.starts_with("notifications/") => Reply::NONE,
        "server/discover" if own_version.is_none() => error(msg, 400, BAD_PARAMS, &format!("_meta needs {VERSION_KEY}."), None),
        "server/discover" => finished(msg, keep(json!({"supportedVersions": WITHOUT, "capabilities": {"tools": {}}, "instructions": assistant::INSTRUCTIONS}))),
        "initialize" if own_version.is_none() => {
            let wanted = params.get("protocolVersion").and_then(Value::as_str).unwrap_or("");
            let version = WITH_HANDSHAKE.iter().find(|v| **v == wanted).unwrap_or(&WITH_HANDSHAKE[0]);
            finished(msg, json!({"protocolVersion": version, "capabilities": {"tools": {"listChanged": false}}, "serverInfo": server_info(), "instructions": assistant::INSTRUCTIONS}))
        }
        "ping" if own_version.is_none() => finished(msg, json!({})),
        "tools/list" => finished(msg, keep(json!({"tools": assistant::tools()}))),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("").to_string();
            if !assistant::known(&name) {
                return Asked::Answered(error(msg, 400, BAD_PARAMS, &format!("There is no tool “{name}”."), None));
            }
            return Asked::Tool(name, params.get("arguments").cloned().filter(Value::is_object).unwrap_or_else(|| json!({})));
        }
        other => error(msg, 404, NO_METHOD, &format!("Staff Board doesn't know “{other}”."), None),
    })
}

// ----- the relay ---------------------------------------------------------------------------------------

/// How long the main copy may take.
const WAIT: Duration = Duration::from_secs(60);

const NOT_CONNECTED: &str =
    "This computer's AI assistant isn't connected to Staff Board yet, or its connection has ended. Open Staff Board on this computer, choose Settings, then AI assistant, and press Connect this computer.";

/// `staff-board mcp`: messages from the AI app, passed on to where the records are.
pub struct Relay {
    dir: PathBuf,
    demo: bool,
    /// What was last written to the AI app's log, so the same isn't written for every message.
    logged: Mutex<String>,
}

impl Relay {
    pub fn new(dir: PathBuf, demo: bool) -> Self {
        Self { dir, demo, logged: Mutex::default() }
    }

    fn log(&self, line: &str) {
        let mut last = self.logged.lock().unwrap_or_else(|e| e.into_inner());
        if *last != line {
            if !line.is_empty() {
                // (AI apps keep what a server writes here in its log.)
                eprintln!("{line}");
            }
            *last = line.to_string();
        }
    }

    /// Until the AI app closes its end.
    pub async fn run<R: AsyncRead + Unpin, W: AsyncWrite + Unpin + Send + 'static>(self, input: R, output: W) -> anyhow::Result<()> {
        let me = Arc::new(self);
        let output = Arc::new(tokio::sync::Mutex::new(output));
        let mut lines = BufReader::new(input).lines();
        let mut under_way = tokio::task::JoinSet::new();
        while let Some(line) = lines.next_line().await? {
            if line.trim().is_empty() {
                continue;
            }
            while under_way.try_join_next().is_some() {}
            let (me, output) = (me.clone(), output.clone());
            under_way.spawn(async move {
                let Some(answer) = me.pass(&line).await else { return };
                // One message a line, and each whole.
                let mut text = serde_json::to_vec(&answer).unwrap_or_default();
                text.push(b'\n');
                let mut out = output.lock().await;
                let _ = out.write_all(&text).await;
                let _ = out.flush().await;
            });
        }
        // What was asked last is still answered.
        let _ = tokio::time::timeout(Duration::from_secs(10), async { while under_way.join_next().await.is_some() {} }).await;
        Ok(())
    }

    /// One line from the AI app: its answer, when one is due.
    pub async fn pass(&self, line: &str) -> Option<Value> {
        let msg: Value = match serde_json::from_str(line) {
            Ok(m) => m,
            Err(e) => return Some(unreadable(&e)),
        };
        // (One version let apps send several at once.)
        if let Value::Array(all) = msg {
            let mut answers = Vec::new();
            for m in all {
                answers.extend(self.one(m).await);
            }
            return (!answers.is_empty()).then_some(Value::Array(answers));
        }
        self.one(msg).await
    }

    async fn one(&self, msg: Value) -> Option<Value> {
        match self.send(&msg).await {
            Ok(answer) => {
                self.log("");
                answer
            }
            // What is the same for everyone is answered all the same, so the AI app starts also when
            // the server is off, and says so when a tool is used.
            Err(why) => {
                self.log(&why);
                match look(&msg) {
                    Asked::Answered(r) => r.body,
                    Asked::Tool(..) => told(&msg, Err(why)).body,
                }
            }
        }
    }

    async fn send(&self, msg: &Value) -> Result<Option<Value>, String> {
        // Looked up each time: this computer may be connected while the AI app runs.
        let place = office::place(&self.dir, self.demo);
        let key = office::key(&self.dir, &place).ok_or(NOT_CONNECTED)?;
        let bearer = format!("Bearer {key}");
        let agent = format!("StaffBoard/{} ({})", env!("CARGO_PKG_VERSION"), tls::computer_name());
        let mut headers = vec![("authorization", bearer.as_str()), ("content-type", "application/json"), ("accept", "application/json, text/event-stream"), ("user-agent", &agent)];
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let name = msg.get("params").and_then(|p| p.get("name")).and_then(Value::as_str).filter(|_| method == "tools/call");
        let name = name.map(header_text);
        if let Some(v) = says_version(msg) {
            headers.push((VERSION_HEADER, v));
            headers.push((METHOD_HEADER, method));
            if let Some(n) = &name {
                headers.push((NAME_HEADER, n));
            }
        }
        let body = serde_json::to_vec(msg).map_err(|e| e.to_string())?;
        let asked = match &place {
            Place::Here(port) => tls::ask_here(*port, "POST", "/mcp", &headers, body, WAIT).await,
            Place::Main(office) => office.ask("POST", "/mcp", &headers, body, WAIT).await,
        };
        let answer = asked.map_err(|e| match (&e, &place) {
            (Trouble::TooSlow, _) => "Staff Board took too long to answer. Try again.".to_string(),
            (_, Place::Here(_)) => "Staff Board isn't running on this computer. Open it, then try again.".into(),
            (_, Place::Main(o)) => format!("The office's main copy at {} doesn't answer ({e}). Check that the server is on and that this computer is on the office network.", o.host),
        })?;
        let said = serde_json::from_slice::<Value>(&answer.body).ok();
        match (answer.status, said) {
            (202 | 204, _) => Ok(None),
            // An answer in the protocol, also when it is an error.
            (_, Some(v)) if v.get("jsonrpc").is_some() => Ok(Some(v)),
            (_, Some(v)) if v.is_array() => Ok(Some(v)),
            (401, _) => Err(NOT_CONNECTED.into()),
            (_, Some(v)) if v["error"].is_string() => Err(v["error"].as_str().unwrap_or_default().to_string()),
            (404 | 405, _) => Err("The main copy doesn't know the AI assistant: it is an older version. Update Staff Board on the server.".into()),
            (other, _) => Err(format!("The main copy answered in a way this computer doesn't understand ({other}). Is it the same version?")),
        }
    }
}

/// A name as a header may carry it.
fn header_text(name: &str) -> String {
    use base64::Engine;
    if !name.is_empty() && name.bytes().all(|b| b.is_ascii_graphic()) { name.to_string() } else { format!("=?base64?{}?=", base64::engine::general_purpose::STANDARD.encode(name)) }
}

/// Whether the headers of a request that says its own version agree with it, as the protocol asks.
pub fn headers_agree(headers: &axum::http::HeaderMap, msg: &Value) -> Result<(), String> {
    let Some(version) = says_version(msg) else { return Ok(()) };
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let name = msg.get("params").and_then(|p| p.get("name")).and_then(Value::as_str).filter(|_| method == "tools/call");
    for (header, wanted) in [(VERSION_HEADER, Some(version.to_string())), (METHOD_HEADER, Some(method.to_string())), (NAME_HEADER, name.map(header_text))] {
        let Some(wanted) = wanted else { continue };
        let given = headers.get(header).and_then(|v| v.to_str().ok()).map(str::trim);
        if given != Some(wanted.as_str()) {
            return Err(format!("The header {header} doesn't agree with the request."));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answered(msg: Value) -> Reply {
        match look(&msg) {
            Asked::Answered(r) => r,
            Asked::Tool(name, _) => panic!("{name} needs the records"),
        }
    }

    #[test]
    fn older_apps_start_with_a_handshake() {
        for v in WITH_HANDSHAKE {
            let r = answered(json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": v, "capabilities": {}, "clientInfo": {"name": "x", "version": "1"}}}));
            let b = r.body.unwrap();
            assert_eq!((r.status, b["result"]["protocolVersion"].as_str()), (200, Some(*v)));
            assert!(b["result"]["capabilities"]["tools"].is_object() && b["result"].get("resultType").is_none());
        }
        let r = answered(json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "1999-01-01"}}));
        assert_eq!(r.body.unwrap()["result"]["protocolVersion"], WITH_HANDSHAKE[0], "one it knows instead");
        assert_eq!(answered(json!({"jsonrpc": "2.0", "method": "notifications/initialized"})), Reply::NONE);
        assert_eq!(answered(json!({"jsonrpc": "2.0", "id": "a", "method": "ping"})).body.unwrap(), json!({"jsonrpc": "2.0", "id": "a", "result": {}}));
        let list = answered(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})).body.unwrap();
        assert!(list["result"]["tools"].as_array().unwrap().len() > 10 && list["result"].get("ttlMs").is_none());
        let r = answered(json!({"jsonrpc": "2.0", "id": 3, "method": "resources/list"}));
        assert_eq!((r.status, r.body.unwrap()["error"]["code"].as_i64()), (200, Some(NO_METHOD)));
    }

    fn modern(method: &str, mut params: Value) -> Value {
        params["_meta"] = json!({VERSION_KEY: "2026-07-28", ABILITIES_KEY: {}});
        json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params})
    }

    #[test]
    fn newer_apps_need_no_handshake() {
        let d = answered(modern("server/discover", json!({}))).body.unwrap();
        let r = &d["result"];
        assert_eq!((r["resultType"].as_str(), &r["supportedVersions"]), (Some("complete"), &json!(["2026-07-28"])));
        assert!(r["ttlMs"].is_u64() && r["cacheScope"] == "private" && r["_meta"][SERVER_KEY]["name"] == "staff-board");
        let list = answered(modern("tools/list", json!({}))).body.unwrap();
        assert!(list["result"]["ttlMs"].is_u64() && list["result"]["resultType"] == "complete");

        // Another version: which ones there are, with the code of the specification.
        let mut msg = modern("tools/list", json!({}));
        msg["params"]["_meta"][VERSION_KEY] = json!("2030-01-01");
        let r = answered(msg);
        let b = r.body.unwrap();
        assert_eq!((r.status, b["error"]["code"].as_i64(), &b["error"]["data"]), (400, Some(-32022), &json!({"supported": ["2026-07-28"], "requested": "2030-01-01"})));
        let mut msg = modern("tools/list", json!({}));
        msg["params"]["_meta"].as_object_mut().unwrap().remove(ABILITIES_KEY);
        assert_eq!(answered(msg).body.unwrap()["error"]["code"], BAD_PARAMS);
        // What the version left out.
        for gone in ["ping", "initialize", "logging/setLevel"] {
            let r = answered(modern(gone, json!({})));
            assert_eq!((r.status, r.body.unwrap()["error"]["code"].as_i64()), (404, Some(NO_METHOD)), "{gone}");
        }
        let r = answered(modern("tools/call", json!({"name": "delete_board"})));
        assert_eq!(r.body.unwrap()["error"]["code"], BAD_PARAMS, "there is no such tool");
    }

    #[test]
    fn headers_are_compared_with_the_request() {
        let msg = modern("tools/call", json!({"name": "search_cards", "arguments": {"words": "x"}}));
        let mut h = axum::http::HeaderMap::new();
        assert!(headers_agree(&h, &msg).is_err());
        for (k, v) in [(VERSION_HEADER, "2026-07-28"), (METHOD_HEADER, "tools/call"), (NAME_HEADER, "search_cards")] {
            h.insert(k, v.parse().unwrap());
        }
        assert_eq!(headers_agree(&h, &msg), Ok(()));
        h.insert(NAME_HEADER, "my_work".parse().unwrap());
        assert!(headers_agree(&h, &msg).is_err());
        assert_eq!(headers_agree(&Default::default(), &json!({"jsonrpc": "2.0", "id": 1, "method": "ping"})), Ok(()), "older apps send none");
    }

    #[test]
    fn what_a_tool_says_is_marked_as_words_or_as_a_failure() {
        let old = told(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call"}), Ok(json!({"a": 1}))).body.unwrap();
        assert_eq!((old["result"]["content"][0]["text"].as_str(), old["result"]["isError"].as_bool()), (Some("{\"a\":1}"), Some(false)));
        let new = told(&modern("tools/call", json!({"name": "search_cards"})), Err("Not here.".into())).body.unwrap();
        assert_eq!((new["result"]["isError"].as_bool(), new["result"]["resultType"].as_str(), new["result"]["content"][0]["text"].as_str()), (Some(true), Some("complete"), Some("Not here.")));
    }

    #[tokio::test]
    async fn without_the_main_copy_the_relay_still_starts_and_says_why() {
        let dir = std::env::temp_dir().join("staff-board-tests").join(crate::random_name());
        let relay = Relay::new(dir, false);
        let (mut to, from) = tokio::io::duplex(1 << 16);
        let (out, mut back) = tokio::io::duplex(1 << 20);
        let lines = [
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}}),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "my_work"}}),
        ];
        for l in lines {
            to.write_all(format!("{l}\n").as_bytes()).await.unwrap();
        }
        to.write_all(b"not json\n").await.unwrap();
        drop(to);
        relay.run(from, out).await.unwrap();
        let mut text = String::new();
        tokio::io::AsyncReadExt::read_to_string(&mut back, &mut text).await.unwrap();
        let all: Vec<Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(all.len(), 3, "{text}");
        let by = |id: Value| all.iter().find(|v| v["id"] == id).unwrap();
        assert_eq!(by(json!(1))["result"]["protocolVersion"], "2025-06-18");
        assert!(by(json!(2))["result"]["isError"].as_bool().unwrap());
        assert!(by(json!(2))["result"]["content"][0]["text"].as_str().unwrap().contains("Connect this computer"));
        assert_eq!(by(Value::Null)["error"]["code"], PARSE);
    }
}
