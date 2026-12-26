import assert from "node:assert/strict";
import { test } from "node:test";

import { merge, patchFor, read, type JsonObject } from "./json.ts";
import { WindowModel, type ServerMessage } from "./model.ts";

const snapshot = (state: JsonObject, acked = 0): ServerMessage => ({
  type: "snapshot",
  revision: 1,
  acked,
  theme: "dark",
  presence: { listening: false, delivered: false },
  window: { id: "w", title: "T", mode: "live", status: "open", spec: { kind: "html", html: "" }, state },
});

const update = (patch: JsonObject, seq?: number): ServerMessage => ({
  type: "update",
  revision: 2,
  patch,
  ...(seq ? { origin: { client: "me", seq } } : {}),
});

test("merge совпадает с серверным: глубокий, null удаляет, массивы целиком", () => {
  const before = { a: { x: 1, y: 2 }, list: [1, 2], keep: true };
  assert.deepEqual(merge(before, { a: { y: null, z: { q: 3 } }, list: [9] }), {
    a: { x: 1, z: { q: 3 } },
    list: [9],
    keep: true,
  });
  assert.deepEqual(before, { a: { x: 1, y: 2 }, list: [1, 2], keep: true });
});

test("bind с точками читается и пишется по одному пути", () => {
  const patch = patchFor("plan.mood", 4);
  assert.deepEqual(patch, { plan: { mood: 4 } });
  assert.equal(read(merge({}, patch), "plan.mood"), 4);
  assert.equal(read({ plan: 1 }, "plan.mood"), undefined);
});

test("правка агента не откатывает то, что пользователь ещё набирает", () => {
  const model = new WindowModel("me");
  model.receive(snapshot({ note: "" }));
  model.edit({ note: "п" });
  model.edit({ note: "пр" });
  model.receive(update({ note: "п" }, 1));
  assert.equal(model.window?.state.note, "пр");
  model.receive(update({ status: "agent" }));
  assert.deepEqual(model.window?.state, { note: "пр", status: "agent" });
  model.receive(update({ note: "пр" }, 2));
  assert.equal(model.pending.length, 0);
});

test("чужая правка, принятая сервером раньше моей, не побеждает мою", () => {
  const model = new WindowModel("me");
  model.receive(snapshot({ mood: 1 }));
  model.edit({ mood: 5 });
  model.receive(update({ mood: 2 }));
  assert.equal(model.window?.state.mood, 5);
  model.receive(update({ mood: 5 }, 1));
  assert.equal(model.window?.state.mood, 5);
  model.receive(update({ mood: 3 }));
  assert.equal(model.window?.state.mood, 3);
});

test("после переподключения неподтверждённые правки сохраняются", () => {
  const model = new WindowModel("me");
  model.receive(snapshot({}));
  model.edit({ a: 1 });
  model.edit({ b: 2 });
  model.receive(snapshot({ a: 1 }, 1));
  assert.deepEqual(model.pending.map((p) => p.seq), [2]);
  assert.deepEqual(model.window?.state, { a: 1, b: 2 });
});
