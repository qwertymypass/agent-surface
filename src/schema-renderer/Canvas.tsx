import { useCallback, useEffect, useRef, useState } from "react";

import { useBind, useSurface } from "./context.ts";
import {
  applyChange, arrowHead, attach, bounds, COLORS, colorVar, FONT, inverse, move, parseShapes, penPath, remove, simplify,
  textLines, toPatch, WIDTH, type Change, type Color, type Shape,
} from "./shapes.ts";
import type { CanvasNode } from "./types.ts";

type Tool = "select" | "pen" | "line" | "arrow" | "rect" | "ellipse" | "text" | "eraser";
type Point = { x: number; y: number };

const TOOLS: { tool: Tool; label: string; code: string; icon: string }[] = [
  { tool: "select", label: "Выбор", code: "KeyV", icon: "M4 2.5l8.5 5.2-3.8.9-1.9 3.6z" },
  { tool: "pen", label: "Перо", code: "KeyP", icon: "M2 11c2-7 4-7 4.500-3s2 4 3.500 0 2.500-3 4-1" },
  { tool: "line", label: "Линия", code: "KeyL", icon: "M3 13L13 3" },
  { tool: "arrow", label: "Стрелка", code: "KeyA", icon: "M3 13L13 3M7 3h6v6" },
  { tool: "rect", label: "Прямоугольник", code: "KeyR", icon: "M2.500 4h11v8h-11z" },
  { tool: "ellipse", label: "Эллипс", code: "KeyO", icon: "M8 3.500c3.300 0 6 2 6 4.500s-2.700 4.500-6 4.500-6-2-6-4.500 2.700-4.500 6-4.500z" },
  { tool: "text", label: "Текст", code: "KeyT", icon: "M3.500 5V3h9v2M8 3v10M6 13h4" },
  { tool: "eraser", label: "Ластик", code: "KeyE", icon: "M6 13L2.500 9.500l6.500-6.500 4.500 4.500L8 13zM5.500 6.500L10 11M6 13h7.500" },
];
const COLOR_LABEL: Record<Color, string> = {
  text: "Основной", accent: "Синий", success: "Зелёный", warning: "Жёлтый", danger: "Красный",
};
/** Меньше этого считаем случайным кликом, а не фигурой. */
const MIN_SIZE = 8;
const EXPORT_SCALE = 1.5;

type Drag =
  | { kind: "draw"; start: Point; shape: Shape }
  | { kind: "move"; start: Point; id: string; change: Change | null }
  | { kind: "erase"; last: Point; change: Change | null }
  | { kind: "resize"; id: string; end: 1 | 2; change: Change | null };

