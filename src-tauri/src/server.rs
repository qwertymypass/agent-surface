//! Локальный HTTP-сервер: `/mcp`, `/ws`, `/health` и отладочный REST.

use std::{io, sync::Arc, time::Duration};

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        DefaultBodyLimit, Path, Query, Request, State,
    },
    http::{header, HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::broadcast::error::RecvError;

use crate::{
    mcp,
    store::{Origin, Theme},
    windows::{outcome_json, Surface},
};

const MAX_BODY: usize = 16 * 1024 * 1024;
const FLUSH_EVERY: Duration = Duration::from_millis(300);

pub type App = Arc<Surface>;

/// Обслуживает уже занятый порт до завершения процесса.
pub async fn serve(listener: std::net::TcpListener, surface: App) -> io::Result<()> {
    listener.set_nonblocking(true)?;
    let listener = tokio::net::TcpListener::from_std(listener)?;

    // Ввод меняет состояние на каждую букву, поэтому на диск пишем пачками.
    let store = surface.store.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(FLUSH_EVERY);
        loop {
            tick.tick().await;
            let store = store.clone();
            let _ = tokio::task::spawn_blocking(move || store.flush()).await;
        }
    });
    axum::serve(listener, router(surface)).await
}

pub fn router(surface: App) -> Router {
    Router::new()
        .route("/mcp", get(mcp::stream).post(mcp::handle))
        .route("/ws", get(ws))
        .route("/health", get(health))
        .route("/api/windows", get(list))
        .route("/api/windows/{id}", get(peek))
        .route("/api/windows/{id}/wait", post(wait))
        .route("/api/windows/{id}/submit", post(submit))
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .layer(middleware::from_fn(local_only))
        .with_state(surface)
}

/// Любой сайт в браузере может обратиться к 127.0.0.1. Проверка Host закрывает
/// DNS rebinding, проверка Origin закрывает запросы с чужих страниц, в том числе
/// WebSocket и песочницу html-окон (у неё Origin `null`).
async fn local_only(request: Request, next: Next) -> Response {
    let headers = request.headers();
    let host_ok = header_str(headers, header::HOST).is_some_and(is_loopback);
    let origin_ok = match headers.get(header::ORIGIN) {
        None => true,
        Some(origin) => origin.to_str().is_ok_and(allowed_origin),
    };
    if host_ok && origin_ok {
        next.run(request).await
    } else {
        error(StatusCode::FORBIDDEN, "запрос с постороннего Host или Origin отклонён")
    }
}

fn is_loopback(host: &str) -> bool {
    let name = match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    };
    matches!(name, "127.0.0.1" | "localhost" | "[::1]")
}

fn allowed_origin(origin: &str) -> bool {
    // Окна Tauri; в dev-сборке ещё и Vite.
    origin == "tauri://localhost"
        || (cfg!(debug_assertions) && origin == "http://localhost:1420")
}

pub fn header_str(headers: &HeaderMap, name: impl header::AsHeaderName) -> Option<&str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

fn error(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(json!({ "error": message.into() }))).into_response()
}

fn respond(result: Result<Value, String>) -> Response {
    match result {
        Ok(value) => Json(value).into_response(),
        Err(message) => error(StatusCode::NOT_FOUND, message),
    }
}

async fn health(State(app): State<App>) -> Json<Value> {
    Json(json!({
        "name": crate::NAME,
        "version": crate::VERSION,
        "pid": std::process::id(),
        "mcp": format!("http://127.0.0.1:{}/mcp", app.port),
        "windows": app.store.list().len(),
    }))
}

async fn list(State(app): State<App>) -> Json<Value> {
    Json(mcp::list_json(&app))
}

/// Полная запись окна. В отличие от `read_window`, ничего не помечает прочитанным.
async fn peek(State(app): State<App>, Path(id): Path<String>) -> Response {
    respond(app.store.get(&id).map(|w| json!(w)))
}

#[derive(Deserialize)]
struct WaitQuery {
    timeout_sec: Option<u64>,
}

/// POST, потому что доставка снимает отправку с очереди.
async fn wait(State(app): State<App>, Path(id): Path<String>, Query(q): Query<WaitQuery>) -> Response {
    let limit = q.timeout_sec.map_or(Duration::MAX, Duration::from_secs);
    match tokio::time::timeout(limit, app.store.wait(&id)).await {
        Ok(result) => respond(result.map(|outcome| app.with_images(&id, outcome_json(&id, outcome)))),
        Err(_) => respond(app.store.get(&id).map(
            |w| json!({"windowId": id, "status": "timeout", "state": w.state, "diff": [], "payload": null}),
        )),
    }
}

async fn submit(State(app): State<App>, Path(id): Path<String>, body: Option<Json<Value>>) -> Response {
    let payload = body.map_or(Value::Null, |Json(body)| body);
    respond(app.submit(&id, payload).await.map(|w| json!({"windowId": w.id, "status": w.status})))
}

