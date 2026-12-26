import { useCallback, useEffect, useMemo, useRef } from "react";

import type { Json, JsonObject } from "../json.ts";
import type { Theme } from "../model.ts";
import { buildDocument, readTokens } from "./document.ts";

type SandboxMessage =
  | { type: "ready" }
  | { type: "patch"; seq: number; patch: JsonObject }
  | { type: "submit"; payload: Json }
  | { type: "submitDefault" }
  | { type: "close" };

interface Props {
  html: string;
  state: JsonObject;
  theme: Theme;
  onPatch(patch: JsonObject): void;
  onSubmit(payload: Json): void;
  onSubmitDefault(): void;
  onClose(): void;
}

export function HtmlSandbox(props: Props) {
  const { html, state, theme } = props;
  const frame = useRef<HTMLIFrameElement>(null);
  const latest = useRef(props);
  latest.current = props;
  const acked = useRef(0);

  // Документ зависит только от html: новое состояние и тема приходят сообщениями, без перезагрузки.
  const srcDoc = useMemo(() => {
    const now = latest.current;
    return buildDocument(html, now.state, now.theme, readTokens());
  }, [html]);

  const push = useCallback(() => {
    const { state, theme } = latest.current;
    const message = { surface: 1, state, theme, tokens: readTokens(), acked: acked.current };
    // У песочницы непрозрачный origin, адресовать её точнее, чем "*", нельзя.
    frame.current?.contentWindow?.postMessage(message, "*");
  }, []);

  useEffect(push, [push, state, theme]);

  useEffect(() => {
    const onMessage = (event: MessageEvent) => {
      if (event.source !== frame.current?.contentWindow || event.data?.surface !== 1) return;
      const message = event.data as SandboxMessage;
      const { onPatch, onSubmit, onSubmitDefault, onClose } = latest.current;
      switch (message.type) {
        case "ready":
          acked.current = 0;
          return push();
        case "patch":
          acked.current = message.seq;
          return onPatch(message.patch);
        case "submit":
          return onSubmit(message.payload);
        case "submitDefault":
          return onSubmitDefault();
        case "close":
          return onClose();
      }
    };
    window.addEventListener("message", onMessage);
    return () => window.removeEventListener("message", onMessage);
  }, [push]);

  return <iframe ref={frame} className="sandbox" title="Содержимое окна" sandbox="allow-scripts" srcDoc={srcDoc} />;
}
