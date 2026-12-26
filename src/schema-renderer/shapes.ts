import { isObject, type Json, type JsonObject } from "../json.ts";

/** Логическая ширина холста. Координаты не зависят от размера окна, и агенту их легко считать. */
export const WIDTH = 1000;
export const FONT = 20;
const CHAR = FONT * 0.56;
const LINE = FONT * 1.25;

export const COLORS = ["text", "accent", "success", "warning", "danger"] as const;
export type Color = (typeof COLORS)[number];

type Base = { color?: Color };
export type Pen = Base & { type: "pen"; points: number[] };
/** `from` и `to`: id фигур, на которых лежат концы. */
export type Line = Base & { type: "line" | "arrow"; x1: number; y1: number; x2: number; y2: number; from?: string; to?: string };
export type Box = Base & { type: "rect" | "ellipse"; x: number; y: number; w: number; h: number; label?: string };
export type Label = Base & { type: "text"; x: number; y: number; text: string };
export type Shape = Pen | Line | Box | Label;
export type Shapes = Record<string, Shape>;
/** Новое значение фигуры или `null`, если она удалена. */
export type Change = Record<string, Shape | null>;

const REQUIRED: Record<Shape["type"], string[]> = {
  pen: [],
  line: ["x1", "y1", "x2", "y2"],
  arrow: ["x1", "y1", "x2", "y2"],
  rect: ["x", "y", "w", "h"],
  ellipse: ["x", "y", "w", "h"],
  text: ["x", "y"],
};

/** Фигуры мог прислать агент, поэтому неполные молча пропускаем, а не роняем окно. */
export function parseShapes(value: Json | undefined): Shapes {
  const raw = isObject(value) && isObject(value.shapes) ? value.shapes : {};
  return Object.fromEntries(
    Object.entries(raw).filter(([, s]) => {
      if (!isObject(s) || typeof s.type !== "string" || !Object.hasOwn(REQUIRED, s.type)) return false;
      if (s.type === "pen" && !(Array.isArray(s.points) && s.points.length >= 4 && s.points.every(Number.isFinite))) return false;
      if (s.type === "text" && typeof s.text !== "string") return false;
      return REQUIRED[s.type as Shape["type"]].every((key) => Number.isFinite(s[key]));
    }),
  ) as Shapes;
}

export const colorVar = (color?: Color) => `var(--${COLORS.includes(color!) ? color : "text"})`;

export function wrap(text: string, width: number): string[] {
  const limit = Math.max(3, Math.floor(width / CHAR));
  return text.split("\n").flatMap((paragraph) => {
    const lines = [""];
    for (const word of paragraph.split(" ")) {
      const last = lines[lines.length - 1];
      if (last && last.length + 1 + word.length > limit) lines.push(word);
      else lines[lines.length - 1] = last ? `${last} ${word}` : word;
    }
    return lines;
  });
}

export function textLines(shape: Label | Box): { x: number; y: number; text: string }[] {
  if (shape.type === "text") return shape.text.split("\n").map((text, i) => ({ x: shape.x, y: shape.y + FONT + i * LINE, text }));
  const lines = wrap(shape.label ?? "", shape.w - 16);
  const top = shape.y + shape.h / 2 - ((lines.length - 1) * LINE) / 2 + FONT * 0.35;
  return lines.map((text, i) => ({ x: shape.x + shape.w / 2, y: top + i * LINE, text }));
}

export function bounds(shape: Shape): { x: number; y: number; w: number; h: number } {
  if ("w" in shape) return shape;
  if (shape.type === "text") {
    const lines = shape.text.split("\n");
    return { x: shape.x, y: shape.y, w: Math.max(...lines.map((l) => l.length)) * CHAR, h: lines.length * LINE };
  }
  const points = shape.type === "pen" ? shape.points : [shape.x1, shape.y1, shape.x2, shape.y2];
  const xs = points.filter((_, i) => i % 2 === 0);
  const ys = points.filter((_, i) => i % 2 === 1);
  const [x, y] = [Math.min(...xs), Math.min(...ys)];
  return { x, y, w: Math.max(...xs) - x, h: Math.max(...ys) - y };
}

/** Верхняя фигура, на которую попадает конец линии. */
export function shapeAt(shapes: Shapes, x: number, y: number): string | undefined {
  const slack = 10;
  return Object.entries(shapes).findLast(([, shape]) => {
    if (shape.type === "pen" || shape.type === "line" || shape.type === "arrow") return false;
    const b = bounds(shape);
    return x >= b.x - slack && x <= b.x + b.w + slack && y >= b.y - slack && y <= b.y + b.h + slack;
  })?.[0];
}

export function attach(line: Line, shapes: Shapes): Line {
  const { from: _from, to: _to, ...rest } = line;
  const from = shapeAt(shapes, line.x1, line.y1);
  const to = shapeAt(shapes, line.x2, line.y2);
  return { ...rest, ...(from && { from }), ...(to && to !== from && { to }) };
}