export function Canvas({ node }: { node: CanvasNode }) {
  const [value, set] = useBind(node.bind);
  const { disabled, onImage, beforeSubmit } = useSurface();
  const height = Math.max(200, Math.min(2000, node.height ?? 600));
  const shapes = parseShapes(value);

  const [tool, setTool] = useState<Tool>("pen");
  const [color, setColor] = useState<Color>("text");
  const [selected, setSelected] = useState<string | null>(null);
  const [drag, setDrag] = useState<Drag | null>(null);
  const [editing, setEditing] = useState<{ id: string; text: string; shape: Shape } | null>(null);
  const [history, setHistory] = useState<{ undo: Change[]; redo: Change[] }>({ undo: [], redo: [] });
  const svg = useRef<SVGSVGElement>(null);
  const drawing = useRef<SVGGElement>(null);

  // Пока фигуру тянут, рисуем её локально; в state попадает только результат.
  const change: Change = !drag ? {} : drag.kind === "draw" ? { draft: drag.shape } : (drag.change ?? {});
  const visible = applyChange(shapes, change);
  const active = selected && visible[selected] ? selected : null;

  const commit = (next: Change) => {
    setHistory(({ undo }) => ({ undo: [...undo, inverse(shapes, next)], redo: [] }));
    set(toPatch(shapes, next));
  };
  const step = (from: "undo" | "redo") => {
    const next = history[from].at(-1);
    if (!next || disabled) return;
    const other = from === "undo" ? "redo" : "undo";
    setHistory({ ...history, [from]: history[from].slice(0, -1), [other]: [...history[other], inverse(shapes, next)] });
    set(toPatch(shapes, next));
  };
  const removeSelected = () => {
    if (!active || disabled) return;
    commit(remove(shapes, active));
    setSelected(null);
  };
  const clear = () => {
    commit(Object.fromEntries(Object.keys(shapes).map((id) => [id, null])));
    setSelected(null);
  };
  /** Стирает всё, что попалось на пути от прошлой точки: быстрое движение мыши даёт редкие события. */
  const eraseTo = (from: Point, to: Point) => {
    const steps = Math.max(1, Math.ceil(Math.hypot(to.x - from.x, to.y - from.y) / 6));
    const hit = new Set<string>();
    for (let i = 0; i <= steps; i++) {
      const [x, y] = [from.x + ((to.x - from.x) * i) / steps, from.y + ((to.y - from.y) * i) / steps];
      for (const element of document.elementsFromPoint(x, y)) {
        const id = element.getAttribute("data-shape");
        if (id) hit.add(id);
      }
    }
    setDrag((current) => {
      let change = (current?.kind === "erase" && current.change) || {};
      for (const id of hit) if (shapes[id]) change = { ...change, ...remove(applyChange(shapes, change), id) };
      return { kind: "erase", last: to, change: Object.keys(change).length ? change : null };
    });
  };
  const pickColor = (next: Color) => {
    setColor(next);
    if (active && !disabled) commit({ [active]: { ...shapes[active], color: next } });
  };

  useImageExport(node.bind, JSON.stringify(shapes), drawing, height, { onImage, beforeSubmit });

  const at = (event: React.MouseEvent): Point => {
    const p = new DOMPoint(event.clientX, event.clientY).matrixTransform(svg.current!.getScreenCTM()!.inverse());
    return { x: Math.max(0, Math.min(WIDTH, p.x)), y: Math.max(0, Math.min(height, p.y)) };
  };

  const onPointerDown = (event: React.PointerEvent<SVGSVGElement>) => {
    if (disabled || event.button !== 0 || editing) return;
    const p = at(event);
    if (tool === "text") {
      // Иначе браузер заберёт фокус у поля ввода, которое сейчас появится.
      event.preventDefault();
      const shape: Shape = { type: "text", x: p.x, y: p.y - FONT / 2, text: "", color };
      return setEditing({ id: newId(), text: "", shape });
    }
    event.currentTarget.setPointerCapture(event.pointerId);
    const target = event.target as Element;
    if (tool === "select") {
      const end = target.getAttribute("data-handle");
      if (end && active) return setDrag({ kind: "resize", id: active, end: end === "1" ? 1 : 2, change: null });
      const id = target.closest("[data-shape]")?.getAttribute("data-shape") ?? null;
      setSelected(id);
      if (id) setDrag({ kind: "move", start: p, id, change: null });
      return;
    }
    setSelected(null);
    if (tool === "eraser") {
      const here = { x: event.clientX, y: event.clientY };
      return eraseTo(here, here);
    }
    const shape: Shape =
      tool === "pen" ? { type: "pen", points: [p.x, p.y], color }
      : tool === "line" || tool === "arrow" ? { type: tool, x1: p.x, y1: p.y, x2: p.x, y2: p.y, color }
      : { type: tool, x: p.x, y: p.y, w: 0, h: 0, color };
    setDrag({ kind: "draw", start: p, shape });
  };

  const onPointerMove = (event: React.PointerEvent) => {
    if (!drag) return;
    if (drag.kind === "erase") return eraseTo(drag.last, { x: event.clientX, y: event.clientY });
    const p = at(event);
    if (drag.kind === "move") {
      return setDrag({ ...drag, change: move(shapes, drag.id, p.x - drag.start.x, p.y - drag.start.y) });
    }
    if (drag.kind === "resize") {
      const shape = shapes[drag.id];
      if (shape?.type === "rect" || shape?.type === "ellipse") {
        const w = Math.max(MIN_SIZE, p.x - shape.x);
        return setDrag({ ...drag, change: { [drag.id]: { ...shape, w, h: Math.max(MIN_SIZE, p.y - shape.y) } } });
      }
      if (shape?.type === "line" || shape?.type === "arrow") {
        const moved = drag.end === 1 ? { ...shape, x1: p.x, y1: p.y } : { ...shape, x2: p.x, y2: p.y };
        return setDrag({ ...drag, change: { [drag.id]: attach(moved, shapes) } });
      }
      return;
    }
    const { shape, start } = drag;
    if (shape.type === "pen") {
      // От текущего значения, а не от drag: между отрисовками приходит несколько событий.
      return setDrag((current) =>
        current?.kind === "draw" && current.shape.type === "pen"
          ? { ...current, shape: { ...current.shape, points: [...current.shape.points, p.x, p.y] } }
          : current,
      );
    }
    let dx = p.x - start.x;
    let dy = p.y - start.y;
    if (shape.type === "line" || shape.type === "arrow") {
      if (event.shiftKey) {
        // Shift ставит линию ровно по осям и диагоналям.
        const angle = Math.round(Math.atan2(dy, dx) / (Math.PI / 4)) * (Math.PI / 4);
        const length = Math.hypot(dx, dy);
        [dx, dy] = [length * Math.cos(angle), length * Math.sin(angle)];
      }
      return setDrag({ ...drag, shape: { ...shape, x2: start.x + dx, y2: start.y + dy } });
    }
    if (shape.type === "rect" || shape.type === "ellipse") {
      if (event.shiftKey) {
        const side = Math.max(Math.abs(dx), Math.abs(dy));
        [dx, dy] = [Math.sign(dx || 1) * side, Math.sign(dy || 1) * side];
      }
      const box = { x: Math.min(start.x, start.x + dx), y: Math.min(start.y, start.y + dy), w: Math.abs(dx), h: Math.abs(dy) };
      setDrag({ ...drag, shape: { ...shape, ...box } });
    }
  };

  const onPointerUp = () => {
    if (!drag) return;
    setDrag(null);
    if (drag.kind !== "draw") {
      if (drag.change) commit(drag.change);
      return;
    }
    const { shape } = drag;
    const size = bounds(shape);
    if (Math.max(size.w, size.h) < MIN_SIZE) return;
    commit({
      [newId()]:
        shape.type === "pen" ? { ...shape, points: simplify(shape.points) }
        : shape.type === "line" || shape.type === "arrow" ? attach(shape, shapes)
        : shape,
    });
  };

  const onDoubleClick = (event: React.MouseEvent) => {
    // Из-за захвата указателя target здесь всегда сам холст, поэтому ищем фигуру по координатам.
    const id = document.elementFromPoint(event.clientX, event.clientY)?.closest("[data-shape]")?.getAttribute("data-shape");
    const shape = id ? shapes[id] : undefined;
    if (disabled || tool !== "select" || !id || !shape) return;
    if (shape.type === "text") setEditing({ id, text: shape.text, shape });
    else if (shape.type === "rect" || shape.type === "ellipse") setEditing({ id, text: shape.label ?? "", shape });
  };

  const finishEditing = () => {
    if (!editing) return;
    setEditing(null);
    const { id, shape } = editing;
    const text = editing.text.trim();
    if (shape.type === "text") {
      if (text && text !== shape.text) commit({ [id]: { ...shape, text } });
      else if (!text && shapes[id]) commit(remove(shapes, id));
    } else if (shape.type === "rect" || shape.type === "ellipse") {
      const { label = "", ...rest } = shape;
      if (text !== label) commit({ [id]: text ? { ...rest, label: text } : rest });
    }
  };

  const onKeyDown = (event: React.KeyboardEvent) => {
    if (editing) return;
    // event.code, а не key: хоткеи должны работать и в русской раскладке.
    if (event.metaKey && event.code === "KeyZ") step(event.shiftKey ? "redo" : "undo");
    else if (event.metaKey || event.ctrlKey || event.altKey) return;
    else if (event.key === "Backspace" || event.key === "Delete") removeSelected();
    else if (event.key === "Escape" && (drag || active)) {
      setDrag(null);
      setSelected(null);
      event.stopPropagation(); // первый Esc снимает выделение, а не закрывает окно
    } else {
      const next = TOOLS.find((t) => t.code === event.code);
      if (!next) return;
      setTool(next.tool);
    }
    event.preventDefault();
  };

  const box = editing && bounds(editing.shape);
  return (
    <div className="canvas" onKeyDown={onKeyDown}>
      {node.label && <span className="field-label">{node.label}</span>}
      <div className="canvas-tools" role="toolbar" aria-label="Инструменты холста">
        {TOOLS.map((t) => (
          <button
            key={t.tool}
            type="button"
            className="icon-button"
            aria-pressed={tool === t.tool}
            aria-label={t.label}
            title={`${t.label} (${t.code.slice(3)})`}
            disabled={disabled}
            onClick={() => setTool(t.tool)}
          >
            <Icon d={t.icon} />
          </button>
        ))}
        <i className="canvas-gap" />
        {COLORS.map((c) => (
          <button
            key={c}
            type="button"
            className="swatch"
            aria-pressed={color === c}
            aria-label={`Цвет: ${COLOR_LABEL[c]}`}
            title={COLOR_LABEL[c]}
            style={{ color: colorVar(c) }}
            disabled={disabled}
            onClick={() => pickColor(c)}
          />
        ))}
        <i className="canvas-gap" />
        <button type="button" className="icon-button" title="Отменить (⌘Z)" aria-label="Отменить" disabled={disabled || !history.undo.length} onClick={() => step("undo")}>
          <Icon d="M6 3L3 6l3 3M3 6h6.500a3.500 3.500 0 0 1 0 7H7" />
        </button>
        <button type="button" className="icon-button" title="Повторить (⇧⌘Z)" aria-label="Повторить" disabled={disabled || !history.redo.length} onClick={() => step("redo")}>
          <Icon d="M10 3l3 3-3 3M13 6H6.500a3.500 3.500 0 0 0 0 7H9" />
        </button>
        <button type="button" className="icon-button" title="Удалить выделенное (⌫)" aria-label="Удалить выделенное" disabled={disabled || !active} onClick={removeSelected}>
          <Icon d="M3 4.500h10M6.500 4.500V3h3v1.500M4.500 4.500l.5 8.500h6l.5-8.500" />
        </button>
        <button type="button" className="canvas-clear" title="Стереть всё. Можно отменить" disabled={disabled || !Object.keys(shapes).length} onClick={clear}>
          Очистить
        </button>
      </div>
      <div className="canvas-area">
        <svg
          ref={svg}
          viewBox={`0 0 ${WIDTH} ${height}`}
          tabIndex={0}
          role="application"
          aria-label={node.label ?? "Холст"}
          data-tool={tool}
          onPointerDown={onPointerDown}
          onPointerMove={onPointerMove}
          onPointerUp={onPointerUp}
          onPointerCancel={() => setDrag(null)}
          onDoubleClick={onDoubleClick}
        >
          <g ref={drawing}>
            {Object.entries(visible).map(([id, shape]) => editing?.id !== id && <ShapeView key={id} shape={shape} />)}
          </g>
          {/* Невидимые толстые контуры: по тонкой линии трудно попасть мышью. */}
          {tool === "select" && Object.entries(visible).map(([id, shape]) => <HitArea key={id} id={id} shape={shape} />)}
          {tool === "eraser" && Object.entries(visible).map(([id, shape]) => <HitArea key={id} id={id} shape={shape} outline />)}
          {active && !editing && <Selection shape={visible[active]} />}
        </svg>
        {editing && box && (
          <input
            autoFocus
            className="canvas-input"
            aria-label="Текст фигуры"
            value={editing.text}
            style={{
              left: `${(box.x / WIDTH) * 100}%`,
              top: `${((box.y + (editing.shape.type === "text" ? 0 : box.h / 2 - 16)) / height) * 100}%`,
              width: editing.shape.type === "text" ? `${Math.min(30, 100 - (box.x / WIDTH) * 100)}%` : `${(box.w / WIDTH) * 100}%`,
              textAlign: editing.shape.type === "text" ? "left" : "center",
            }}
            onChange={(e) => setEditing({ ...editing, text: e.target.value })}
            onBlur={finishEditing}
            onKeyDown={(e) => {
              if (e.nativeEvent.isComposing) return;
              if (e.key === "Enter") {
                finishEditing(); // ⌘↵ идёт дальше и отправляет окно уже с этим текстом
                svg.current?.focus();
              } else if (e.key === "Escape") {
                e.stopPropagation();
                setEditing(null);
                svg.current?.focus();
              }
            }}
          />
        )}
      </div>
    </div>
  );
}

