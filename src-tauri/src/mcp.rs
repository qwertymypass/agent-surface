//! Streamable HTTP MCP.
//!
//! Сервер понимает обе эпохи протокола: с рукопожатием `initialize` (до 2025-11-25)
//! и stateless с метаданными в каждом запросе (2026-07-28). Сессий нет ни там, ни там.

use std::{convert::Infallible, time::Duration};

use axum::{
    body::Bytes,
    extract::State,
    http::{header, HeaderMap, StatusCode},
    response::{
        sse::{Event as SseEvent, KeepAlive, Sse},
        IntoResponse, Response,
    },
    Json,
};
use futures_util::{future::join_all, stream};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Value};
use tokio::sync::mpsc;

use crate::{
    server::{header_str, App},
    spec,
    store::{Agent, Mode, OpenRequest, Size},
};

const MODERN: &[&str] = &["2026-07-28"];
const LEGACY: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const META_SERVER: &str = "io.modelcontextprotocol/serverInfo";

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const HEADER_MISMATCH: i64 = -32020;
const UNSUPPORTED_VERSION: i64 = -32022;

const DEFAULT_ASK_TIMEOUT: u64 = 600;
/// Длина каждой части подписи агента в заголовке окна.
const MAX_LABEL: usize = 60;
const KEEP_ALIVE: Duration = Duration::from_secs(10);

const INSTRUCTIONS: &str = "Agent Surface opens native interactive windows on the user's Mac. \
Use ask_window for one quick answer (it blocks until the user submits). \
Use open_window for a long-lived board, plan or dashboard: run the returned watchCommand in the background, \
it exits and prints JSON when the user submits; then update_window and run it again. \
The user may talk to several agents at once and sees in every window whose it is and whether that agent is listening. \
read_window returns the current state and what the user changed since your last look.";

struct RpcError {
    http: StatusCode,
    code: i64,
    message: String,
    data: Option<Value>,
}

impl RpcError {
    fn new(http: StatusCode, code: i64, message: impl Into<String>) -> Self {
        Self { http, code, message: message.into(), data: None }
    }

    fn body(&self, id: Value) -> Value {
        let mut error = json!({"code": self.code, "message": self.message});
        if let Some(data) = &self.data {
            error["data"] = data.clone();
        }
        json!({"jsonrpc": "2.0", "id": id, "error": error})
    }

    fn respond(&self, id: Value) -> Response {
        (self.http, Json(self.body(id))).into_response()
    }
}

/// GET из ревизий до 2025-11-25: поток серверных уведомлений. Своих уведомлений у нас
/// нет, поэтому держим соединение открытым для клиентов, которые его ожидают.
pub async fn stream(headers: HeaderMap) -> Response {
    if !accepts_sse(&headers) {
        return (StatusCode::METHOD_NOT_ALLOWED, [(header::ALLOW, "POST")]).into_response();
    }
    Sse::new(stream::pending::<Result<SseEvent, Infallible>>())
        .keep_alive(KeepAlive::new().interval(KEEP_ALIVE))
        .into_response()
}

