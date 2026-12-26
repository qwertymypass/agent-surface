import { createContext, useContext } from "react";

import { patchFor, read, type Json, type JsonObject } from "../json.ts";

export interface Surface {
  state: JsonObject;
  disabled: boolean;
  onPatch(patch: JsonObject): void;
  onAction(payload: Json): void;
  /** Картинка компонента в base64 PNG, агент получит путь к файлу. */
  onImage(bind: string, png: string): void;
  /** Отправка дождётся `task`. Возвращает отписку. */
  beforeSubmit(task: () => Promise<void>): () => void;
}

export const SurfaceContext = createContext<Surface | null>(null);

export function useSurface(): Surface {
  const surface = useContext(SurfaceContext);
  if (!surface) throw new Error("компонент отрисован вне SchemaRenderer");
  return surface;
}

/** Двусторонняя привязка к `state[bind]`. */
export function useBind(bind: string): [Json | undefined, (value: Json) => void] {
  const { state, onPatch } = useSurface();
  return [read(state, bind), (value) => onPatch(patchFor(bind, value))];
}

/** Для компонентов отображения: живое значение из state, иначе литерал из spec. */
export function useLive<T>(bind: string | undefined, literal: T): Json | T {
  const { state } = useSurface();
  return (bind === undefined ? undefined : read(state, bind)) ?? literal;
}
