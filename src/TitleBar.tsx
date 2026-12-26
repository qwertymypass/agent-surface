import { useEffect, useState } from "react";

import type { Snapshot } from "./connection.ts";

const SENT_MS = 1800;

interface Props {
  view: Snapshot;
  canSubmit: boolean;
  onSubmit(): void;
  onToggleTheme(): void;
}

function syncStatus({ link, saving }: Snapshot): [tone: string, label: string] {
  if (link === "offline") return ["danger", "Нет связи"];
  if (link === "connecting") return ["neutral", "Подключение"];
  return saving ? ["warning", "Сохраняется"] : ["success", "Синхронизировано"];
}

export function TitleBar({ view, canSubmit, onSubmit, onToggleTheme }: Props) {
  const [tone, label] = syncStatus(view);
  const [sent, setSent] = useState<string | null>(null);

  useEffect(() => {
    if (view.submissions === 0) return;
    // Итог фиксируем в момент отправки: дальнейшие правки его уже не меняют.
    setSent(view.unheard ? "Сохранено" : "Отправлено");
    const timer = setTimeout(() => setSent(null), SENT_MS);
    return () => clearTimeout(timer);
  }, [view.submissions]);

  const nextTheme = view.theme === "dark" ? "Светлая тема" : "Тёмная тема";
  return (
    <header className="titlebar" data-tauri-drag-region>
      <h1 className="titlebar-title" data-tauri-drag-region>
        {view.window?.title ?? ""}
      </h1>
      <span className="sync" title={label}>
        <i className="sync-dot" data-tone={tone} />
        <span className="sync-label" role="status">
          {label}
        </span>
      </span>
      <button type="button" className="icon-button" onClick={onToggleTheme} title={nextTheme} aria-label={nextTheme}>
        <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
          <circle cx="8" cy="8" r="6" fill="none" stroke="currentColor" strokeWidth="1.5" />
          <path d="M8 2a6 6 0 0 1 0 12z" fill="currentColor" />
        </svg>
      </button>
      <button type="button" className="send" disabled={!canSubmit} onClick={onSubmit}>
        {sent ?? (
          <>
            Отправить <span className="send-target">агенту</span> <kbd>⌘↵</kbd>
          </>
        )}
      </button>
    </header>
  );
}
