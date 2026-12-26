import type { JsonObject } from "../json.ts";
import type { Theme } from "../model.ts";
import sdk from "./sdk.js?raw";

/** Контракт с html-окнами: эти переменные доступны агентам, имена не меняем. */
const TOKENS = [
  "--bg", "--surface", "--surface-2", "--border", "--text", "--text-2", "--text-3",
  "--accent", "--on-accent", "--success", "--warning", "--danger",
  "--series-1", "--series-2", "--series-3", "--series-4", "--series-5", "--series-6",
  "--radius", "--font", "--mono",
];

// Сети нет совсем: данные из окна могут уйти только агенту.
const CSP =
  "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; media-src data: blob:; form-action 'none'";

const BASE_CSS = `
*, *::before, *::after { box-sizing: border-box; }
body { margin: 0; padding: 20px; background: var(--bg); color: var(--text); font: 14px/1.5 var(--font); -webkit-font-smoothing: antialiased; }
button, input, select, textarea { font: inherit; color: inherit; }`;

export function readTokens(): Record<string, string> {
  const style = getComputedStyle(document.documentElement);
  return Object.fromEntries(TOKENS.map((name) => [name, style.getPropertyValue(name).trim()]));
}

/** `html` может быть и фрагментом, и целым документом: парсер сам сольёт повторные html/head/body. */
export function buildDocument(html: string, state: JsonObject, theme: Theme, tokens: Record<string, string>): string {
  const vars = Object.entries(tokens).map(([name, value]) => `${name}:${value}`).join(";");
  // «<» экранируем, чтобы строка "</script>" в данных не закрыла тег.
  const boot = JSON.stringify(state).replaceAll("<", "\\u003c");
  return `<!doctype html><html data-theme="${theme}"><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="${CSP}"><style>:root{color-scheme:light dark;${vars}}[data-theme=dark]{color-scheme:dark}[data-theme=light]{color-scheme:light}${BASE_CSS}</style><script type="application/json" id="surface-boot">${boot}</script><script>${sdk}</script>${html}`;
}
