//! Состояние окон: память + `~/.agent-surface/windows/<id>.json` + шина событий.
//!
//! Здесь нет ни HTTP, ни Tauri: только данные и правила их изменения.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fmt, fs, io,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};

use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::{broadcast, watch};

use crate::json::{diff, fill_missing, merge, Change};

/// Больше недоставленных отправок не копим: старые вытесняются.
const MAX_PENDING: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Долгоживущее окно: остаётся открытым после отправки.
    Live,
    /// Диалог: отправка закрывает окно.
    Dialog,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Open,
    Submitted,
    Cancelled,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

/// Чьё это окно. Пользователь видит подпись в заголовке и не путает агентов между собой.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agent {
    pub name: String,
    pub project: String,
    /// О чём разговор: отличает две сессии одного агента в одном проекте.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
}

impl Agent {
    fn same_as(&self, other: &Agent) -> bool {
        self.name == other.name && self.project == other.project
    }
}

impl fmt::Display for Agent {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}, {}", self.name, self.project)?;
        self.task.iter().try_for_each(|task| write!(f, ": {task}"))
    }
}

/// Что сейчас делает агент с точки зрения окна. Живёт только в памяти.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Presence {
    /// Агент ждёт отправки прямо сейчас.
    pub listening: bool,
    /// Агент забрал последнюю отправку и ещё не вернулся ждать следующую.
    pub delivered: bool,
}

/// Одно нажатие «Отправить агенту» (или `button`, или `surface.send`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Submission {
    pub state: Value,
    pub diff: Vec<Change>,
    pub payload: Value,
    pub at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    pub id: String,
    pub title: String,
    pub mode: Mode,
    pub status: Status,
    /// `None` у окна, которое пользователь открыл сам.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<Agent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<Size>,
    pub spec: Value,
    pub state: Value,
    /// Состояние, которое агент уже видел; от него считается diff.
    pub seen_state: Value,
    #[serde(default)]
    pub last_submitted_payload: Value,
    /// Отправки, которые ещё не забрал ни один агент.
    #[serde(default)]
    pub pending: Vec<Submission>,
    /// Картинки холстов: bind -> путь к PNG.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub images: BTreeMap<String, PathBuf>,
    /// Растёт на каждом изменении; клиенты отбрасывают по нему устаревшие события.
    pub revision: u64,
    pub created_at: String,
    pub updated_at: String,
}

/// Кто внёс изменение: клиент окна (с номером его патча) или агент.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Origin {
    pub client: String,
    pub seq: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[expect(clippy::large_enum_variant, reason = "событий мало, и живут они миллисекунды")]
pub enum Event {
    Update {
        window_id: String,
        revision: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        agent: Option<Agent>,
        #[serde(skip_serializing_if = "Option::is_none")]
        spec: Option<Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        patch: Option<Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        origin: Option<Origin>,
    },
    Submitted {
        window_id: String,
        revision: u64,
        /// Ждал ли кто-то ответа. Если нет, окно скажет об этом пользователю.
        listening: bool,
    },
    Closed {
        window_id: String,
        revision: u64,
    },
    Presence {
        window_id: String,
        #[serde(flatten)]
        presence: Presence,
    },
    Theme {
        theme: Theme,
    },
}

impl Event {
    pub fn concerns(&self, id: &str) -> bool {
        match self {
            Event::Update { window_id, .. }
            | Event::Submitted { window_id, .. }
            | Event::Closed { window_id, .. }
            | Event::Presence { window_id, .. } => window_id == id,
            Event::Theme { .. } => true,
        }
    }

