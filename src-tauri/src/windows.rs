//! Сервисный слой: связывает `Store` с тем, что реально показывает окна.
//!
//! MCP, REST и WebSocket работают только через `Surface`, а нативные окна спрятаны
//! за `WindowHost`. Поэтому тесты и `--headless` идут по тому же пути, что и приложение.

use std::{path::Path, sync::Arc, time::Duration};

use serde_json::{json, Value};

use crate::{
    json::Change,
    store::{Mode, OpenRequest, Outcome, Status, Store, Window},
};

type Result<T> = std::result::Result<T, String>;

pub trait WindowHost: Send + Sync + 'static {
    /// Показать окно: создать или вывести вперёд уже открытое.
    fn show(&self, window: &Window) -> Result<()>;
    /// Обновить заголовок уже открытого окна.
    fn retitle(&self, window: &Window);
    /// Возвращает управление, когда окна уже нет на экране.
    fn close(&self, id: &str);
}

/// Хост без окон: для тестов и `agent-surface serve --headless`.
pub struct Headless;

impl WindowHost for Headless {
    fn show(&self, _: &Window) -> Result<()> {
        Ok(())
    }
    fn retitle(&self, _: &Window) {}
    fn close(&self, _: &str) {}
}

pub struct Surface {
    pub store: Arc<Store>,
    pub port: u16,
    host: Arc<dyn WindowHost>,
}

impl Surface {
    pub fn new(store: Arc<Store>, host: Arc<dyn WindowHost>, port: u16) -> Self {
        Self { store, host, port }
    }

    /// Вызовы хоста ждут главный поток приложения, поэтому уводим их из async-воркеров.
    async fn on_host<T: Send + 'static>(
        &self,
        f: impl FnOnce(&dyn WindowHost) -> T + Send + 'static,
    ) -> Result<T> {
        let host = self.host.clone();
        tokio::task::spawn_blocking(move || f(&*host))
            .await
            .map_err(|e| format!("сбой оконного хоста: {e}"))
    }

    pub async fn open(&self, request: OpenRequest) -> Result<(Window, bool)> {
        let (window, existed) = self.store.open(request)?;
        let shown = window.clone();
        if let Err(error) = self.on_host(move |host| host.show(&shown)).await.and_then(|r| r) {
            // Агент не должен считать открытым окно, которого пользователь не видит.
            let _ = if existed {
                self.store.close(&window.id).map(drop)
            } else {
                self.store.remove(&window.id)
            };
            return Err(format!("не удалось открыть окно: {error}"));
        }
        Ok((window, existed))
    }

    pub async fn update(
        &self,
        id: &str,
        title: Option<String>,
        spec: Option<Value>,
        patch: Option<Value>,
    ) -> Result<Window> {
        let renamed = title.is_some();
        let window = self.store.agent_update(id, title, spec, patch)?;
        if renamed {
            let window = window.clone();
            self.on_host(move |host| host.retitle(&window)).await?;
        }
        Ok(window)
    }

    /// Открывает диалог и ждёт ответа.
    pub async fn ask(&self, mut request: OpenRequest, timeout: Duration) -> Result<Value> {
        request.id = None;
        request.mode = Some(Mode::Dialog);
        let (window, _) = self.open(request).await?;
        let id = window.id;
        let result = match tokio::time::timeout(timeout, self.store.wait(&id)).await {
            Ok(outcome) => match outcome? {
                Outcome::Submitted(s) => {
                    json!({"status": "submitted", "windowId": id, "state": s.state, "payload": s.payload})
                }
                Outcome::Closed(state) => {
                    json!({"status": "cancelled", "windowId": id, "state": state, "payload": null})
                }
            },
            // Окно остаётся открытым: пользователь мог просто не успеть.
            Err(_) => json!({
                "status": "timeout",
                "windowId": id,
                "state": self.store.get(&id)?.state,
                "payload": null,
                "watchCommand": self.watch_command(&id),
            }),
        };
        Ok(self.with_images(&id, result))
    }

    /// Дополняет ответ агенту путями к картинкам холстов, если они есть.
    pub fn with_images(&self, id: &str, mut result: Value) -> Value {
        if let Ok(window) = self.store.get(id) {
            if !window.images.is_empty() {
                result["images"] = json!(window.images);
            }
        }
        result
    }

    pub async fn submit(&self, id: &str, payload: Value) -> Result<Window> {
        let window = self.store.submit(id, payload)?;
        if window.mode == Mode::Dialog {
            let id = id.to_owned();
            self.on_host(move |host| host.close(&id)).await?;
        }
        Ok(window)
    }

    pub async fn close(&self, id: &str, remove: bool) -> Result<Window> {
        let window = self.store.close(id)?;
        let target = id.to_owned();
        self.on_host(move |host| host.close(&target)).await?;
        if remove {
            self.store.remove(id)?;
        }
        Ok(window)
    }

    /// Возвращает на экран окна, открытые на момент прошлого завершения.
    pub async fn restore(&self) {
        for window in self.store.list().into_iter().rev().filter(|w| w.status == Status::Open) {
            let id = window.id.clone();
            if let Err(error) = self.on_host(move |host| host.show(&window)).await.and_then(|r| r) {
                eprintln!("agent-surface: не удалось восстановить окно {id}: {error}");
                let _ = self.store.close(&id);
            }
        }
    }

    /// Команда для фонового ожидания. Абсолютный путь работает без установки CLI в PATH.
    pub fn watch_command(&self, id: &str) -> String {
        let exe = std::env::current_exe().unwrap_or_else(|_| "agent-surface".into());
        let port = match self.port {
            crate::DEFAULT_PORT => String::new(),
            port => format!("AGENT_SURFACE_PORT={port} "),
        };
        format!("{port}{} watch {id}", shell_quote(&exe))
    }
}

fn shell_quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', r"'\''"))
}

/// Итог ожидания в том виде, в каком его печатает `watch`.
pub fn outcome_json(id: &str, outcome: Outcome) -> Value {
    let (status, state, diff, payload): (_, _, Vec<Change>, _) = match outcome {
        Outcome::Submitted(s) => ("submitted", s.state, s.diff, s.payload),
        Outcome::Closed(state) => ("closed", state, Vec::new(), Value::Null),
    };
    json!({"windowId": id, "status": status, "state": state, "diff": diff, "payload": payload})
}