const newId = () => `s${Math.random().toString(36).slice(2, 8)}`;

const Icon = ({ d }: { d: string }) => (
  <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
    <path d={d} fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" />
  </svg>
);

/** Только атрибуты, без классов: этот же SVG уходит в PNG, где таблицы стилей нет. */
function ShapeView({ shape }: { shape: Shape }) {
  const color = colorVar(shape.color);
  const stroke = { fill: "none", stroke: color, strokeWidth: 2.5, strokeLinecap: "round", strokeLinejoin: "round" } as const;
  const text = (lines: ReturnType<typeof textLines>, anchor: "start" | "middle") =>
    lines.map((line, i) => (
      <text key={i} x={line.x} y={line.y} textAnchor={anchor} fontSize={FONT} fontFamily="-apple-system, system-ui, sans-serif" fill={color}>
        {line.text}
      </text>
    ));
  switch (shape.type) {
    case "pen": return <path d={penPath(shape.points)} {...stroke} />;
    case "line": return <path d={`M${shape.x1} ${shape.y1}L${shape.x2} ${shape.y2}`} {...stroke} />;
    case "arrow": return <path d={`M${shape.x1} ${shape.y1}L${shape.x2} ${shape.y2}${arrowHead(shape)}`} {...stroke} />;
    case "rect": return <><rect x={shape.x} y={shape.y} width={shape.w} height={shape.h} rx={8} {...stroke} />{text(textLines(shape), "middle")}</>;
    case "ellipse": return <><ellipse cx={shape.x + shape.w / 2} cy={shape.y + shape.h / 2} rx={shape.w / 2} ry={shape.h / 2} {...stroke} />{text(textLines(shape), "middle")}</>;
    case "text": return <>{text(textLines(shape), "start")}</>;
  }
}