function shifted(shape: Shape, dx: number, dy: number): Shape {
  switch (shape.type) {
    case "pen": return { ...shape, points: shape.points.map((v, i) => v + (i % 2 ? dy : dx)) };
    case "line":
    case "arrow": return { ...shape, x1: shape.x1 + dx, y1: shape.y1 + dy, x2: shape.x2 + dx, y2: shape.y2 + dy };
    default: return { ...shape, x: shape.x + dx, y: shape.y + dy };
  }
}

/** Перемещает фигуру и тянет за ней концы привязанных стрелок. */
export function move(shapes: Shapes, id: string, dx: number, dy: number): Change {
  const target = shifted(shapes[id], dx, dy);
  const change: Change = { [id]: target.type === "line" || target.type === "arrow" ? attach(target, shapes) : target };
  for (const [key, s] of Object.entries(shapes)) {
    if (key === id || (s.type !== "line" && s.type !== "arrow")) continue;
    if (s.from !== id && s.to !== id) continue;
    change[key] = {
      ...s,
      ...(s.from === id && { x1: s.x1 + dx, y1: s.y1 + dy }),
      ...(s.to === id && { x2: s.x2 + dx, y2: s.y2 + dy }),
    };
  }
  return change;
}

export function remove(shapes: Shapes, id: string): Change {
  const change: Change = { [id]: null };
  for (const [key, s] of Object.entries(shapes)) {
    if (key === id || (s.type !== "line" && s.type !== "arrow") || (s.from !== id && s.to !== id)) continue;
    const { from, to, ...rest } = s;
    change[key] = { ...rest, ...(from && from !== id && { from }), ...(to && to !== id && { to }) };
  }
  return change;
}

export function applyChange(shapes: Shapes, change: Change): Shapes {
  const next = { ...shapes };
  for (const [id, shape] of Object.entries(change)) {
    if (shape) next[id] = shape;
    else delete next[id];
  }
  return next;
}

/** Обратное изменение для отмены. */
export const inverse = (shapes: Shapes, change: Change): Change =>
  Object.fromEntries(Object.keys(change).map((id) => [id, shapes[id] ?? null]));

/** Патч для state: исчезнувшие поля нужно явно обнулить, иначе слияние их сохранит. */
export function toPatch(shapes: Shapes, change: Change): JsonObject {
  const patch: JsonObject = {};
  for (const [id, shape] of Object.entries(change)) {
    const gone = shape && shapes[id] ? Object.keys(shapes[id]).filter((key) => !(key in shape)) : [];
    patch[id] = shape && ({ ...rounded(shape), ...Object.fromEntries(gone.map((key) => [key, null])) } as JsonObject);
  }
  return { shapes: patch };
}

function rounded(shape: Shape): Shape {
  return Object.fromEntries(
    Object.entries(shape).map(([key, v]) => [
      key,
      typeof v === "number" ? Math.round(v) : Array.isArray(v) ? v.map(Math.round) : v,
    ]),
  ) as Shape;
}

/**
 * Прореживание штриха (Рамер — Дуглас — Пекер). Мышь даёт сотни точек,
 * а агенту каждая стоит токенов; на глаз разницы нет.
 */
export function simplify(points: number[], tolerance = 1.5): number[] {
  const count = points.length / 2;
  if (count < 3) return points;
  const keep = new Set([0, count - 1]);
  const stack: [number, number][] = [[0, count - 1]];
  for (let range = stack.pop(); range; range = stack.pop()) {
    const [a, b] = range;
    const [ax, ay] = [points[a * 2], points[a * 2 + 1]];
    const [dx, dy] = [points[b * 2] - ax, points[b * 2 + 1] - ay];
    const length = Math.hypot(dx, dy);
    let [worst, at] = [tolerance, -1];
    for (let i = a + 1; i < b; i++) {
      const [px, py] = [points[i * 2] - ax, points[i * 2 + 1] - ay];
      const distance = length ? Math.abs(px * dy - py * dx) / length : Math.hypot(px, py);
      if (distance > worst) [worst, at] = [distance, i];
    }
    if (at > 0) {
      keep.add(at);
      stack.push([a, at], [at, b]);
    }
  }
  return [...keep].sort((a, b) => a - b).flatMap((i) => [points[i * 2], points[i * 2 + 1]]);
}

/** Плавная кривая через середины отрезков. */
export function penPath(p: number[]): string {
  let d = `M${p[0]} ${p[1]}`;
  for (let i = 2; i < p.length - 2; i += 2) d += `Q${p[i]} ${p[i + 1]} ${(p[i] + p[i + 2]) / 2} ${(p[i + 1] + p[i + 3]) / 2}`;
  return `${d}L${p[p.length - 2]} ${p[p.length - 1]}`;
}

export function arrowHead({ x1, y1, x2, y2 }: Line): string {
  const angle = Math.atan2(y2 - y1, x2 - x1);
  const size = Math.min(16, Math.hypot(x2 - x1, y2 - y1) / 2);
  const wing = (turn: number) => `${x2 - size * Math.cos(angle + turn)} ${y2 - size * Math.sin(angle + turn)}`;
  return `M${wing(0.5)}L${x2} ${y2}L${wing(-0.5)}`;
}
