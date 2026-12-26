import assert from "node:assert/strict";
import { test } from "node:test";

import { merge, type Json } from "../json.ts";
import { applyChange, attach, inverse, move, parseShapes, remove, simplify, toPatch, type Line, type Shapes } from "./shapes.ts";

const api = { type: "rect", x: 0, y: 0, w: 100, h: 60, label: "API" } as const;
const db = { type: "ellipse", x: 300, y: 0, w: 100, h: 60 } as const;
const arrow: Line = { type: "arrow", x1: 100, y1: 30, x2: 300, y2: 30 };
const scene = (): Shapes => ({ api, db, a: attach(arrow, { api, db }) });

test("стрелка запоминает, что она соединяет, и тянется за фигурой", () => {
  const shapes = scene();
  assert.deepEqual(shapes.a, { ...arrow, from: "api", to: "db" });
  const moved = applyChange(shapes, move(shapes, "db", 50, 40));
  assert.deepEqual(moved.a, { ...arrow, x2: 350, y2: 70, from: "api", to: "db" });
});

test("удаление фигуры отвязывает стрелку, отмена возвращает всё как было", () => {
  const shapes = scene();
  const change = remove(shapes, "api");
  const state = { shapes } as unknown as Json;
  const after = merge(state, toPatch(shapes, change));
  assert.deepEqual(parseShapes(after), { db, a: { ...arrow, to: "db" } });
  const undone = merge(after, toPatch(parseShapes(after), inverse(shapes, change)));
  assert.deepEqual(parseShapes(undone), shapes);
});

test("битые фигуры от агента пропускаются", () => {
  const good = { type: "text", x: 1, y: 2, text: "ок" };
  const shapes = { good, a: { type: "rect", x: 1 }, b: { type: "pen", points: [1] }, c: { type: "constructor" }, d: null, e: "x" };
  assert.deepEqual(parseShapes({ shapes }), { good });
  assert.deepEqual(parseShapes(undefined), {});
});

test("прореживание сохраняет углы и выбрасывает лишнее", () => {
  const points: number[] = [];
  for (let i = 0; i <= 100; i++) points.push(i, 0);
  for (let i = 1; i <= 100; i++) points.push(100, i);
  assert.deepEqual(simplify(points), [0, 0, 100, 0, 100, 100]);
});
