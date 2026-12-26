//! Сквозные проверки поверх настоящего HTTP и WebSocket; нет только нативных окон.

use std::{
    net::{TcpListener, TcpStream},
    path::Path,
    process::{Command, Stdio},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use agent_surface::{
    server,
    store::Store,
    windows::{Headless, Surface},
};
use serde_json::{json, Value};
use tungstenite::{stream::MaybeTlsStream, Message, WebSocket};

struct Server {
    port: u16,
    home: tempfile::TempDir,
    _runtime: tokio::runtime::Runtime,
}

fn start() -> Server {
    let home = tempfile::tempdir().unwrap();
    let (port, runtime) = start_in(home.path());
    Server { port, home, _runtime: runtime }
}

fn start_in(home: &Path) -> (u16, tokio::runtime::Runtime) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let store = Arc::new(Store::load(home.to_owned()).unwrap());
    let surface = Arc::new(Surface::new(store, Arc::new(Headless), port));
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.spawn(server::serve(listener, surface));
    (port, runtime)
}

struct Reply {
    status: u16,
    content_type: String,
    body: String,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_else(|e| panic!("{e}: {}", self.body))
    }
}

impl Server {
    fn post(&self, headers: &[(&str, &str)], body: &Value) -> Reply {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .proxy(None)
            .timeout_global(Some(Duration::from_secs(20)))
            .build()
            .into();
        let mut request = agent.post(format!("http://127.0.0.1:{}/mcp", self.port));
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let mut response = request.send_json(body).unwrap();
        Reply {
            status: response.status().as_u16(),
            content_type: response.headers().get("content-type").map_or("", |v| v.to_str().unwrap()).into(),
            body: response.body_mut().read_to_string().unwrap(),
        }
    }

    fn rpc(&self, method: &str, params: Value) -> Value {
        let headers = [("accept", "application/json"), ("mcp-protocol-version", "2025-06-18")];
        self.post(&headers, &json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})).json()
    }

    fn tool(&self, name: &str, mut arguments: Value) -> Value {
        if matches!(name, "open_window" | "ask_window") && arguments["agent"].is_null() {
            arguments["agent"] = json!({"name": "Тест", "project": "mcp_flow"});
        }
        let reply = self.rpc("tools/call", json!({"name": name, "arguments": arguments}));
        assert_eq!(reply["result"]["isError"], false, "{name}: {reply}");
        reply["result"]["structuredContent"].clone()
    }

    fn tool_error(&self, name: &str, arguments: Value) -> String {
        let reply = self.rpc("tools/call", json!({"name": name, "arguments": arguments}));
        assert_eq!(reply["result"]["isError"], true, "{name}: {reply}");
        reply["result"]["content"][0]["text"].as_str().unwrap().to_owned()
    }

    /// Ждёт окно, которое открыл другой поток, и возвращает его id.
    fn wait_for_window(&self, title: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            let list = self.tool("list_windows", json!({}));
            if let Some(w) = list["windows"].as_array().unwrap().iter().find(|w| w["title"] == title) {
                return w["windowId"].as_str().unwrap().to_owned();
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("окно {title:?} не появилось");
    }
}

/// Клиент окна: говорит по тому же протоколу, что и фронтенд.
struct Ui {
    socket: WebSocket<MaybeTlsStream<TcpStream>>,
    seq: u64,
}

impl Ui {
    fn connect(server: &Server, window: &str, client: &str) -> (Self, Value) {
        let url = format!("ws://127.0.0.1:{}/ws?window={window}&client={client}", server.port);
        let (socket, _) = tungstenite::connect(url).unwrap();
        if let MaybeTlsStream::Plain(stream) = socket.get_ref() {
            stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        }
        let mut ui = Ui { socket, seq: 0 };
        let snapshot = ui.next("snapshot");
        (ui, snapshot)
    }

    fn send(&mut self, message: Value) {
        self.socket.send(Message::text(message.to_string())).unwrap();
    }

    fn patch(&mut self, patch: Value) {
        self.seq += 1;
        self.send(json!({"type": "patch", "seq": self.seq, "patch": patch}));
    }

    fn next(&mut self, kind: &str) -> Value {
        loop {
            if let Message::Text(text) = self.socket.read().unwrap() {
                let message: Value = serde_json::from_str(&text).unwrap();
                if message["type"] == kind {
                    return message;
                }
            }
        }
    }
}

fn mood_spec() -> Value {
    json!({"kind": "schema", "root": [
        {"type": "rating", "bind": "mood", "label": "Настроение"},
        {"type": "textarea", "bind": "note"},
    ]})
}

