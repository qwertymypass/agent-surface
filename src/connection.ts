import type { Json, JsonObject } from "./json.ts";
import { WindowModel, type Presence, type ServerMessage, type Theme, type WindowInfo } from "./model.ts";

export type Link = "connecting" | "online" | "offline";

export interface Snapshot {
  link: Link;
  presence: Presence;
  window: WindowInfo | null;
  theme: Theme;
  /** Сколько отправок ушло агенту за время жизни страницы. */
  submissions: number;
  /** Последняя отправка сохранена, но агент её не ждал. */
  unheard: boolean;
  error: string | null;
}

const RETRY_MS = [200, 500, 1000, 2000];
/** Подготовка к отправке не должна её заблокировать. */
const PREPARE_MS = 1500;

/** Живая связь окна с демоном: переподключается сама и досылает накопленные правки. */
export class Connection {
  private readonly model = new WindowModel(crypto.randomUUID());
  private readonly url: string;
  private readonly listeners = new Set<() => void>();
  private readonly preparations = new Set<() => Promise<void>>();
  private socket: WebSocket | null = null;
  private attempt = 0;
  private snapshot: Snapshot;

  constructor(windowId: string, port: string, theme: Theme) {
    const query = new URLSearchParams({ window: windowId, client: this.model.client });
    this.url = `ws://127.0.0.1:${port}/ws?${query}`;
    this.snapshot = {
      link: "connecting",
      presence: { listening: false, delivered: false },
      window: null,
      theme,
      submissions: 0,
      unheard: false,
      error: null,
    };
    this.connect();
  }

  readonly subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  readonly getSnapshot = () => this.snapshot;

  readonly edit = (patch: JsonObject) => {
    const entry = this.model.edit(patch);
    if (!entry) return;
    this.send({ type: "patch", ...entry });
    this.publish({ unheard: false });
  };

  readonly submit = async (payload: Json) => {
    this.publish({ error: null });
    if (this.preparations.size > 0) {
      // Пауза даёт React отрисовать правку, сделанную тем же нажатием клавиши.
      await new Promise((resolve) => setTimeout(resolve));
      const ready = Promise.allSettled([...this.preparations].map((prepare) => prepare()));
      await Promise.race([ready, new Promise((resolve) => setTimeout(resolve, PREPARE_MS))]);
    }
    if (!this.send({ type: "submit", payload })) {
      this.publish({ error: "Нет связи с Agent Surface. Ответ не отправлен, попробуйте ещё раз." });
    }
  };

  readonly beforeSubmit = (prepare: () => Promise<void>) => {
    this.preparations.add(prepare);
    return () => void this.preparations.delete(prepare);
  };

  readonly sendImage = (bind: string, png: string) => void this.send({ type: "image", bind, png });

  readonly close = () => void this.send({ type: "close" });

  readonly setTheme = (theme: Theme) => {
    this.send({ type: "theme", theme });
    this.publish({ theme });
  };

  private connect() {
    const socket = new WebSocket(this.url);
    this.socket = socket;
    socket.onmessage = (event) => this.receive(JSON.parse(event.data as string) as ServerMessage);
    socket.onclose = () => {
      this.publish({ link: "offline" });
      const delay = RETRY_MS[Math.min(this.attempt++, RETRY_MS.length - 1)];
      setTimeout(() => this.connect(), delay);
    };
  }

  private receive(message: ServerMessage) {
    this.model.receive(message);
    switch (message.type) {
      case "snapshot":
        this.attempt = 0;
        for (const entry of this.model.pending) this.send({ type: "patch", ...entry });
        return this.publish({ link: "online", theme: message.theme, presence: message.presence });
      case "presence": {
        const { listening, delivered } = message;
        // Агент вернулся и сразу забирает отложенный ответ: предупреждение больше не нужно.
        const heard = listening || delivered ? { unheard: false } : {};
        return this.publish({ presence: { listening, delivered }, ...heard });
      }
      case "submitted":
        return this.publish({ submissions: this.snapshot.submissions + 1, unheard: !message.listening });
      case "theme":
        return this.publish({ theme: message.theme });
      case "error":
        return this.publish({ error: message.message });
      default:
        return this.publish({});
    }
  }

  private send(message: object): boolean {
    if (this.socket?.readyState !== WebSocket.OPEN) return false;
    this.socket.send(JSON.stringify(message));
    return true;
  }

  private publish(change: Partial<Snapshot>) {
    this.snapshot = {
      ...this.snapshot,
      window: this.model.window,
      ...change,
    };
    for (const listener of this.listeners) listener();
  }
}