pub async fn handle(State(app): State<App>, headers: HeaderMap, body: Bytes) -> Response {
    let message: Value = match serde_json::from_slice(&body) {
        Ok(message) => message,
        Err(e) => {
            return RpcError::new(StatusCode::BAD_REQUEST, PARSE_ERROR, format!("невалидный JSON: {e}"))
                .respond(Value::Null)
        }
    };

    // Батчи существовали только в ревизии 2025-03-26.
    if let Value::Array(batch) = message {
        if batch.is_empty() {
            return RpcError::new(StatusCode::BAD_REQUEST, INVALID_REQUEST, "пустой батч").respond(Value::Null);
        }
        let requests = batch.iter().filter(|m| m.get("id").is_some() && m.get("method").is_some());
        let replies = join_all(requests.map(|m| async {
            let id = m["id"].clone();
            match dispatch(&app, m, false).await {
                Ok(result) => reply(id, result),
                Err(error) => error.body(id),
            }
        }))
        .await;
        return if replies.is_empty() {
            StatusCode::ACCEPTED.into_response()
        } else {
            Json(replies).into_response()
        };
    }

    let id = message.get("id").cloned();
    if message.get("method").and_then(Value::as_str).is_none() {
        // Ответ клиента на серверный запрос; мы их не шлём, но и не ругаемся.
        if message.get("result").or(message.get("error")).is_some() {
            return StatusCode::ACCEPTED.into_response();
        }
        return RpcError::new(StatusCode::BAD_REQUEST, INVALID_REQUEST, "нет поля method")
            .respond(id.unwrap_or_default());
    }
    let Some(id) = id else {
        return StatusCode::ACCEPTED.into_response();
    };
    let modern = match negotiate(&headers, &message) {
        Ok(modern) => modern,
        Err(error) => return error.respond(id),
    };

    if message["method"] == "tools/call" && message["params"]["name"] == "ask_window" && accepts_sse(&headers) {
        return stream_reply(app, message, id, modern);
    }
    match dispatch(&app, &message, modern).await {
        Ok(result) => Json(reply(id, result)).into_response(),
        Err(error) => error.respond(id),
    }
}

/// Долгий ответ через SSE: пока пользователь думает, соединение и таймаут клиента
/// поддерживают уведомления о прогрессе.
fn stream_reply(app: App, message: Value, id: Value, modern: bool) -> Response {
    let (tx, rx) = mpsc::channel::<Value>(4);
    tokio::spawn(async move {
        let token = message["params"]["_meta"].get("progressToken").cloned();
        let work = dispatch(&app, &message, modern);
        tokio::pin!(work);
        let mut tick = tokio::time::interval(KEEP_ALIVE);
        let mut progress = 0;
        loop {
            tokio::select! {
                // Клиент отключился: перестаём ждать, чтобы не забрать отправку в никуда.
                // Окно остаётся, ответ пользователя дождётся в очереди.
                _ = tx.closed() => return,
                result = &mut work => {
                    let body = match result {
                        Ok(result) => reply(id, result),
                        Err(error) => error.body(id),
                    };
                    let _ = tx.send(body).await;
                    return;
                }
                _ = tick.tick() => if let Some(token) = &token {
                    progress += 1;
                    let _ = tx.try_send(json!({
                        "jsonrpc": "2.0",
                        "method": "notifications/progress",
                        "params": {"progressToken": token, "progress": progress, "message": "Waiting for the user"},
                    }));
                },
            }
        }
    });
    let events = stream::unfold(rx, |mut rx| async move {
        let body = rx.recv().await?;
        let event = SseEvent::default().event("message").data(body.to_string());
        Some((Ok::<_, Infallible>(event), rx))
    });
    let sse = Sse::new(events).keep_alive(KeepAlive::new().interval(KEEP_ALIVE));
    ([("x-accel-buffering", "no")], sse).into_response()
}

fn accepts_sse(headers: &HeaderMap) -> bool {
    header_str(headers, header::ACCEPT).is_some_and(|a| a.contains("text/event-stream"))
}

fn reply(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

/// Определяет эпоху запроса и проверяет версию. `true` значит stateless-протокол.
fn negotiate(headers: &HeaderMap, message: &Value) -> Result<bool, RpcError> {
    let method = message["method"].as_str().unwrap_or_default();
    let in_header = header_str(headers, "mcp-protocol-version");
    let in_body = message["params"]["_meta"][META_VERSION].as_str();

    if in_body.is_none() && method == "initialize" {
        return Ok(false);
    }
    if let Some(version) = in_body.or(in_header) {
        if !MODERN.contains(&version) && !LEGACY.contains(&version) {
            let mut error =
                RpcError::new(StatusCode::BAD_REQUEST, UNSUPPORTED_VERSION, "Unsupported protocol version");
            error.data = Some(json!({"supported": supported_versions(), "requested": version}));
            return Err(error);
        }
    }
    let modern = in_body.or(in_header).is_some_and(|v| MODERN.contains(&v));
    if modern {
        let mismatch = |what: &str| {
            Err(RpcError::new(
                StatusCode::BAD_REQUEST,
                HEADER_MISMATCH,
                format!("Header mismatch: {what} is missing or differs from the request body"),
            ))
        };
        if in_header != in_body {
            return mismatch("MCP-Protocol-Version");
        }
        if header_str(headers, "mcp-method") != Some(method) {
            return mismatch("Mcp-Method");
        }
        if method == "tools/call" && header_str(headers, "mcp-name") != message["params"]["name"].as_str() {
            return mismatch("Mcp-Name");
        }
    }
    Ok(modern)
}

fn supported_versions() -> Vec<&'static str> {
    [MODERN, LEGACY].concat()
}