#[test]
fn full_window_lifecycle() {
    let server = start();

    let opened = server.tool("open_window", json!({
        "id": "day", "title": "День", "spec": mood_spec(), "state": {"mood": 0, "plan": {"a": "todo"}},
    }));
    assert_eq!(opened["windowId"], "day");
    assert!(opened["watchCommand"].as_str().unwrap().ends_with(" watch day"));

    let (mut ui, snapshot) = Ui::connect(&server, "day", "ui-1");
    assert_eq!(snapshot["window"]["state"], json!({"mood": 0, "plan": {"a": "todo"}}));
    assert_eq!(snapshot["window"]["spec"]["root"]["type"], "stack");

    // Агент -> окно: глубокое слияние приходит живым событием.
    server.tool("update_window", json!({
        "windowId": "day", "title": "День 2", "statePatch": {"plan": {"b": "wip"}},
    }));
    let update = ui.next("update");
    assert_eq!(update["patch"], json!({"plan": {"b": "wip"}}));
    assert_eq!(update["title"], "День 2");
    assert!(update.get("origin").is_none());

    // Окно -> агент: эхо подтверждает, что патч применён.
    ui.patch(json!({"mood": 4, "plan": {"a": "done"}}));
    let echo = ui.next("update");
    assert_eq!(echo["origin"], json!({"client": "ui-1", "seq": 1}));

    let read = server.tool("read_window", json!({"windowId": "day"}));
    assert_eq!(read["status"], "open");
    assert_eq!(read["state"], json!({"mood": 4, "plan": {"a": "done", "b": "wip"}}));
    // Собственная правка агента (/plan/b) в diff не попадает.
    assert_eq!(read["diffSinceLastRead"], json!([
        {"path": "/mood", "op": "replace", "from": 0, "to": 4},
        {"path": "/plan/a", "op": "replace", "from": "todo", "to": "done"},
    ]));
    assert_eq!(server.tool("read_window", json!({"windowId": "day"}))["diffSinceLastRead"], json!([]));

    // Диалог: вызов инструмента блокируется до отправки.
    let asked = thread::scope(|scope| {
        let ask = scope.spawn(|| {
            server.tool("ask_window", json!({"title": "Вопрос", "spec": mood_spec(), "state": {"note": ""}}))
        });
        let id = server.wait_for_window("Вопрос");
        let (mut dialog, _) = Ui::connect(&server, &id, "ui-2");
        dialog.patch(json!({"note": "готово"}));
        dialog.send(json!({"type": "submit", "payload": {"action": "submit"}}));
        dialog.next("submitted");
        (id, ask.join().unwrap())
    });
    let (dialog_id, answer) = asked;
    assert_eq!(answer, json!({
        "status": "submitted", "windowId": dialog_id, "state": {"note": "готово"}, "payload": {"action": "submit"},
    }));

    let closed = server.tool("close_window", json!({"windowId": "day"}));
    assert_eq!(closed["status"], "closed");
    ui.next("closed");
    server.tool("close_window", json!({"windowId": "day", "remove": true}));
    assert!(server.tool_error("read_window", json!({"windowId": "day"})).contains("не найдено"));
    assert!(!server.home.path().join("windows/day.json").exists());
}

#[test]
fn ask_reports_cancel_and_timeout() {
    let server = start();
    let cancelled = thread::scope(|scope| {
        let ask = scope.spawn(|| server.tool("ask_window", json!({"title": "Отмена", "spec": mood_spec()})));
        let id = server.wait_for_window("Отмена");
        Ui::connect(&server, &id, "ui").0.send(json!({"type": "close"}));
        ask.join().unwrap()
    });
    assert_eq!(cancelled["status"], "cancelled");

    let late = server.tool("ask_window", json!({"title": "Поздно", "spec": mood_spec(), "timeout_sec": 1}));
    assert_eq!(late["status"], "timeout");
    // Окно осталось, поздний ответ не теряется.
    let id = late["windowId"].as_str().unwrap();
    let (mut ui, _) = Ui::connect(&server, id, "ui");
    ui.patch(json!({"mood": 5}));
    ui.send(json!({"type": "submit", "payload": "late"}));
    ui.next("submitted");
    let read = server.tool("read_window", json!({"windowId": id}));
    assert_eq!((&read["status"], &read["lastSubmittedPayload"]), (&json!("submitted"), &json!("late")));
}

#[test]
fn cli_watch_prints_the_submission() {
    let server = start();
    server.tool("open_window", json!({"id": "board", "title": "Доска", "spec": mood_spec(), "state": {"mood": 1}}));
    let watch = Command::new(env!("CARGO_BIN_EXE_agent-surface"))
        .args(["watch", "board", "--timeout", "20"])
        .env("AGENT_SURFACE_PORT", server.port.to_string())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();

    let (mut ui, _) = Ui::connect(&server, "board", "ui");
    ui.patch(json!({"mood": 3}));
    ui.send(json!({"type": "submit", "payload": {"action": "ship", "value": 7}}));

    let output = watch.wait_with_output().unwrap();
    assert!(output.status.success());
    assert_eq!(serde_json::from_slice::<Value>(&output.stdout).unwrap(), json!({
        "windowId": "board", "status": "submitted", "state": {"mood": 3},
        "diff": [{"path": "/mood", "op": "replace", "from": 1, "to": 3}],
        "payload": {"action": "ship", "value": 7},
    }));
}

