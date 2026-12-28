//! MCP server over standard input and output, with which AI agents search and
//! export assets on their own. Started with `--mcp`.
//!
//! Since 2026-07-28 every request says which version it speaks. Clients before
//! that open with `initialize`; both kinds get the same tools.

mod tools;

use crate::batch::Progress;
use crate::folders::Folders;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tools::Tools;

const CURRENT: &str = "2026-07-28";
const LEGACY: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";

const INSTRUCTIONS: &str = "Reads models, textures, animations and sounds from the user's own Pokémon game dumps and exports them as GLB, PNG and WAV. \
Typical order: list_games, search_assets (names are mostly German, internal names are in `path`), preview_assets to look at candidates, export_assets. \
Older games also have their data: search_data and read_data for values, trainers, encounters, maps, texts and scripts, export_data for JSON files. \
Do not write own code to read the game files, these tools already do that.";

type Running = Mutex<HashMap<String, Arc<AtomicBool>>>;

fn server() -> Value {
    json!({"name": "pkm-rom-viewer", "title": "Pkm ROM Viewer", "version": env!("CARGO_PKG_VERSION")})
}

/// What a tool returns: content blocks and whether it failed
pub(crate) struct Output {
    content: Vec<Value>,
    data: Option<Value>,
}

impl Output {
    fn data(v: Value) -> Self {
        Self { content: vec![json!({"type": "text", "text": v.to_string()})], data: Some(v) }
    }
}

/// Answers requests until the input ends. `folders` replaces the folder from
/// the settings.
pub fn run(input: impl BufRead, output: impl Write + Send, folders: Option<Folders>) {
    let output = Mutex::new(output);
    let running = Running::default();
    let send = |v: &Value| {
        let mut o = output.lock().unwrap_or_else(|e| e.into_inner());
        // Nobody is listening any more; the input ends as well then.
        let _ = writeln!(o, "{v}").and_then(|()| o.flush());
    };
    std::thread::scope(|s| {
        let (tx, rx) = channel::<(Value, Arc<AtomicBool>)>();
        let (send, running) = (&send, &running);
        // Tools may take minutes, cancelling and pings must get through.
        s.spawn(move || {
            let mut tools = Tools::new(folders);
            for (request, cancel) in rx {
                let reply = call(&mut tools, &request, &cancel, send);
                running.lock().unwrap().remove(&request["id"].to_string());
                if !cancel.load(Relaxed) {
                    send(&reply);
                }
            }
        });
        for line in input.lines() {
            let Ok(line) = line else { break };
            if line.trim().is_empty() {
                continue;
            }
            let Ok(request) = serde_json::from_str::<Value>(&line) else {
                send(&error(&Value::Null, -32700, "Parse error"));
                continue;
            };
            let method = request["method"].as_str().unwrap_or_default();
            let Some(id) = request.get("id").filter(|i| !i.is_null()) else {
                if method == "notifications/cancelled"
                    && let Some(c) = running.lock().unwrap().get(&request["params"]["requestId"].to_string())
                {
                    c.store(true, Relaxed);
                }
                continue;
            };
            if method == "tools/call" && unsupported(&request).is_none() {
                let cancel = Arc::new(AtomicBool::new(false));
                running.lock().unwrap().insert(id.to_string(), cancel.clone());
                let _ = tx.send((request, cancel));
            } else {
                send(&answer(&request));
            }
        }
        // The client is gone, so nobody needs the results.
        running.lock().unwrap().values().for_each(|c| c.store(true, Relaxed));
        drop(tx);
    });
}

fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// Fields of newer versions are ignored by older clients.
fn success(id: &Value, mut result: Value) -> Value {
    result["resultType"] = "complete".into();
    result["_meta"] = json!({"io.modelcontextprotocol/serverInfo": server()});
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

/// The answer to a request for a version that does not exist here
fn unsupported(request: &Value) -> Option<Value> {
    let version = request["params"]["_meta"][VERSION_KEY].as_str()?;
    if version == CURRENT || LEGACY.contains(&version) {
        return None;
    }
    let mut e = error(&request["id"], -32022, "Unsupported protocol version");
    e["error"]["data"] = json!({"supported": [CURRENT], "requested": version});
    Some(e)
}

/// Everything that needs no game
fn answer(request: &Value) -> Value {
    let id = &request["id"];
    if let Some(e) = unsupported(request) {
        return e;
    }
    match request["method"].as_str().unwrap_or_default() {
        "initialize" => {
            let wanted = request["params"]["protocolVersion"].as_str().unwrap_or_default();
            let version = if LEGACY.contains(&wanted) { wanted } else { LEGACY[0] };
            let result = json!({"protocolVersion": version, "capabilities": {"tools": {}}, "serverInfo": server(), "instructions": INSTRUCTIONS});
            json!({"jsonrpc": "2.0", "id": id, "result": result})
        }
        "server/discover" => success(id, json!({
            "supportedVersions": [CURRENT], "capabilities": {"tools": {}}, "instructions": INSTRUCTIONS,
            "ttlMs": 3_600_000, "cacheScope": "public",
        })),
        "ping" => success(id, json!({})),
        "tools/list" => success(id, json!({"tools": tools::list(), "ttlMs": 3_600_000, "cacheScope": "public"})),
        _ => error(id, -32601, "Method not found"),
    }
}

/// Runs a tool and reports its progress if the client asked for that.
fn call(tools: &mut Tools, request: &Value, cancel: &AtomicBool, send: &(dyn Fn(&Value) + Sync)) -> Value {
    let (id, params) = (&request["id"], &request["params"]);
    let name = params["name"].as_str().unwrap_or_default();
    if !tools::list().as_array().is_some_and(|l| l.iter().any(|t| t["name"] == name)) {
        return error(id, -32602, &format!("Unknown tool: {name}"));
    }
    let token = params["_meta"].get("progressToken").cloned();
    let progress = Progress::default();
    let finished = AtomicBool::new(false);
    let result = std::thread::scope(|s| {
        let watch = s.spawn(|| {
            let mut last = 0;
            while !finished.load(Relaxed) {
                std::thread::park_timeout(Duration::from_millis(200));
                if cancel.load(Relaxed) {
                    progress.cancel.store(true, Relaxed);
                }
                let done = progress.done.load(Relaxed);
                if let Some(t) = token.as_ref().filter(|_| done > last && !finished.load(Relaxed)) {
                    last = done;
                    let p = json!({"progressToken": t, "progress": done, "message": format!("{} files", progress.files.load(Relaxed))});
                    send(&json!({"jsonrpc": "2.0", "method": "notifications/progress", "params": p}));
                }
            }
        });
        // Damaged files must not end the server.
        let r = catch_unwind(AssertUnwindSafe(|| tools.call(name, &params["arguments"], &progress)));
        finished.store(true, Relaxed);
        watch.thread().unpark();
        r.unwrap_or_else(|_| Err(anyhow::anyhow!("The file is damaged or not supported.")))
    });
    success(id, match result {
        Ok(Output { content, data }) => {
            let mut r = json!({"content": content, "isError": false});
            if let Some(d) = data {
                r["structuredContent"] = d;
            }
            r
        }
        Err(e) => json!({"content": [{"type": "text", "text": format!("{e:#}")}], "isError": true}),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn talk(lines: &[Value]) -> Vec<Value> {
        let input = lines.iter().map(|l| l.to_string()).collect::<Vec<_>>().join("\n");
        let mut out = Vec::new();
        run(input.as_bytes(), &mut out, None);
        String::from_utf8(out).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    #[test]
    fn old_clients_shake_hands() {
        let init = |v: &str| json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": v}});
        let r = talk(&[init("2025-06-18"), init("1999-01-01"), json!({"jsonrpc": "2.0", "method": "notifications/initialized"})]);
        assert_eq!(r.len(), 2);
        assert_eq!((&r[0]["result"]["protocolVersion"], &r[1]["result"]["protocolVersion"]), (&json!("2025-06-18"), &json!("2025-11-25")));
        assert_eq!(r[0]["result"]["serverInfo"]["name"], "pkm-rom-viewer");
    }

    #[test]
    fn new_clients_name_their_version_each_time() {
        let ask = |method: &str, v: &str| json!({"jsonrpc": "2.0", "id": "a", "method": method, "params": {"_meta": {VERSION_KEY: v}}});
        let r = talk(&[ask("server/discover", CURRENT), ask("tools/list", CURRENT), ask("tools/call", "2099-01-01"), ask("nonsense", CURRENT)]);
        assert_eq!(r[0]["result"]["supportedVersions"], json!([CURRENT]));
        let tools = r[1]["result"]["tools"].as_array().unwrap();
        assert!(tools.iter().all(|t| t["inputSchema"]["type"] == "object" && t["description"].is_string()));
        assert_eq!((&r[2]["error"]["code"], &r[2]["error"]["data"]["requested"]), (&json!(-32022), &json!("2099-01-01")));
        assert_eq!(r[3]["error"]["code"], -32601);
    }

    #[test]
    fn broken_input_is_reported() {
        let mut out = Vec::new();
        run(&b"{broken\n\n"[..], &mut out, None);
        assert_eq!(serde_json::from_slice::<Value>(&out).unwrap()["error"]["code"], -32700);
    }

    #[test]
    fn unknown_tools_and_games_fail_differently() {
        let request = |name: &str, args: Value| json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": name, "arguments": args}});
        let run = |r: Value| call(&mut Tools::default(), &r, &AtomicBool::new(false), &|_| {});
        assert_eq!(run(request("nope", json!({})))["error"]["code"], -32602);
        let r = run(request("search_assets", json!({"game": "C:/missing/game.nds"})));
        assert_eq!(r["result"]["isError"], true);
    }
}
