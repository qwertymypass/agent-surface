import { useEffect, useState } from "react";

import type { Snapshot } from "./connection.ts";

const SENT_MS = 1800;

interface Props {
  view: Snapshot;
  canSubmit: boolean;
  onSubmit(): void;
  onToggleTheme(): void;
}

type Status = [tone: string, label: string];

function agentStatus({ link, presence, window: win }: Snapshot): Status {
  if (link === "offline") return ["danger", "нет связи"];
  if (link === "connecting") return ["idle", "подключение"];
  if (presence.listening) return ["success", "слушает"];
  if (presence.delivered) return ["accent", "получил ответ"];
  return ["idle", win?.agent ? "не слушает" : "не подключён"];
}

const HINTS: Record<string, string> = {
  слушает: "Агент ждёт: нажмите ⌘↵, и он сразу получит ответ",
  "получил ответ": "Агент забрал последний ответ и пока не ждёт следующего",
  "не слушает": "Ответ сохранится, но агент узнает о нём, только когда вернётся к окну или вы напишете ему в чат",
  "не подключён": "Это окно открыли вы. Попросите любого агента посмотреть его",
};

export function TitleBar({ view, canSubmit, onSubmit, onToggleTheme }: Props) {
  const [tone, label] = agentStatus(view);
  const agent = view.window?.agent;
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
      <div className="titlebar-text" data-tauri-drag-region>
        <h1 className="titlebar-title" data-tauri-drag-region>
          {view.window?.title ?? ""}
        </h1>
        <p className="agent" title={HINTS[label]}>
          <span className="agent-name">
            {agent ? `${agent.name}, ${agent.project}` : "Агент"}
            {agent?.task && <span className="agent-task">: {agent.task}</span>}
          </span>
          <span className="agent-status" data-tone={tone} role="status">
            {label}
          </span>
        </p>
      </div>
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
