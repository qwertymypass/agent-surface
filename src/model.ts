import { merge, type Json, type JsonObject } from "./json.ts";
import type { Spec } from "./schema-renderer/types.ts";

export type Theme = "dark" | "light";
export type Mode = "live" | "dialog";
export type Status = "open" | "submitted" | "cancelled" | "closed";

/** Чьё это окно. */
export interface Agent {
  name: string;
  project: string;
  task?: string;
}

export interface Presence {
  /** Агент ждёт отправки прямо сейчас. */
  listening: boolean;
  /** Агент забрал последнюю отправку и ещё не вернулся ждать следующую. */
  delivered: boolean;
}

export interface WindowInfo {
  id: string;
  /** Пусто, если окно открыл сам пользователь. */
  agent?: Agent | null;
  title: string;
  mode: Mode;
  status: Status;
  spec: Spec;
  state: JsonObject;
}

export type ServerMessage =
  | { type: "snapshot"; revision: number; acked: number; theme: Theme; presence: Presence; window: WindowInfo }
  | {
      type: "update";
      revision: number;
      title?: string;
      agent?: Agent;
      spec?: Spec;
      patch?: JsonObject;
      origin?: { client: string; seq: number };
    }
  | { type: "submitted"; revision: number; listening: boolean }
  | { type: "closed"; revision: number }
  | ({ type: "presence" } & Presence)
  | { type: "theme"; theme: Theme }
  | { type: "error"; message: string };

export interface PendingPatch {
  seq: number;
  patch: JsonObject;
}

/**
 * Состояние окна на клиенте: подтверждённое сервером плюс ещё не подтверждённые правки.
 *
 * Правки всегда накладываются поверх серверного состояния, поэтому обновление от агента
 * не откатывает букву, набранную секунду назад, а порядок применения в итоге общий для всех.
 */
export class WindowModel {
  readonly client: string;
  window: WindowInfo | null = null;
  pending: PendingPatch[] = [];
  private confirmed: JsonObject = {};
  private seq = 0;

  constructor(client: string) {
    this.client = client;
  }

  edit(patch: JsonObject): PendingPatch | null {
    if (!this.window) return null;
    const entry = { seq: ++this.seq, patch };
    this.pending.push(entry);
    this.window = { ...this.window, state: merge(this.window.state, patch) as JsonObject };
    return entry;
  }

  receive(message: ServerMessage): void {
    if (message.type === "snapshot") {
      this.confirmed = message.window.state;
      this.pending = this.pending.filter((p) => p.seq > message.acked);
      this.window = { ...message.window, state: this.view() };
      return;
    }
    if (!this.window) return;
    if (message.type === "update") {
      const { title, agent, spec, patch, origin } = message;
      const next = { ...this.window };
      if (title !== undefined) next.title = title;
      if (agent !== undefined) next.agent = agent;
      if (spec !== undefined) next.spec = spec;
      if (patch !== undefined) {
        this.confirmed = merge(this.confirmed, patch) as JsonObject;
        if (origin?.client === this.client) {
          this.pending = this.pending.filter((p) => p.seq > origin.seq);
        }
        next.state = this.view();
      }
      this.window = next;
    } else if (message.type === "submitted" && this.window.mode === "dialog") {
      this.window = { ...this.window, status: "submitted" };
    } else if (message.type === "closed" && this.window.status === "open") {
      this.window = { ...this.window, status: "closed" };
    }
  }

  private view(): JsonObject {
    return this.pending.reduce<Json>((state, p) => merge(state, p.patch), this.confirmed) as JsonObject;
  }
}