fn server_info() -> Value {
    json!({"name": crate::NAME, "title": "Agent Surface", "version": crate::VERSION})
}

async fn dispatch(app: &App, message: &Value, modern: bool) -> Result<Value, RpcError> {
    let params = &message["params"];
    let mut result = match message["method"].as_str().unwrap_or_default() {
        "initialize" => {
            let requested = params["protocolVersion"].as_str().unwrap_or_default();
            let version = LEGACY.iter().find(|v| **v == requested).unwrap_or(&LEGACY[0]);
            json!({
                "protocolVersion": version,
                "capabilities": {"tools": {}},
                "serverInfo": server_info(),
                "instructions": INSTRUCTIONS,
            })
        }
        "server/discover" => json!({
            "supportedVersions": supported_versions(),
            "capabilities": {"tools": {}},
            "instructions": INSTRUCTIONS,
            "ttlMs": 3_600_000,
            "cacheScope": "public",
        }),
        "ping" => json!({}),
        "tools/list" if modern => json!({"tools": tools(), "ttlMs": 3_600_000, "cacheScope": "public"}),
        "tools/list" => json!({"tools": tools()}),
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or_default();
            let arguments = match &params["arguments"] {
                Value::Null => json!({}),
                arguments => arguments.clone(),
            };
            match call(app, name, arguments).await {
                None => {
                    return Err(RpcError::new(StatusCode::OK, INVALID_PARAMS, format!("Unknown tool: {name}")))
                }
                Some(Ok(value)) => json!({
                    "content": [{"type": "text", "text": value.to_string()}],
                    "structuredContent": value,
                    "isError": false,
                }),
                // Ошибку вызова видит модель и может исправиться сама.
                Some(Err(message)) => json!({"content": [{"type": "text", "text": message}], "isError": true}),
            }
        }
        other => {
            let http = if modern { StatusCode::NOT_FOUND } else { StatusCode::OK };
            return Err(RpcError::new(http, METHOD_NOT_FOUND, format!("Method not found: {other}")));
        }
    };
    if modern {
        result["resultType"] = json!("complete");
        result["_meta"] = json!({ META_SERVER: server_info() });
    }
    Ok(result)
}

// ---------------------------------------------------------------- инструменты

#[derive(Deserialize)]
#[serde(untagged)]
enum SizeArg {
    Exact { width: f64, height: f64 },
    Preset(String),
}

impl SizeArg {
    fn resolve(self) -> Result<Size, String> {
        let (width, height) = match self {
            SizeArg::Exact { width, height } => (width, height),
            SizeArg::Preset(name) => match name.as_str() {
                "small" => (420.0, 420.0),
                "medium" => (640.0, 640.0),
                "large" => (1080.0, 760.0),
                _ => return Err("size: ожидается {width, height} либо small, medium, large".into()),
            },
        };
        Ok(Size { width: width.clamp(320.0, 3840.0), height: height.clamp(240.0, 2160.0) })
    }
}

#[derive(Deserialize)]
struct OpenArgs {
    agent: Option<Agent>,
    id: Option<String>,
    title: Option<String>,
    mode: Option<Mode>,
    size: Option<SizeArg>,
    spec: Option<Value>,
    state: Option<Value>,
    timeout_sec: Option<u64>,
}

