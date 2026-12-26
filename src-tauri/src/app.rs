//! Desktop-оболочка: нативные окна, меню и иконка в menu bar.

use std::{
    io::ErrorKind,
    net::TcpListener,
    process::Command,
    sync::Arc,
    thread,
    time::Duration,
};

use tauri::{
    menu::{Menu, MenuBuilder, MenuItemBuilder, PredefinedMenuItem, SubmenuBuilder},
    tray::TrayIconBuilder,
    webview::{Color, NewWindowResponse},
    ActivationPolicy, AppHandle, LogicalPosition, Manager, PhysicalPosition, RunEvent, TitleBarStyle,
    Url, WebviewUrl, WebviewWindowBuilder, WindowEvent, Wry,
};
use tokio::sync::broadcast::error::RecvError;

use crate::{
    cli, server,
    store::{Event, Mode, OpenRequest, Size, Status, Store, Theme, Window},
    windows::{Surface, WindowHost},
};

const TRAY: &str = "tray";
const TRAY_WINDOWS: usize = 12;
/// Сдвиг каждого следующего окна, чтобы они не ложились точно друг на друга.
const CASCADE: i32 = 28;

struct TauriHost {
    app: AppHandle,
    store: Arc<Store>,
    port: u16,
}

impl WindowHost for TauriHost {
    fn show(&self, window: &Window) -> Result<(), String> {
        let result = self.present(window).map_err(|e| e.to_string());
        refresh_tray(&self.app, &self.store);
        result
    }

    fn retitle(&self, window: &Window) {
        if let Some(native) = self.app.get_webview_window(&window.id) {
            let _ = native.set_title(&label(window));
        }
        refresh_tray(&self.app, &self.store);
    }

