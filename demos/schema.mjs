// Демо kind: "schema". Доска релиза остаётся открытой, поверх неё вечерний чек-ин.
import { tool } from "./mcp.mjs";

const board = await tool("open_window", {
  id: "demo-release-board",
  title: "Релиз 1.4",
  size: { width: 860, height: 700 },
  spec: {
    kind: "schema",
    root: [
      {
        type: "grid",
        columns: 3,
        children: [
          { type: "card", children: [{ type: "metric", label: "Готовность", bind: "readiness", unit: "%" }] },
          { type: "card", children: [{ type: "metric", label: "Открытые баги", bind: "bugs" }] },
          { type: "card", children: [{ type: "metric", label: "До релиза", value: 4, unit: "дня" }] },
        ],
      },
      {
        type: "card",
        title: "Платформы",
        subtitle: "Нажмите на ячейку, чтобы сменить статус. Звёздочка отмечает, что в фокусе",
        children: [
          {
            type: "matrix",
            bind: "platforms",
            columns: [
              { id: "code", label: "Код" },
              { id: "qa", label: "Тесты" },
              { id: "store", label: "Публикация" },
            ],
            rows: [
              { id: "macos", label: "macOS" },
              { id: "ios", label: "iOS" },
              { id: "android", label: "Android" },
              { id: "web", label: "Веб" },
            ],
          },
        ],
      },
      {
        type: "tabs",
        tabs: [
          {
            label: "Баги по дням",
            children: [
              {
                type: "chart",
                variant: "line",
                labels: ["Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Вс"],
                series: [
                  { name: "Открыто", data: [14, 17, 15, 11, 9, 8, 7] },
                  { name: "Закрыто", data: [3, 6, 9, 10, 8, 4, 5] },
                ],
              },
            ],
          },
          {
            label: "Перед выпуском",
            children: [
              {
                type: "checklist",
                bind: "checks",
                items: [
                  { id: "changelog", label: "Список изменений вычитан" },
                  { id: "rollback", label: "План отката проверен", hint: "Прошлая сборка лежит в архиве" },
                  { id: "support", label: "Поддержка предупреждена" },
                ],
              },
            ],
          },
        ],
      },
      { type: "button", label: "Запросить сборку", action: "request_build", variant: "primary" },
    ],
  },
  state: {
    readiness: { value: 58, progress: 58 },
    bugs: 7,
    platforms: {
      cells: {
        macos: { code: "done", qa: "done", store: "wip" },
        ios: { code: "done", qa: "wip" },
        android: { code: "wip" },
        web: { code: "done", qa: "done", store: "done" },
      },
      focus: { android: true },
    },
    checks: { changelog: true },
  },
});
console.log("Доска открыта. Дождаться отправки:\n ", board.watchCommand);

// Живое обновление: окно меняется без перезагрузки.
await new Promise((resolve) => setTimeout(resolve, 1500));
await tool("update_window", {
  windowId: board.windowId,
  statePatch: { readiness: { value: 64, progress: 64, delta: "+6 за сегодня" }, bugs: 5 },
});

console.log("Ждём ответа в чек-ине…");
const answer = await tool("ask_window", {
  title: "Вечерний чек-ин",
  size: { width: 480, height: 560 },
  timeout_sec: 900,
  spec: {
    kind: "schema",
    root: [
      { type: "rating", bind: "mood", label: "Настроение", low: "на нуле", high: "отлично" },
      { type: "rating", bind: "energy", label: "Энергия", low: "пусто", high: "через край" },
      { type: "select", bind: "day", label: "Каким был день", options: ["Тяжёлый", "Обычный", "Удачный"] },
      { type: "textarea", bind: "note", label: "Что запомнилось", placeholder: "Пара слов для себя", rows: 4 },
    ],
  },
});
console.log(JSON.stringify(answer, null, 2));