/** С `outline` у прямоугольника и эллипса ловится только контур: ластик внутри рамки не должен стирать рамку. */
function HitArea({ id, shape, outline }: { id: string; shape: Shape; outline?: boolean }) {
  if (shape.type === "pen" || shape.type === "line" || shape.type === "arrow") {
    const d = shape.type === "pen" ? penPath(shape.points) : `M${shape.x1} ${shape.y1}L${shape.x2} ${shape.y2}`;
    return <path data-shape={id} d={d} fill="none" stroke="transparent" strokeWidth={18} />;
  }
  const b = bounds(shape);
  if (outline && shape.type !== "text") {
    const edge = { "data-shape": id, fill: "none", stroke: "transparent", strokeWidth: 18 };
    return shape.type === "rect"
      ? <rect {...edge} x={b.x} y={b.y} width={b.w} height={b.h} rx={8} />
      : <ellipse {...edge} cx={b.x + b.w / 2} cy={b.y + b.h / 2} rx={b.w / 2} ry={b.h / 2} />;
  }
  return <rect data-shape={id} x={b.x - 4} y={b.y - 4} width={b.w + 8} height={b.h + 8} fill="transparent" />;
}

function Selection({ shape }: { shape: Shape }) {
  const handle = (end: 1 | 2, x: number, y: number) => <circle className="canvas-handle" data-handle={end} cx={x} cy={y} r={7} />;
  if (shape.type === "line" || shape.type === "arrow") return <>{handle(1, shape.x1, shape.y1)}{handle(2, shape.x2, shape.y2)}</>;
  const b = bounds(shape);
  return (
    <>
      <rect className="canvas-selection" x={b.x - 6} y={b.y - 6} width={b.w + 12} height={b.h + 12} rx={4} />
      {(shape.type === "rect" || shape.type === "ellipse") && handle(2, b.x + b.w, b.y + b.h)}
    </>
  );
}