    fn close(&self, id: &str) {
        if let Some(window) = self.app.get_webview_window(id) {
            // destroy не порождает CloseRequested: статус в store уже выставлен.
            let _ = window.destroy();
        }
        // Метка освобождается асинхронно, а агент может сразу открыть окно с тем же id.
        for _ in 0..100 {
            if self.app.get_webview_window(id).is_none() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        refresh_tray(&self.app, &self.store);
    }
}

impl TauriHost {
    fn present(&self, window: &Window) -> tauri::Result<()> {
        if let Some(existing) = self.app.get_webview_window(&window.id) {
            existing.set_title(&label(window))?;
            existing.unminimize()?;
            existing.show()?;
            return existing.set_focus();
        }

        let theme = self.store.theme();
        let size = window.size.unwrap_or(match window.mode {
            Mode::Dialog => Size { width: 520.0, height: 600.0 },
            Mode::Live => Size { width: 880.0, height: 680.0 },
        });
        let theme_name = match theme {
            Theme::Dark => "dark",
            Theme::Light => "light",
        };
        let url = format!("index.html?window={}&port={}&theme={theme_name}", window.id, self.port);
        let others = self.app.webview_windows().len() as i32;

        let built = WebviewWindowBuilder::new(&self.app, &window.id, WebviewUrl::App(url.into()))
            .title(label(window))
            .inner_size(size.width, size.height)
            .min_inner_size(320.0, 240.0)
            .center()
            .title_bar_style(TitleBarStyle::Overlay)
            .hidden_title(true)
            .traffic_light_position(LogicalPosition::new(16.0, 24.0))
            // Совпадает с --bg в theme.css, чтобы окно не мигало при загрузке.
            .background_color(match theme {
                Theme::Dark => Color(28, 30, 34, 255),
                Theme::Light => Color(246, 247, 249, 255),
            })
            // Иначе Tauri перехватывает drag-and-drop внутри html-окон.
            .disable_drag_drop_handler()
            .on_navigation(allowed_navigation)
            .on_new_window(|url, _| {
                open_in_browser(&url);
                NewWindowResponse::Deny
            })
            .build()?;

        if others > 0 {
            let shift = (others % 8) * CASCADE;
            let at = built.outer_position()?;
            built.set_position(PhysicalPosition::new(at.x + shift, at.y + shift))?;
        }

        let (id, store, app) = (window.id.clone(), self.store.clone(), self.app.clone());
        built.on_window_event(move |event| {
            if let WindowEvent::CloseRequested { .. } = event {
                let _ = store.close(&id);
                refresh_tray(&app, &store);
            }
        });
        built.set_focus()
    }
}

/// Подпись в меню иконки и в Mission Control: там окна разных агентов стоят рядом.
fn label(window: &Window) -> String {
    match &window.agent {
        Some(agent) => format!("{} — {agent}", window.title),
        None => window.title.clone(),
    }
}

/// Окно показывает только вшитый интерфейс. Сюда же попадают переходы внутри iframe,
/// так что html-окно не может увести себя на внешний адрес вместе с данными.
fn allowed_navigation(url: &Url) -> bool {
    match url.scheme() {
        "tauri" | "about" => true,
        "http" => cfg!(debug_assertions) && url.host_str() == Some("localhost") && url.port() == Some(1420),
        _ => false,
    }
}

/// Ссылки из markdown открываем в обычном браузере.
fn open_in_browser(url: &Url) {
    if matches!(url.scheme(), "http" | "https") {
        let _ = Command::new("/usr/bin/open").arg(url.as_str()).spawn();
    }
}

pub fn run() {
    let port = cli::port();
    // Порт занимаем до запуска Tauri, чтобы второй экземпляр не успел ничего показать.
    let listener = match TcpListener::bind(("127.0.0.1", port)) {
        Ok(listener) => listener,
        Err(error) => {
            let reason = match error.kind() {
                ErrorKind::AddrInUse => format!(
                    "Порт {port} занят. Возможно, Agent Surface уже запущен: проверьте иконку в menu bar."
                ),
                _ => format!("Не удалось открыть порт {port}: {error}"),
            };
            fail(&reason);
        }
    };
    let store = match Store::load(cli::home()) {
        Ok(store) => Arc::new(store),
        Err(error) => fail(&format!("Не удалось открыть {}: {error}", cli::home().display())),
    };

    let setup_store = store.clone();
    let app = tauri::Builder::default()
        .menu(app_menu)
        .on_menu_event(|app, event| {
            if event.id() == "close-all" {
                for window in app.webview_windows().into_values() {
                    let _ = window.close();
                }
            }
        })
        .setup(move |app| {
            app.set_activation_policy(ActivationPolicy::Accessory);
            let host = TauriHost { app: app.handle().clone(), store: setup_store.clone(), port };
            let surface = Arc::new(Surface::new(setup_store.clone(), Arc::new(host), port));
            tray(app.handle(), surface.clone())?;
            let (handle, store) = (app.handle().clone(), setup_store.clone());
            tauri::async_runtime::spawn(async move {
                let mut events = store.subscribe();
                loop {
                    match events.recv().await {
                        Ok(Event::Presence { .. }) | Err(RecvError::Lagged(_)) => refresh_tray(&handle, &store),
                        Ok(_) => {}
                        Err(RecvError::Closed) => return,
                    }
                }
            });
            tauri::async_runtime::spawn(async move {
                surface.restore().await;
                if let Err(error) = server::serve(listener, surface).await {
                    eprintln!("agent-surface: сервер остановился: {error}");
                }
            });
            Ok(())
        })
        .build(tauri::generate_context!());
    let app = match app {
        Ok(app) => app,
        Err(error) => fail(&format!("Не удалось запустить приложение: {error}")),
    };

    app.run(move |_, event| match event {
        // Без кода выход запрашивает закрытие последнего окна: демон должен жить дальше.
        RunEvent::ExitRequested { code: None, api, .. } => api.prevent_exit(),
        RunEvent::Exit => store.flush(),
        _ => {}
    });
}

/// Приложение без Dock и терминала иначе умерло бы молча.
fn fail(message: &str) -> ! {
    eprintln!("agent-surface: {message}");
    let script = "on run argv\ndisplay alert \"Agent Surface\" message (item 1 of argv)\nend run";
    let _ = Command::new("/usr/bin/osascript").args(["-e", script, message]).status();
    std::process::exit(1)
}

/// Меню нужно ради ⌘C/⌘V/⌘Z в полях ввода и ⌘W. ⌘Q закрывает окна, но не демона.
fn app_menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let close_all = MenuItemBuilder::with_id("close-all", "Закрыть все окна").accelerator("Cmd+Q").build(app)?;
    let main = SubmenuBuilder::new(app, "Agent Surface").item(&close_all).build()?;
    let edit = SubmenuBuilder::new(app, "Правка")
        .undo()
        .redo()
        .separator()
        .cut()
        .copy()
        .paste()
        .select_all()
        .build()?;
    let window = SubmenuBuilder::new(app, "Окно").minimize().close_window().build()?;
    MenuBuilder::new(app).items(&[&main, &edit, &window]).build()
}