#[test]
fn windows_survive_a_restart() {
    let home = tempfile::tempdir().unwrap();
    let (port, runtime) = start_in(home.path());
    let first = Server { port, home, _runtime: runtime };
    first.tool("open_window", json!({"id": "keep", "title": "Память", "spec": mood_spec(), "state": {}}));
    let (mut ui, _) = Ui::connect(&first, "keep", "ui");
    ui.patch(json!({"note": "ещё здесь"}));
    ui.next("update");
    // Фоновая запись идёт раз в 300 мс.
    thread::sleep(Duration::from_millis(900));

    let (port, runtime) = start_in(first.home.path());
    let second = Server { port, home: tempfile::tempdir().unwrap(), _runtime: runtime };
    let read = second.tool("read_window", json!({"windowId": "keep"}));
    assert_eq!(read["state"], json!({"note": "ещё здесь"}));
    assert_eq!(read["diffSinceLastRead"][0]["op"], "add");
}

#[test]
fn legacy_protocol_handshake_and_streaming() {
    let server = start();
    let init = server.rpc("initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}}));
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    let notified = server.post(&[], &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    assert_eq!((notified.status, notified.body.as_str()), (202, ""));

    let tools = server.rpc("tools/list", json!({}));
    let names: Vec<_> = tools["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["ask_window", "open_window", "update_window", "read_window", "list_windows", "close_window"]);
    assert_eq!(server.rpc("nope", json!({}))["error"]["code"], -32601);

    let stream = server.post(
        &[("accept", "application/json, text/event-stream")],
        &json!({"jsonrpc": "2.0", "id": "s1", "method": "tools/call", "params": {
            "name": "ask_window",
            "arguments": {"agent": {"name": "Тест", "project": "mcp_flow"}, "title": "Поток", "spec": mood_spec(), "timeout_sec": 1},
            "_meta": {"progressToken": "p1"},
        }}),
    );
    assert!(stream.content_type.starts_with("text/event-stream"));
    let events: Vec<Value> = stream
        .body
        .lines()
        .filter_map(|l| l.strip_prefix("data: "))
        .map(|d| serde_json::from_str(d).unwrap())
        .collect();
    assert_eq!(events[0]["params"]["progressToken"], "p1");
    let last = events.last().unwrap();
    assert_eq!((&last["id"], &last["result"]["structuredContent"]["status"]), (&json!("s1"), &json!("timeout")));
}

#[test]
fn modern_stateless_protocol() {
    let server = start();
    let call = |headers: &[(&str, &str)], method: &str, version: &str, mut params: Value| {
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": version,
            "io.modelcontextprotocol/clientCapabilities": {},
        });
        server.post(headers, &json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}))
    };
    let v = ("mcp-protocol-version", "2026-07-28");

    let discover = call(&[v, ("mcp-method", "server/discover")], "server/discover", "2026-07-28", json!({})).json();
    assert_eq!(discover["result"]["resultType"], "complete");
    assert_eq!(discover["result"]["supportedVersions"][0], "2026-07-28");

    let list = call(
        &[v, ("mcp-method", "tools/call"), ("mcp-name", "list_windows")],
        "tools/call", "2026-07-28", json!({"name": "list_windows"}),
    );
    assert_eq!(list.json()["result"]["structuredContent"], json!({"windows": []}));

    let mismatch = call(&[v, ("mcp-method", "tools/list")], "tools/call", "2026-07-28", json!({"name": "list_windows"}));
    assert_eq!((mismatch.status, &mismatch.json()["error"]["code"]), (400, &json!(-32020)));

    let unknown = call(&[("mcp-protocol-version", "1900-01-01")], "tools/list", "1900-01-01", json!({}));
    assert_eq!((unknown.status, &unknown.json()["error"]["code"]), (400, &json!(-32022)));

    let missing = call(&[v, ("mcp-method", "nope")], "nope", "2026-07-28", json!({}));
    assert_eq!((missing.status, &missing.json()["error"]["code"]), (404, &json!(-32601)));
}

#[test]
fn foreign_pages_are_rejected() {
    let server = start();
    let ping = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"});
    for headers in [[("origin", "https://evil.example")], [("origin", "null")], [("host", "evil.example:4390")]] {
        assert_eq!(server.post(&headers, &ping).status, 403, "{headers:?}");
    }
    assert_eq!(server.post(&[("origin", "tauri://localhost")], &ping).status, 200);
}