impl OpenArgs {
    fn into_request(self) -> Result<OpenRequest, String> {
        Ok(OpenRequest {
            id: self.id,
            title: self.title,
            mode: self.mode,
            agent: Some(introduce(self.agent)?),
            size: self.size.map(SizeArg::resolve).transpose()?,
            spec: self.spec.map(spec::normalize).transpose()?,
            state: self.state,
        })
    }
}

/// Без подписи пользователь не поймёт, кому отвечает, поэтому безымянные окна не открываем.
fn introduce(agent: Option<Agent>) -> Result<Agent, String> {
    let short = |text: String| text.trim().chars().take(MAX_LABEL).collect::<String>();
    let agent = agent.map(|a| Agent {
        name: short(a.name),
        project: short(a.project),
        task: a.task.map(short).filter(|task| !task.is_empty()),
    });
    agent.filter(|a| !a.name.is_empty() && !a.project.is_empty()).ok_or_else(|| {
        r#"agent: представьтесь, чтобы пользователь понял, чьё это окно, например {"name":"Claude Code","project":"my-app","task":"checkout redesign"}"#.into()
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateArgs {
    window_id: String,
    title: Option<String>,
    spec: Option<Value>,
    state_patch: Option<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WindowArgs {
    window_id: String,
    #[serde(default)]
    remove: bool,
}

fn parse<T: DeserializeOwned>(arguments: Value) -> Result<T, String> {
    serde_json::from_value(arguments).map_err(|e| format!("неверные аргументы: {e}"))
}

/// `None`, если такого инструмента нет.
async fn call(app: &App, name: &str, arguments: Value) -> Option<Result<Value, String>> {
    Some(match name {
        "ask_window" => ask_window(app, arguments).await,
        "open_window" => open_window(app, arguments).await,
        "update_window" => update_window(app, arguments).await,
        "read_window" => read_window(app, arguments),
        "list_windows" => Ok(list_json(app)),
        "close_window" => close_window(app, arguments).await,
        _ => return None,
    })
}

async fn ask_window(app: &App, arguments: Value) -> Result<Value, String> {
    let args: OpenArgs = parse(arguments)?;
    let timeout = args.timeout_sec.unwrap_or(DEFAULT_ASK_TIMEOUT).clamp(1, 86_400);
    app.ask(args.into_request()?, Duration::from_secs(timeout)).await
}

async fn open_window(app: &App, arguments: Value) -> Result<Value, String> {
    let (window, existed) = app.open(parse::<OpenArgs>(arguments)?.into_request()?).await?;
    let mut result = json!({"windowId": window.id, "watchCommand": app.watch_command(&window.id)});
    if existed {
        // Сохранённое состояние могло отличаться от переданного, поэтому показываем его.
        result["reopened"] = json!(true);
        result["state"] = window.state;
    }
    Ok(result)
}

async fn update_window(app: &App, arguments: Value) -> Result<Value, String> {
    let args: UpdateArgs = parse(arguments)?;
    if args.title.is_none() && args.spec.is_none() && args.state_patch.is_none() {
        return Err("нужно хотя бы одно из полей: title, spec, statePatch".into());
    }
    let spec = args.spec.map(spec::normalize).transpose()?;
    let window = app.update(&args.window_id, args.title, spec, args.state_patch).await?;
    Ok(json!({"windowId": window.id, "status": window.status, "state": window.state, "updatedAt": window.updated_at}))
}

fn read_window(app: &App, arguments: Value) -> Result<Value, String> {
    let args: WindowArgs = parse(arguments)?;
    let (window, changes) = app.store.read(&args.window_id)?;
    let mut result = json!({
        "windowId": window.id,
        "status": window.status,
        "state": window.state,
        "diffSinceLastRead": changes,
        "lastSubmittedPayload": window.last_submitted_payload,
        "updatedAt": window.updated_at,
    });
    // Одного lastSubmittedPayload мало, если пользователь успел нажать несколько кнопок.
    if window.pending.len() > 1 {
        result["undeliveredPayloads"] = window.pending.iter().map(|s| s.payload.clone()).collect();
    }
    Ok(app.with_images(&args.window_id, result))
}

pub fn list_json(app: &App) -> Value {
    let windows: Vec<_> = app
        .store
        .list()
        .iter()
        .map(|w| {
            json!({
                "windowId": w.id, "title": w.title, "agent": w.agent,
                "listening": app.store.presence(&w.id).listening, "mode": w.mode, "status": w.status,
                "kind": w.spec["kind"], "pendingSubmissions": w.pending.len(), "updatedAt": w.updated_at,
            })
        })
        .collect();
    json!({ "windows": windows })
}

async fn close_window(app: &App, arguments: Value) -> Result<Value, String> {
    let args: WindowArgs = parse(arguments)?;
    let window = app.close(&args.window_id, args.remove).await?;
    Ok(json!({"windowId": window.id, "status": window.status, "removed": args.remove}))
}

const SPEC_HELP: &str = r#"UI definition. Two kinds:

{"kind":"schema","root":NODE | NODE[]} renders native components. "bind" is a key in window state ("mood" or "plan.mood"); interactive nodes read and write it.
Layout: stack{children,direction?:"vertical"|"horizontal",gap?} grid{columns?:number,children} card{title?,subtitle?,children} section{title?,description?,children} tabs{tabs:[{label,children}],bind?} divider{label?}
Display (each takes a literal value, or bind to update it live through statePatch): text{text,tone?,size?:"small"|"normal"|"large"} markdown{text} badge{text,tone?} metric{label,value,unit?,delta?,progress?:0-100,tone?} chart{variant?:"line"|"bar",labels?:string[],series:[{name,data:number[]}],title?,height?}. tone: neutral|accent|success|warning|danger
Interactive: checklist{bind,label?,items:[{id,label,hint?}]} -> {itemId:true}; matrix{bind,rows:[{id,label}],columns:[{id,label}]} -> {cells:{rowId:{columnId:"todo"|"wip"|"done"}},focus:{rowId:true}}; rating{bind,label?,low?,high?} -> 1..5; slider{bind,label?,min?,max?,step?,unit?} -> number; select{bind,label?,options:(string|{value,label})[]}; input{bind,label?,placeholder?,inputType?:"text"|"number"|"date"|"time"}; textarea{bind,label?,placeholder?,rows?}; canvas{bind,label?,height?} lets the user draw -> {shapes:{id:SHAPE}} on a 1000 x height (default 600) plane, SHAPE: rect|ellipse{x,y,w,h,label?} line|arrow{x1,y1,x2,y2,from?,to?} text{x,y,text} pen{points:[x,y,x,y,...]}, all with color?:text|accent|success|warning|danger; from/to are ids of connected shapes. You can prefill or patch shapes; results also carry images:{bind: path to PNG}, look at it when there are pen strokes; button{label,action,value?,variant?:"default"|"primary"|"danger"} submits payload {action,value}
Every window already has a "Send to agent" button, so do not add your own unless you need a different action.

{"kind":"html","html":"..."} runs custom HTML/JS in an offline sandbox (no network, inline everything). Theme CSS variables: --bg --surface --surface-2 --border --text --text-2 --accent --on-accent --success --warning --danger --series-1..--series-6 --radius --font --mono. SDK: window.surface.state, .setState(patch), .send(payload), .onUpdate(cb)."#;

fn tools() -> Value {
    let size = json!({
        "type": "object",
        "description": "Window size in points",
        "properties": {"width": {"type": "number"}, "height": {"type": "number"}},
        "required": ["width", "height"],
    });
    let spec = |description: &str| {
        json!({
            "type": "object",
            "description": description,
            "properties": {
                "kind": {"type": "string", "enum": ["schema", "html"]},
                "root": {"type": "object", "description": "Root node for kind=schema"},
                "html": {"type": "string", "description": "Markup for kind=html"},
            },
            "required": ["kind"],
        })
    };
    let window_id = json!({"type": "string"});
    let agent = json!({
        "type": "object",
        "description": "Who you are. Shown in the window so the user can tell several agents apart",
        "properties": {
            "name": {"type": "string", "description": "Your product name: Claude Code, Codex, Cursor"},
            "project": {"type": "string", "description": "Name of your working folder"},
            "task": {"type": "string", "description": "Topic of this conversation in 1-4 words, in the user's language. Tells apart two sessions in one project"},
        },
        "required": ["name", "project"],
    });
    json!([
        {
            "name": "ask_window",
            "title": "Ask in a window",
            "description": "Open a dialog window and block until the user submits or closes it. Returns {status: submitted|cancelled|timeout, windowId, state, payload}. On timeout the window stays open and watchCommand is returned.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "agent": agent,
                    "title": {"type": "string"},
                    "size": size,
                    "spec": spec(SPEC_HELP),
                    "state": {"type": "object", "description": "Initial state"},
                    "timeout_sec": {"type": "integer", "description": "How long to wait, 600 by default"},
                },
                "required": ["agent", "title", "spec"],
            },
            "annotations": {"readOnlyHint": false, "destructiveHint": false, "openWorldHint": false},
        },
        {
            "name": "open_window",
            "title": "Open a window",
            "description": "Open or focus a long-lived window without blocking. Returns {windowId, watchCommand}. Always run watchCommand in the background right after this call, otherwise you will not notice the submit: it prints {windowId, status, state, diff, payload} on the next submit. Reusing an id reopens the saved window and keeps what the user entered: the given state only fills missing keys; use update_window to overwrite. A window another agent is listening to cannot be reopened, pick a different id.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "agent": agent,
                    "id": {"type": "string", "description": "Stable id, [A-Za-z0-9_-]{1,64}. Generated when omitted"},
                    "title": {"type": "string"},
                    "mode": {"type": "string", "enum": ["live", "dialog"], "description": "live (default) stays open after submit, dialog closes"},
                    "size": size,
                    "spec": spec("UI definition, same format as in ask_window. Optional when reopening a saved id."),
                    "state": {"type": "object", "description": "Initial state"},
                },
                "required": ["agent", "title"],
            },
            "annotations": {"readOnlyHint": false, "destructiveHint": false, "openWorldHint": false},
        },
        {
            "name": "update_window",
            "title": "Update a window",
            "description": "Change an open window in place, without losing the user's input focus. statePatch is deep-merged into state (RFC 7396: null deletes a key, arrays are replaced).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "windowId": window_id,
                    "title": {"type": "string"},
                    "spec": spec("Replacement UI, same format as in ask_window"),
                    "statePatch": {"type": "object"},
                },
                "required": ["windowId"],
            },
            "annotations": {"readOnlyHint": false, "destructiveHint": false, "openWorldHint": false},
        },
        {
            "name": "read_window",
            "title": "Read a window",
            "description": "Current state plus diffSinceLastRead: what the user changed since you last read or received a submission. Your own update_window changes are not listed. Paths are JSON Pointers.",
            "inputSchema": {"type": "object", "properties": {"windowId": window_id}, "required": ["windowId"]},
            "annotations": {"readOnlyHint": true, "openWorldHint": false},
        },
        {
            "name": "list_windows",
            "title": "List windows",
            "description": "All open and saved windows, most recently changed first, with the agent each belongs to and whether someone is listening. Windows without an agent were opened by the user; do not touch windows of other agents unless asked.",
            "inputSchema": {"type": "object", "properties": {}},
            "annotations": {"readOnlyHint": true, "openWorldHint": false},
        },
        {
            "name": "close_window",
            "title": "Close a window",
            "description": "Close a window. Its state stays saved and can be reopened by id unless remove is true.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "windowId": window_id,
                    "remove": {"type": "boolean", "description": "Also delete the saved window and its state"},
                },
                "required": ["windowId"],
            },
            "annotations": {"readOnlyHint": false, "destructiveHint": true, "openWorldHint": false},
        },
    ])
}