fn tray(app: &AppHandle, surface: Arc<Surface>) -> tauri::Result<()> {
    let port = surface.port;
    TrayIconBuilder::with_id(TRAY)
        .icon_templated(tauri::include_image!("icons/tray.png"))
        .tooltip("Agent Surface")
        .menu(&tray_menu(app, &surface.store)?)
        .on_menu_event(move |app, event| match event.id().as_ref() {
            "quit" => app.exit(0),
            "canvas" => {
                let surface = surface.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(error) = surface.open(new_canvas()).await {
                        eprintln!("agent-surface: {error}");
                    }
                });
            }
            "copy" => copy(&format!("http://127.0.0.1:{port}/mcp")),
            id => {
                let Some(id) = id.strip_prefix("open:").map(str::to_owned) else { return };
                let surface = surface.clone();
                tauri::async_runtime::spawn(async move {
                    let request = OpenRequest {
                        id: Some(id),
                        title: None,
                        mode: None,
                        agent: None,
                        size: None,
                        spec: None,
                        state: None,
                    };
                    if let Err(error) = surface.open(request).await {
                        eprintln!("agent-surface: {error}");
                    }
                });
            }
        })
        .build(app)?;
    Ok(())
}

/// Холст, который пользователь открывает сам; агент найдёт его через list_windows.
fn new_canvas() -> OpenRequest {
    let now = chrono::Local::now();
    OpenRequest {
        id: Some(format!("canvas-{}", now.format("%Y%m%d-%H%M%S"))),
        title: Some(format!("Холст {}", now.format("%d.%m %H:%M"))),
        mode: Some(Mode::Live),
        agent: None,
        size: Some(Size { width: 960.0, height: 720.0 }),
        spec: Some(serde_json::json!({"kind": "schema", "root": {"type": "canvas", "bind": "canvas"}})),
        state: None,
    }
}

fn tray_menu(app: &AppHandle, store: &Store) -> tauri::Result<Menu<Wry>> {
    let mut menu = MenuBuilder::new(app);
    let windows = store.list();
    if windows.is_empty() {
        menu = menu.item(&MenuItemBuilder::new("Окон пока нет").enabled(false).build(app)?);
    }
    for window in windows.iter().take(TRAY_WINDOWS) {
        let mark = if window.status == Status::Open { "● " } else { "    " };
        let listening = if store.presence(&window.id).listening { " (слушает)" } else { "" };
        menu = menu.text(format!("open:{}", window.id), format!("{mark}{}{listening}", label(window)));
    }
    menu.item(&PredefinedMenuItem::separator(app)?)
        .text("canvas", "Новый холст")
        .text("copy", "Скопировать адрес MCP")
        .text("quit", "Завершить Agent Surface")
        .build()
}

fn refresh_tray(app: &AppHandle, store: &Arc<Store>) {
    let (handle, store) = (app.clone(), store.clone());
    let _ = app.run_on_main_thread(move || {
        if let (Some(tray), Ok(menu)) = (handle.tray_by_id(TRAY), tray_menu(&handle, &store)) {
            let _ = tray.set_menu(Some(menu));
        }
    });
}

fn copy(text: &str) {
    use std::{io::Write, process::Stdio};
    if let Ok(mut child) = Command::new("/usr/bin/pbcopy").stdin(Stdio::piped()).spawn() {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(text.as_bytes());
        }
        let _ = child.wait();
    }
}