#[derive(Deserialize)]
struct WsQuery {
    window: String,
    client: String,
}

async fn ws(State(app): State<App>, Query(q): Query<WsQuery>, upgrade: WebSocketUpgrade) -> Response {
    if let Err(message) = app.store.get(&q.window) {
        return error(StatusCode::NOT_FOUND, message);
    }
    upgrade
        .max_message_size(MAX_BODY)
        .on_upgrade(move |socket| async move {
            // Ошибка сокета значит, что окно ушло; клиент переподключится сам.
            let _ = session(socket, app, q).await;
        })
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum ClientMessage {
    Patch { seq: u64, patch: Value },
    Submit { payload: Value },
    Image { bind: String, png: String },
    Close,
    Theme { theme: Theme },
}

async fn session(mut socket: WebSocket, app: App, q: WsQuery) -> Result<(), axum::Error> {
    // Сначала подписка, потом снимок: событие между ними придёт дважды и отсеется по revision.
    let mut events = app.store.subscribe();
    let mut acked = 0;
    let Some(mut seen) = snapshot(&mut socket, &app, &q.window, acked).await? else {
        return Ok(());
    };
    loop {
        tokio::select! {
            incoming = socket.recv() => {
                let text = match incoming {
                    None => return Ok(()),
                    Some(Ok(Message::Text(text))) => text,
                    Some(Ok(_)) => continue,
                    Some(Err(error)) => return Err(error),
                };
                let result = match serde_json::from_str(&text) {
                    Err(e) => Err(format!("непонятное сообщение: {e}")),
                    Ok(ClientMessage::Patch { seq, patch }) => {
                        acked = seq;
                        let origin = Origin { client: q.client.clone(), seq };
                        app.store.user_patch(&q.window, patch, Some(origin)).map(drop)
                    }
                    Ok(ClientMessage::Submit { payload }) => app.submit(&q.window, payload).await.map(drop),
                    Ok(ClientMessage::Image { bind, png }) => {
                        let (store, id) = (app.store.clone(), q.window.clone());
                        let save = move || {
                            let png = STANDARD.decode(png).map_err(|e| format!("image: {e}"))?;
                            store.save_image(&id, &bind, &png)
                        };
                        tokio::task::spawn_blocking(save).await.unwrap_or_else(|e| Err(e.to_string()))
                    }
                    Ok(ClientMessage::Close) => app.close(&q.window, false).await.map(drop),
                    Ok(ClientMessage::Theme { theme }) => app.store.set_theme(theme).map_err(|e| e.to_string()),
                };
                if let Err(message) = result {
                    send(&mut socket, &json!({"type": "error", "message": message})).await?;
                }
            }
            event = events.recv() => match event {
                Ok(event) if event.concerns(&q.window) && event.revision().is_none_or(|r| r > seen) => {
                    seen = event.revision().unwrap_or(seen);
                    send(&mut socket, &json!(event)).await?;
                }
                Ok(_) => {}
                // Не успели прочитать поток событий: шлём свежий снимок целиком.
                Err(RecvError::Lagged(_)) => match snapshot(&mut socket, &app, &q.window, acked).await? {
                    Some(revision) => seen = revision,
                    None => return Ok(()),
                },
                Err(RecvError::Closed) => return Ok(()),
            }
        }
    }
}

/// `None`, если окно уже удалено.
async fn snapshot(socket: &mut WebSocket, app: &App, id: &str, acked: u64) -> Result<Option<u64>, axum::Error> {
    let Ok(w) = app.store.get(id) else { return Ok(None) };
    send(socket, &json!({
        "type": "snapshot",
        "revision": w.revision,
        "acked": acked,
        "theme": app.store.theme(),
        "presence": app.store.presence(id),
        "window": {
            "id": w.id, "title": w.title, "mode": w.mode, "status": w.status, "agent": w.agent,
            "spec": w.spec, "state": w.state,
        },
    })).await?;
    Ok(Some(w.revision))
}

async fn send(socket: &mut WebSocket, value: &Value) -> Result<(), axum::Error> {
    socket.send(Message::Text(value.to_string().into())).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_loopback_hosts_and_own_origins() {
        for host in ["127.0.0.1:4390", "localhost:4390", "localhost", "[::1]:4390"] {
            assert!(is_loopback(host), "{host}");
        }
        for host in ["evil.com", "evil.com:4390", "127.0.0.1.evil.com:4390", ""] {
            assert!(!is_loopback(host), "{host}");
        }
        assert!(allowed_origin("tauri://localhost"));
        for origin in ["null", "https://evil.com", "http://127.0.0.1:4390"] {
            assert!(!allowed_origin(origin), "{origin}");
        }
    }
}