/**
 * Картинка для агента: после каждого изменения и ещё раз перед отправкой, если её не успели обновить.
 * Координат хватает для схем, но рисунок от руки понятен только глазами.
 */
function useImageExport(
  bind: string,
  scene: string,
  drawing: React.RefObject<SVGGElement | null>,
  height: number,
  { onImage, beforeSubmit }: Pick<ReturnType<typeof useSurface>, "onImage" | "beforeSubmit">,
) {
  const latest = useRef(scene);
  latest.current = scene;
  const sent = useRef("{}");

  const flush = useCallback(async () => {
    const current = latest.current;
    if (current === sent.current || !drawing.current) return;
    sent.current = current;
    const png = await toPng(drawing.current, height);
    if (latest.current === current) onImage(bind, png);
  }, [bind, drawing, height, onImage]);

  useEffect(() => {
    flush().catch((error) => console.error("не удалось сохранить картинку холста", error));
  }, [scene, flush]);
  useEffect(() => beforeSubmit(flush), [beforeSubmit, flush]);
}

async function toPng(drawing: SVGGElement, height: number): Promise<string> {
  const style = getComputedStyle(document.documentElement);
  const resolve = (text: string) => text.replace(/var\((--[\w-]+)\)/g, (_, name) => style.getPropertyValue(name).trim());
  const body = resolve(new XMLSerializer().serializeToString(drawing));
  const source = `<svg xmlns="http://www.w3.org/2000/svg" width="${WIDTH * EXPORT_SCALE}" height="${height * EXPORT_SCALE}" viewBox="0 0 ${WIDTH} ${height}">${body}</svg>`;
  const image = new Image();
  image.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(source)}`;
  await image.decode();
  const canvas = document.createElement("canvas");
  canvas.width = WIDTH * EXPORT_SCALE;
  canvas.height = height * EXPORT_SCALE;
  const context = canvas.getContext("2d")!;
  context.fillStyle = resolve("var(--surface)");
  context.fillRect(0, 0, canvas.width, canvas.height);
  context.drawImage(image, 0, 0);
  return canvas.toDataURL("image/png").split(",")[1];
}