#[test]
fn bad_specs_are_explained_to_the_agent() {
    let server = start();
    let message = server.tool_error("open_window", json!({
        "agent": {"name": "Тест", "project": "mcp_flow"},
        "title": "x", "spec": {"kind": "schema", "root": [{"type": "slider"}]},
    }));
    assert!(message.contains("spec.root.children[0] (slider)"), "{message}");
    assert_eq!(server.tool("list_windows", json!({})), json!({"windows": []}));
}

#[test]
fn canvas_image_reaches_the_agent_as_a_file() {
    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
    let server = start();
    server.tool("open_window", json!({
        "id": "sketch", "title": "Холст", "spec": {"kind": "schema", "root": {"type": "canvas", "bind": "a/b c"}},
    }));
    let (mut ui, _) = Ui::connect(&server, "sketch", "ui");
    assert!(server.tool("read_window", json!({"windowId": "sketch"})).get("images").is_none());

    ui.send(json!({"type": "image", "bind": "a/b c", "png": "bm90IGEgcG5n"}));
    assert!(ui.next("error")["message"].as_str().unwrap().contains("PNG"));
    ui.send(json!({"type": "image", "bind": "a/b c", "png": PNG}));
    ui.send(json!({"type": "submit", "payload": null}));
    ui.next("submitted");

    let read = server.tool("read_window", json!({"windowId": "sketch"}));
    let path = Path::new(read["images"]["a/b c"].as_str().unwrap()).to_owned();
    assert_eq!(path, server.home.path().join("windows/sketch.a_b_c.png"));
    assert!(std::fs::read(&path).unwrap().starts_with(b"\x89PNG"));

    server.tool("close_window", json!({"windowId": "sketch", "remove": true}));
    assert!(!path.exists());
}

#[test]
fn window_shows_whose_it_is_and_whether_the_agent_listens() {
    let server = start();
    let nameless = json!({"name": "open_window", "arguments": {"title": "T", "spec": mood_spec()}});
    let reply = server.rpc("tools/call", nameless);
    assert!(reply["result"]["content"][0]["text"].as_str().unwrap().contains("представьтесь"), "{reply}");

    let agent = json!({"name": "Claude Code", "project": "shop", "task": "корзина"});
    server.tool("open_window", json!({"id": "w", "title": "T", "spec": mood_spec(), "agent": agent}));
    let (mut ui, snapshot) = Ui::connect(&server, "w", "ui");
    assert_eq!(snapshot["window"]["agent"], agent);
    assert_eq!(snapshot["presence"], json!({"listening": false, "delivered": false}));

    let watch = || {
        Command::new(env!("CARGO_BIN_EXE_agent-surface"))
            .args(["watch", "w"])
            .env("AGENT_SURFACE_PORT", server.port.to_string())
            .stdout(Stdio::null())
            .spawn()
            .unwrap()
    };
    // Агента прервали на середине ожидания: окно должно узнать об этом само.
    let mut killed = watch();
    assert_eq!(ui.next("presence")["listening"], true);
    let listed = server.tool("list_windows", json!({}))["windows"][0].clone();
    assert_eq!((&listed["agent"], &listed["listening"]), (&agent, &json!(true)));
    killed.kill().unwrap();
    killed.wait().unwrap();
    assert_eq!(ui.next("presence")["listening"], false);

    let mut watch = watch();
    assert_eq!(ui.next("presence")["listening"], true);
    let stranger = json!({"id": "w", "title": "T", "agent": {"name": "Codex", "project": "blog"}});
    assert!(server.tool_error("open_window", stranger).contains("Claude Code, shop"));
    ui.send(json!({"type": "submit", "payload": 1}));
    while ui.next("presence")["delivered"] != true {}
    assert!(watch.wait().unwrap().success());
}

#[test]
fn window_knows_whether_an_agent_is_listening() {
    let server = start();
    server.tool("open_window", json!({"id": "w", "title": "T", "spec": mood_spec()}));
    let (mut ui, _) = Ui::connect(&server, "w", "ui");
    ui.send(json!({"type": "submit", "payload": 1}));
    assert_eq!(ui.next("submitted")["listening"], false);
    server.tool("read_window", json!({"windowId": "w"}));

    // Ждём в потоке этого же процесса: время запуска CLI непредсказуемо.
    thread::scope(|scope| {
        let ask = scope.spawn(|| server.tool("ask_window", json!({"title": "Слушаю", "spec": mood_spec()})));
        let id = server.wait_for_window("Слушаю");
        let (mut dialog, _) = Ui::connect(&server, &id, "ui");
        thread::sleep(Duration::from_millis(300));
        dialog.send(json!({"type": "submit", "payload": 2}));
        assert_eq!(dialog.next("submitted")["listening"], true);
        ask.join().unwrap();
    });
}