    pub fn revision(&self) -> Option<u64> {
        match self {
            Event::Update { revision, .. }
            | Event::Submitted { revision, .. }
            | Event::Closed { revision, .. } => Some(*revision),
            Event::Presence { .. } | Event::Theme { .. } => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Dark,
    Light,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Settings {
    #[serde(default)]
    theme: Theme,
}

/// Чем закончилось ожидание пользователя.
#[derive(Debug, Clone)]
pub enum Outcome {
    Submitted(Submission),
    /// Окно закрыто без отправки; внутри последнее состояние.
    Closed(Value),
}

pub struct OpenRequest {
    pub id: Option<String>,
    pub title: Option<String>,
    pub mode: Option<Mode>,
    pub agent: Option<Agent>,
    pub size: Option<Size>,
    pub spec: Option<Value>,
    pub state: Option<Value>,
}

#[derive(Default)]
struct Inner {
    windows: HashMap<String, Window>,
    settings: Settings,
    dirty: HashSet<String>,
}

pub struct Store {
    dir: PathBuf,
    inner: Mutex<Inner>,
    /// Держится на время записи файлов, чтобы два flush не перемешались.
    io: Mutex<()>,
    events: broadcast::Sender<Event>,
    /// Тикает, когда ждущим агентам есть что перепроверить.
    signal: watch::Sender<u64>,
    attention: Mutex<HashMap<String, Attention>>,
}

/// Внимание агентов к одному окну.
#[derive(Default)]
struct Attention {
    waiters: usize,
    delivered: bool,
}

impl Attention {
    fn presence(&self) -> Presence {
        Presence { listening: self.waiters > 0, delivered: self.delivered }
    }
}

type Result<T> = std::result::Result<T, String>;

impl Store {
    pub fn load(dir: PathBuf) -> io::Result<Self> {
        let windows_dir = dir.join("windows");
        fs::create_dir_all(&windows_dir)?;
        private(&dir, 0o700)?;

        let mut inner = Inner::default();
        if let Ok(raw) = fs::read(dir.join("settings.json")) {
            inner.settings = serde_json::from_slice(&raw).unwrap_or_default();
        }
        for entry in fs::read_dir(&windows_dir)?.flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let parsed = fs::read(&path)
                .map_err(|e| e.to_string())
                .and_then(|raw| serde_json::from_slice::<Window>(&raw).map_err(|e| e.to_string()));
            match parsed {
                Ok(window) if valid_id(&window.id) => {
                    inner.windows.insert(window.id.clone(), window);
                }
                Ok(window) => eprintln!("agent-surface: пропускаю {path:?}: недопустимый id {:?}", window.id),
                // Файл не трогаем: его ещё можно починить руками.
                Err(error) => eprintln!("agent-surface: пропускаю {path:?}: {error}"),
            }
        }
        Ok(Self {
            dir,
            inner: Mutex::new(inner),
            io: Mutex::new(()),
            events: broadcast::channel(1024).0,
            signal: watch::channel(0).0,
            attention: Mutex::default(),
        })
    }

    fn attention(&self) -> MutexGuard<'_, HashMap<String, Attention>> {
        self.attention.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn presence(&self, id: &str) -> Presence {
        self.attention().get(id).map(Attention::presence).unwrap_or_default()
    }

    /// Событие уходит под замком, чтобы окно не увидело «слушает» и «не слушает» в обратном порядке.
    fn attend(&self, id: &str, f: impl FnOnce(&mut Attention)) {
        let mut all = self.attention();
        let attention = all.entry(id.to_owned()).or_default();
        let before = attention.presence();
        f(attention);
        let presence = attention.presence();
        if presence == Presence::default() {
            all.remove(id);
        }
        if presence != before {
            self.emit(Event::Presence { window_id: id.to_owned(), presence });
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    pub fn theme(&self) -> Theme {
        self.lock().settings.theme
    }

    pub fn set_theme(&self, theme: Theme) -> io::Result<()> {
        self.lock().settings.theme = theme;
        let _ = self.events.send(Event::Theme { theme });
        write_atomic(&self.dir.join("settings.json"), &json!({ "theme": theme }))
    }

    pub fn get(&self, id: &str) -> Result<Window> {
        self.lock().windows.get(id).cloned().ok_or_else(|| not_found(id))
    }

    /// Все окна, недавно изменённые первыми.
    pub fn list(&self) -> Vec<Window> {
        let mut windows: Vec<_> = self.lock().windows.values().cloned().collect();
        windows.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| a.id.cmp(&b.id)));
        windows
    }

    /// Создаёт окно либо снова открывает существующее. Введённое пользователем не
    /// затирается: `state` существующего окна только дополняется новыми ключами.
    pub fn open(&self, request: OpenRequest) -> Result<(Window, bool)> {
        if let Some(state) = &request.state {
            require_object(state, "state")?;
        }
        let id = match request.id {
            Some(id) if valid_id(&id) => id,
            Some(id) => {
                return Err(format!("id {id:?}: допустимы латиница, цифры, «-» и «_», до 64 символов"))
            }
            None => format!("win-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]),
        };

        let listening = self.presence(&id).listening;
        let mut inner = self.lock();
        let existed = inner.windows.contains_key(&id);
        let window = if let Some(window) = inner.windows.get_mut(&id) {
            if let (Some(owner), Some(agent)) = (&window.agent, &request.agent) {
                // Иначе два агента ждали бы одну отправку, и досталась бы она случайному.
                if listening && !owner.same_as(agent) {
                    return Err(format!(
                        "окно {id:?} сейчас слушает другой агент ({owner}). Возьмите другой id. \
                         Если пользователь просит передать окно вам, сначала вызовите close_window"
                    ));
                }
            }
            window.agent = request.agent.or(window.agent.take());
            window.status = Status::Open;
            window.mode = request.mode.unwrap_or(window.mode);
            window.size = request.size.or(window.size);
            if let Some(title) = request.title {
                window.title = title;
            }
            if let Some(spec) = request.spec {
                window.spec = spec;
            }
            if let Some(defaults) = request.state {
                fill_missing(&mut window.state, &defaults);
                fill_missing(&mut window.seen_state, &defaults);
            }
            window.touch();
            window.clone()
        } else {
            let state = request.state.unwrap_or_else(|| json!({}));
            let now = now();
            let window = Window {
                id: id.clone(),
                title: request.title.ok_or("title: обязателен для нового окна")?,
                mode: request.mode.unwrap_or(Mode::Live),
                status: Status::Open,
                agent: request.agent,
                size: request.size,
                spec: request.spec.ok_or("spec: обязателен для нового окна")?,
                seen_state: state.clone(),
                state,
                last_submitted_payload: Value::Null,
                pending: Vec::new(),
                images: BTreeMap::new(),
                revision: 1,
                created_at: now.clone(),
                updated_at: now,
            };
            inner.windows.insert(id.clone(), window.clone());
            window
        };
        inner.dirty.insert(id.clone());
        if existed {
            self.emit(Event::Update {
                window_id: id,
                revision: window.revision,
                title: Some(window.title.clone()),
                agent: window.agent.clone(),
                spec: Some(window.spec.clone()),
                // Полная замена не нужна: недостающие ключи приходят обычным патчем.
                patch: Some(window.state.clone()),
                origin: None,
            });
        }
        Ok((window, existed))
    }

    /// Правка агента. `seen_state` двигается вместе с ней: собственные изменения
    /// агента не должны возвращаться к нему в diff.
    pub fn agent_update(
        &self,
        id: &str,
        title: Option<String>,
        spec: Option<Value>,
        patch: Option<Value>,
    ) -> Result<Window> {
        if let Some(patch) = &patch {
            require_object(patch, "statePatch")?;
        }
        self.change(id, |window| {
            if let Some(title) = &title {
                window.title.clone_from(title);
            }
            if let Some(spec) = &spec {
                window.spec.clone_from(spec);
            }
            if let Some(patch) = &patch {
                merge(&mut window.state, patch);
                merge(&mut window.seen_state, patch);
            }
            window.touch();
            Some(Event::Update {
                window_id: window.id.clone(),
                revision: window.revision,
                title,
                agent: None,
                spec,
                patch,
                origin: None,
            })
        })
    }

    /// Правка пользователя из окна.
    pub fn user_patch(&self, id: &str, patch: Value, origin: Option<Origin>) -> Result<Window> {
        require_object(&patch, "patch")?;
        self.change(id, |window| {
            merge(&mut window.state, &patch);
            window.touch();
            Some(Event::Update {
                window_id: window.id.clone(),
                revision: window.revision,
                title: None,
                agent: None,
                spec: None,
                patch: Some(patch),
                origin,
            })
        })
    }

    pub fn submit(&self, id: &str, payload: Value) -> Result<Window> {
        let listening = self.presence(id).listening;
        let mut accepted = false;
        let window = self.change(id, |window| {
            // Второе ⌘↵ в уже отправленном диалоге не должно создать дубль.
            if window.status != Status::Open {
                return None;
            }
            accepted = true;
            window.pending.push(Submission {
                state: window.state.clone(),
                diff: diff(&window.seen_state, &window.state),
                payload: payload.clone(),
                at: now(),
            });
            if window.pending.len() > MAX_PENDING {
                window.pending.remove(0);
            }
            window.last_submitted_payload = payload;
            if window.mode == Mode::Dialog {
                window.status = Status::Submitted;
            }
            window.touch();
            Some(Event::Submitted {
                window_id: window.id.clone(),
                revision: window.revision,
                listening,
            })
        })?;
        if !accepted {
            return Err(format!("окно {id:?} уже закрыто, отправка не принята"));
        }
        self.attend(id, |a| a.delivered = false);
        self.wake();
        Ok(window)
    }

    /// Окно закрыто. Статус уже отправленного диалога не меняется.
    pub fn close(&self, id: &str) -> Result<Window> {
        let window = self.change(id, |window| {
            if window.status != Status::Open {
                return None;
            }
            window.status = match window.mode {
                Mode::Dialog => Status::Cancelled,
                Mode::Live => Status::Closed,
            };
            window.touch();
            Some(Event::Closed {
                window_id: window.id.clone(),
                revision: window.revision,
            })
        })?;
        self.wake();
        Ok(window)
    }

    /// Сохраняет картинку холста рядом с окном. Агент получает путь, а не байты.
    pub fn save_image(&self, id: &str, bind: &str, png: &[u8]) -> Result<()> {
        if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err("image: ожидается PNG".into());
        }
        let name: String = bind
            .chars()
            .take(80)
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' })
            .collect();
        let path = self.dir.join("windows").join(format!("{id}.{name}.png"));
        // Под замком io окно нельзя удалить между проверкой и записью файла.
        let _io = self.io.lock().unwrap_or_else(|p| p.into_inner());
        self.get(id)?;
        write_private(&path, png).map_err(|e| format!("не удалось сохранить картинку: {e}"))?;
        self.change(id, |window| {
            window.images.insert(bind.to_owned(), path);
            None
        })?;
        self.lock().dirty.insert(id.to_owned());
        Ok(())
    }

    pub fn remove(&self, id: &str) -> Result<()> {
        let io = self.io.lock().unwrap_or_else(|p| p.into_inner());
        let window = {
            let mut inner = self.lock();
            inner.dirty.remove(id);
            inner.windows.remove(id).ok_or_else(|| not_found(id))?
        };
        for path in window.images.values().chain([&self.path(id)]) {
            match fs::remove_file(path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => {
                    return Err(format!("не удалось удалить файл окна: {e}"))
                }
                _ => {}
            }
        }
        drop(io);
        self.emit(Event::Closed {
            window_id: id.to_owned(),
            revision: window.revision + 1,
        });
        self.wake();
        Ok(())
    }

    /// Чтение агентом: отдаёт окно и diff, затем считает всё увиденным.
    pub fn read(&self, id: &str) -> Result<(Window, Vec<Change>)> {
        let mut inner = self.lock();
        let window = inner.windows.get_mut(id).ok_or_else(|| not_found(id))?;
        let before = window.clone();
        let delivered = !window.pending.is_empty();
        let changes = diff(&window.seen_state, &window.state);
        window.seen_state = window.state.clone();
        window.pending.clear();
        inner.dirty.insert(id.to_owned());
        drop(inner);
        if delivered {
            self.attend(id, |a| a.delivered = true);
        }
        Ok((before, changes))
    }

    /// Ждёт следующую отправку или закрытие. Отправка, сделанная до вызова,
    /// возвращается сразу, поэтому между перезапусками `watch` ничего не теряется.
    pub async fn wait(&self, id: &str) -> Result<Outcome> {
        let _waiter = Waiter::new(self, id);
        let mut signal = self.signal.subscribe();
        loop {
            signal.borrow_and_update();
            if let Some(outcome) = self.take_outcome(id)? {
                return Ok(outcome);
            }
            // Отправитель живёт в self, так что ошибки здесь не бывает.
            let _ = signal.changed().await;
        }
    }

    fn take_outcome(&self, id: &str) -> Result<Option<Outcome>> {
        let mut inner = self.lock();
        let window = inner.windows.get_mut(id).ok_or_else(|| not_found(id))?;
        if window.pending.is_empty() {
            return Ok((window.status != Status::Open).then(|| Outcome::Closed(window.state.clone())));
        }
        let submission = window.pending.remove(0);
        window.seen_state = submission.state.clone();
        // Следующие в очереди считали diff от старой точки, пересчитываем от новой.
        if let Some(next) = window.pending.first_mut() {
            next.diff = diff(&submission.state, &next.state);
        }
        let delivered = window.pending.is_empty();
        inner.dirty.insert(id.to_owned());
        drop(inner);
        self.attend(id, |a| a.delivered = delivered);
        Ok(Some(Outcome::Submitted(submission)))
    }

    /// Записывает изменённые окна на диск.
    pub fn flush(&self) {
        let _io = self.io.lock().unwrap_or_else(|p| p.into_inner());
        let batch: Vec<Window> = {
            let mut inner = self.lock();
            let ids = std::mem::take(&mut inner.dirty);
            ids.iter().filter_map(|id| inner.windows.get(id).cloned()).collect()
        };
        for window in batch {
            if let Err(error) = write_atomic(&self.path(&window.id), &window) {
                eprintln!("agent-surface: не удалось сохранить окно {}: {error}", window.id);
                self.lock().dirty.insert(window.id);
            }
        }
    }

    fn path(&self, id: &str) -> PathBuf {
        self.dir.join("windows").join(format!("{id}.json"))
    }

    /// Событие уходит под замком, поэтому порядок событий совпадает с порядком ревизий.
    fn change(&self, id: &str, f: impl FnOnce(&mut Window) -> Option<Event>) -> Result<Window> {
        let mut inner = self.lock();
        let window = inner.windows.get_mut(id).ok_or_else(|| not_found(id))?;
        let event = f(window);
        let window = window.clone();
        if let Some(event) = event {
            inner.dirty.insert(id.to_owned());
            self.emit(event);
        }
        Ok(window)
    }

    fn emit(&self, event: Event) {
        // Ошибка означает лишь, что сейчас нет ни одного подписчика.
        let _ = self.events.send(event);
    }

    fn wake(&self) {
        self.signal.send_modify(|n| *n = n.wrapping_add(1));
    }
}

/// Отметка «агент ждёт». Снимается и тогда, когда клиент просто отключился.
struct Waiter<'a> {
    store: &'a Store,
    id: &'a str,
}

impl<'a> Waiter<'a> {
    fn new(store: &'a Store, id: &'a str) -> Self {
        store.attend(id, |a| {
            a.waiters += 1;
            a.delivered = false;
        });
        Self { store, id }
    }
}

impl Drop for Waiter<'_> {
    fn drop(&mut self) {
        self.store.attend(self.id, |a| a.waiters -= 1);
    }
}

