import { useEffect, useLayoutEffect, useSyncExternalStore } from "react";

import type { Connection } from "./connection.ts";
import { HtmlSandbox } from "./html-sandbox/HtmlSandbox.tsx";
import type { Json } from "./json.ts";
import { SchemaRenderer } from "./schema-renderer/SchemaRenderer.tsx";
import { TitleBar } from "./TitleBar.tsx";

/** То, что получает агент, когда пользователь нажал общую кнопку отправки. */
const DEFAULT_PAYLOAD: Json = { action: "submit" };

export function App({ connection }: { connection: Connection }) {
  const view = useSyncExternalStore(connection.subscribe, connection.getSnapshot);
  const { window: win, theme, link, error } = view;
  const open = win?.status === "open";
  const submitDefault = () => connection.submit(DEFAULT_PAYLOAD);

  // До отрисовки: песочница читает токены темы из уже обновлённого документа.
  useLayoutEffect(() => {
    document.documentElement.dataset.theme = theme;
  }, [theme]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.isComposing || event.repeat) return;
      if (event.key === "Enter" && event.metaKey) {
        event.preventDefault();
        connection.submit(DEFAULT_PAYLOAD);
      } else if (event.key === "Escape") {
        event.preventDefault();
        connection.close();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [connection]);

  return (
    <div className="window">
      <TitleBar
        view={view}
        canSubmit={open === true && link === "online"}
        onSubmit={submitDefault}
        onToggleTheme={() => connection.setTheme(theme === "dark" ? "light" : "dark")}
      />
      {error && (
        <div className="notice" role="alert">
          {error}
        </div>
      )}
      {view.unheard && open && (
        <div className="notice" role="status">
          {win.agent
            ? `Ответ сохранён, но ${win.agent.name} (${win.agent.project}) сейчас не слушает. Напишите ему в чат: `
            : "Ответ сохранён, но к окну не подключён агент. Напишите любому: "}
          «посмотри окно „{win.title}“».
        </div>
      )}
      {!win ? (
        <p className="placeholder">
          {link === "offline" ? "Нет связи с Agent Surface. Подключаемся снова…" : "Загружаем окно…"}
        </p>
      ) : win.spec.kind === "html" ? (
        <HtmlSandbox
          html={win.spec.html}
          state={win.state}
          theme={theme}
          onPatch={connection.edit}
          onSubmit={connection.submit}
          onSubmitDefault={submitDefault}
          onClose={connection.close}
        />
      ) : (
        <main className="content">
          <SchemaRenderer
            root={win.spec.root}
            state={win.state}
            disabled={!open}
            onPatch={connection.edit}
            onAction={connection.submit}
            onImage={connection.sendImage}
            beforeSubmit={connection.beforeSubmit}
          />
        </main>
      )}
    </div>
  );
}
