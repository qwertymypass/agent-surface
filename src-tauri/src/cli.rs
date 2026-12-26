//! Подкоманды бинарника. Без аргументов запускается приложение.

use std::{
    io::Write,
    path::PathBuf,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;

use crate::{
    server,
    store::{valid_id, Store},
    windows::{Headless, Surface},
};

const HELP: &str = "\
Agent Surface: живые окна для AI-агентов

  agent-surface                              запустить приложение
  agent-surface watch <windowId> [--timeout <сек>]
                                             дождаться отправки и напечатать JSON
  agent-surface list                         все окна
  agent-surface show <windowId>              полная запись окна
  agent-surface health                       состояние демона
  agent-surface serve --headless             только сервер, без окон

Переменные: AGENT_SURFACE_PORT (4390), AGENT_SURFACE_HOME (~/.agent-surface)";

/// Сколько `watch` ждёт возвращения демона, например при обновлении приложения.
const RECONNECT_FOR: Duration = Duration::from_secs(60);

pub fn port() -> u16 {
    std::env::var("AGENT_SURFACE_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(crate::DEFAULT_PORT)
}

pub fn home() -> PathBuf {
    std::env::var_os("AGENT_SURFACE_HOME").map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".agent-surface")
    })
}

/// Код возврата подкоманды или `None`, если надо запустить приложение.
pub fn run(args: &[String]) -> Option<i32> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        [] => return None,
        // Аргумент, который добавляет LaunchServices.
        [arg] if arg.starts_with("-psn_") => return None,
        ["watch", id] => watch(id, None),
        ["watch", id, "--timeout", seconds] => match seconds.parse() {
            Ok(seconds) => watch(id, Some(seconds)),
            Err(_) => Err(format!("--timeout: ожидается число секунд, а не {seconds:?}")),
        },
        ["list"] => get("/api/windows"),
        ["show", id] if valid_id(id) => get(&format!("/api/windows/{id}")),
        ["health"] => get("/health"),
        ["serve", "--headless"] => serve_headless(),
        ["help" | "--help" | "-h"] => {
            println!("{HELP}");
            return Some(0);
        }
        ["--version" | "-V"] => {
            println!("{} {}", crate::NAME, crate::VERSION);
            return Some(0);
        }
        _ => {
            eprintln!("{HELP}");
            return Some(2);
        }
    };
    Some(match result {
        Ok(()) => 0,
        Err(message) => {
            eprintln!("agent-surface: {message}");
            1
        }
    })
}

enum Failure {
    /// Демон не отвечает; есть смысл повторить.
    Offline(String),
    Refused(String),
}

fn request(method: &str, path: &str) -> Result<Value, Failure> {
    let url = format!("http://127.0.0.1:{}{path}", port());
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        // Системный прокси не должен перехватывать loopback.
        .proxy(None)
        .build()
        .into();
    let response = match method {
        "POST" => agent.post(&url).send_empty(),
        _ => agent.get(&url).call(),
    };
    let mut response = response.map_err(|e| Failure::Offline(e.to_string()))?;
    let ok = response.status().is_success();
    let body: Value = response.body_mut().read_json().map_err(|e| Failure::Offline(e.to_string()))?;
    if ok {
        Ok(body)
    } else {
        Err(Failure::Refused(body["error"].as_str().unwrap_or("сервер отклонил запрос").to_owned()))
    }
}

fn offline(reason: &str) -> String {
    format!("демон на порту {} не отвечает ({reason}). Запустите Agent Surface.app", port())
}

fn print(value: &Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{value}");
}

fn get(path: &str) -> Result<(), String> {
    match request("GET", path) {
        Ok(value) => {
            print(&value);
            Ok(())
        }
        Err(Failure::Offline(reason)) => Err(offline(&reason)),
        Err(Failure::Refused(message)) => Err(message),
    }
}

fn watch(id: &str, timeout: Option<u64>) -> Result<(), String> {
    if !valid_id(id) {
        return Err(format!("недопустимый windowId {id:?}"));
    }
    let deadline = timeout.map(|s| Instant::now() + Duration::from_secs(s));
    // Если демон не ответил ни разу, говорим об этом сразу, а не через минуту.
    match request("GET", "/health") {
        Ok(_) => {}
        Err(Failure::Offline(reason) | Failure::Refused(reason)) => return Err(offline(&reason)),
    }
    let mut lost_at: Option<Instant> = None;
    loop {
        let query = deadline
            .map(|d| format!("?timeout_sec={}", d.saturating_duration_since(Instant::now()).as_secs_f64().ceil() as u64))
            .unwrap_or_default();
        let started = Instant::now();
        match request("POST", &format!("/api/windows/{id}/wait{query}")) {
            Ok(value) => {
                print(&value);
                return Ok(());
            }
            Err(Failure::Refused(message)) => return Err(message),
            Err(Failure::Offline(reason)) => {
                // Долгое соединение оборвалось: это новый обрыв, отсчёт с начала.
                if started.elapsed() > Duration::from_secs(2) {
                    lost_at = None;
                }
                let since = *lost_at.get_or_insert_with(Instant::now);
                if since.elapsed() > RECONNECT_FOR || deadline.is_some_and(|d| Instant::now() > d) {
                    return Err(offline(&reason));
                }
                thread::sleep(Duration::from_millis(500));
            }
        }
    }
}

fn serve_headless() -> Result<(), String> {
    let store = Store::load(home()).map_err(|e| format!("{}: {e}", home().display()))?;
    let listener = std::net::TcpListener::bind(("127.0.0.1", port()))
        .map_err(|e| format!("порт {}: {e}", port()))?;
    // При AGENT_SURFACE_PORT=0 порт выбирает система.
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let surface = Arc::new(Surface::new(Arc::new(store), Arc::new(Headless), port));
    println!("Agent Surface (headless): http://127.0.0.1:{port}/mcp");
    tokio::runtime::Runtime::new()
        .map_err(|e| e.to_string())?
        .block_on(server::serve(listener, surface))
        .map_err(|e| e.to_string())
}