impl Window {
    fn touch(&mut self) {
        self.revision += 1;
        self.updated_at = now();
    }
}

/// id становится именем файла и меткой окна Tauri, поэтому набор символов узкий.
pub fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn require_object(value: &Value, name: &str) -> Result<()> {
    value
        .is_object()
        .then_some(())
        .ok_or_else(|| format!("{name}: ожидается JSON-объект"))
}

fn not_found(id: &str) -> String {
    format!("окно {id:?} не найдено")
}

fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn write_atomic(path: &Path, value: &impl Serialize) -> io::Result<()> {
    write_private(path, &serde_json::to_vec_pretty(value)?)
}

fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes)?;
    private(&tmp, 0o600)?;
    fs::rename(&tmp, path)
}

/// В окнах бывают личные ответы, поэтому файлы доступны только владельцу.
fn private(path: &Path, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

#[cfg(test)]
mod tests {
    use futures_util::FutureExt;

    use super::*;

    fn request(id: &str, mode: Mode, state: Value) -> OpenRequest {
        OpenRequest {
            id: Some(id.into()),
            title: Some("T".into()),
            mode: Some(mode),
            agent: None,
            size: None,
            spec: Some(json!({"kind": "html", "html": "x"})),
            state: Some(state),
        }
    }

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::load(dir.path().join("home")).unwrap();
        (dir, store)
    }

    #[test]
    fn survives_restart_and_reopen_keeps_user_input() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::load(dir.path().into()).unwrap();
        store.open(request("day", Mode::Live, json!({"mood": 0}))).unwrap();
        store.user_patch("day", json!({"mood": 4}), None).unwrap();
        store.flush();

        let store = Store::load(dir.path().into()).unwrap();
        let (window, existed) = store.open(request("day", Mode::Live, json!({"mood": 0, "note": ""}))).unwrap();
        assert!(existed);
        assert_eq!(window.state, json!({"mood": 4, "note": ""}));
        let (_, changes) = store.read("day").unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].path, "/mood");
    }

    #[test]
    fn ids_cannot_escape_the_directory() {
        let (_dir, store) = store();
        for id in ["../evil", "a/b", "", ".", "окно", &"x".repeat(65)] {
            assert!(store.open(request(id, Mode::Live, json!({}))).is_err(), "{id}");
        }
    }

    #[tokio::test]
    async fn submissions_queue_until_delivered() {
        let (_dir, store) = store();
        store.open(request("w", Mode::Live, json!({}))).unwrap();
        store.user_patch("w", json!({"a": 1}), None).unwrap();
        store.submit("w", json!({"action": "first"})).unwrap();
        store.user_patch("w", json!({"b": 2}), None).unwrap();
        store.submit("w", json!({"action": "second"})).unwrap();
        store.close("w").unwrap();

        for (action, path) in [("first", "/a"), ("second", "/b")] {
            let Outcome::Submitted(s) = store.wait("w").await.unwrap() else { panic!("ожидалась отправка") };
            assert_eq!(s.payload["action"], action);
            assert_eq!(s.diff.iter().map(|c| c.path.as_str()).collect::<Vec<_>>(), [path]);
        }
        assert!(matches!(store.wait("w").await.unwrap(), Outcome::Closed(_)));
    }

    #[tokio::test]
    async fn presence_follows_the_agent() {
        let (_dir, store) = store();
        store.open(request("w", Mode::Live, json!({}))).unwrap();
        let is = |listening, delivered| assert_eq!(store.presence("w"), Presence { listening, delivered });

        store.submit("w", Value::Null).unwrap();
        is(false, false);
        store.wait("w").await.unwrap();
        is(false, true);
        {
            let mut waiting = std::pin::pin!(store.wait("w"));
            assert!(waiting.as_mut().now_or_never().is_none());
            is(true, false);
        }
        // Ожидание оборвалось без ответа.
        is(false, false);
        store.submit("w", Value::Null).unwrap();
        store.read("w").unwrap();
        is(false, true);
    }

    #[tokio::test]
    async fn a_listened_window_cannot_be_taken_by_another_agent() {
        let (_dir, store) = store();
        let by = |name: &str, project: &str| OpenRequest {
            agent: Some(Agent { name: name.into(), project: project.into(), task: None }),
            ..request("board", Mode::Live, json!({}))
        };
        store.open(by("Claude Code", "shop")).unwrap();
        {
            let mut waiting = std::pin::pin!(store.wait("board"));
            assert!(waiting.as_mut().now_or_never().is_none());
            assert!(store.open(by("Claude Code", "blog")).unwrap_err().contains("Claude Code, shop"));
            assert!(store.open(by("Claude Code", "shop")).is_ok());
            // Пользователь открывает окно из меню: хозяин прежний.
            store.open(request("board", Mode::Live, json!({}))).unwrap();
        }
        assert_eq!(store.get("board").unwrap().agent.unwrap().project, "shop");
        assert_eq!(store.open(by("Codex", "blog")).unwrap().0.agent.unwrap().name, "Codex");
    }

    #[test]
    fn closing_a_submitted_dialog_keeps_its_status() {
        let (_dir, store) = store();
        store.open(request("d", Mode::Dialog, json!({}))).unwrap();
        store.submit("d", Value::Null).unwrap();
        assert!(store.submit("d", Value::Null).is_err());
        assert_eq!(store.close("d").unwrap().status, Status::Submitted);
        store.open(request("c", Mode::Dialog, json!({}))).unwrap();
        assert_eq!(store.close("c").unwrap().status, Status::Cancelled);
    }
}
