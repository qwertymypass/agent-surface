// Демо kind: "html". Карта приоритетов на SVG: задачи перетаскиваются по осям «усилия» и «польза».
import { tool } from "./mcp.mjs";

const html = /* html */ `
<style>
  body { height: 100vh; padding: 16px 20px; display: flex; flex-direction: column; gap: 12px; }
  svg { flex: 1; min-height: 0; width: 100%; touch-action: none; user-select: none; -webkit-user-select: none; }
  .plane { fill: var(--surface); }
  .best { fill: var(--success); opacity: .12; }
  .axis { stroke: var(--border); }
  text { fill: var(--text-2); font: 12px var(--font); }
  .task { cursor: grab; outline: none; }
  .task circle { fill: var(--accent); stroke: var(--surface); stroke-width: 3; }
  .task text { fill: var(--text); font-size: 13px; font-weight: 550; }
  .task.selected circle { fill: var(--success); }
  .task:focus-visible circle { stroke: var(--text); }
  footer { display: flex; align-items: center; justify-content: space-between; gap: 12px; min-height: 34px; }
  button { border: 0; border-radius: var(--radius); padding: 7px 14px; font-weight: 600; background: var(--accent); color: var(--on-accent); }
  button:disabled { background: var(--surface-2); color: var(--text-3); }
</style>
<svg viewBox="0 0 800 480" role="group" aria-label="Карта приоритетов">
  <rect class="plane" x="40" y="10" width="750" height="430" rx="12"/>
  <rect class="best" x="40" y="10" width="375" height="215" rx="12"/>
  <path class="axis" d="M415 10V440M40 225H790"/>
  <text x="54" y="34">Сначала это</text>
  <text x="415" y="466" text-anchor="middle">Усилия: слева мало, справа много</text>
  <text transform="translate(24 225) rotate(-90)" text-anchor="middle">Польза</text>
  <g id="tasks"></g>
</svg>
<footer>
  <span id="hint"></span>
  <button id="pick" disabled>Взять в работу</button>
</footer>
<script>
  const NS = "http://www.w3.org/2000/svg";
  const svg = document.querySelector("svg"), layer = document.getElementById("tasks");
  const hint = document.getElementById("hint"), pick = document.getElementById("pick");
  const clamp = (v) => Math.min(1, Math.max(0, v));
  let drag = null;

  // Координаты в state: effort и value от 0 до 1, без привязки к размеру экрана.
  const toScreen = (t) => [70 + t.effort * 690, 410 - t.value * 370];

  function draw() {
    const { tasks = {}, selected } = surface.state;
    const seen = new Set();
    for (const [id, task] of Object.entries(tasks)) {
      seen.add(id);
      let g = layer.querySelector('[data-id="' + CSS.escape(id) + '"]');
      if (!g) {
        g = document.createElementNS(NS, "g");
        g.dataset.id = id;
        g.setAttribute("tabindex", "0");
        g.setAttribute("role", "button");
        g.append(document.createElementNS(NS, "circle"), document.createElementNS(NS, "text"));
        g.firstChild.setAttribute("r", "11");
        layer.append(g);
      }
      const [x, y] = toScreen(task);
      const right = x > 600;
      g.setAttribute("transform", "translate(" + x + " " + y + ")");
      g.setAttribute("class", "task" + (id === selected ? " selected" : ""));
      g.lastChild.textContent = task.label;
      g.lastChild.setAttribute("x", right ? -18 : 18);
      g.lastChild.setAttribute("y", 4.5);
      g.lastChild.setAttribute("text-anchor", right ? "end" : "start");
    }
    for (const g of [...layer.children]) if (!seen.has(g.dataset.id)) g.remove();
    pick.disabled = !tasks[selected];
    hint.textContent = tasks[selected] ? "Выбрано: " + tasks[selected].label : "Расставьте задачи и выберите первую";
  }

  const change = (patch) => { surface.setState(patch); draw(); };
  const move = (id, effort, value) =>
    change({ tasks: { [id]: { effort: +clamp(effort).toFixed(3), value: +clamp(value).toFixed(3) } } });

  layer.addEventListener("pointerdown", (e) => {
    const g = e.target.closest("g[data-id]");
    drag = g.dataset.id;
    svg.setPointerCapture(e.pointerId);
    change({ selected: drag });
  });
  svg.addEventListener("pointermove", (e) => {
    if (!drag) return;
    const p = new DOMPoint(e.clientX, e.clientY).matrixTransform(svg.getScreenCTM().inverse());
    move(drag, (p.x - 70) / 690, (410 - p.y) / 370);
  });
  for (const type of ["pointerup", "pointercancel"]) svg.addEventListener(type, () => { drag = null; });
  layer.addEventListener("keydown", (e) => {
    const id = e.target.dataset.id, t = surface.state.tasks[id];
    const step = { ArrowLeft: [-.02, 0], ArrowRight: [.02, 0], ArrowUp: [0, .02], ArrowDown: [0, -.02] }[e.key];
    if (step) { e.preventDefault(); move(id, t.effort + step[0], t.value + step[1]); }
    else if (e.key === " " || (e.key === "Enter" && !e.metaKey)) { e.preventDefault(); change({ selected: id }); }
  });
  pick.addEventListener("click", () => {
    const id = surface.state.selected;
    surface.send({ action: "pick", id, ...surface.state.tasks[id] });
  });

  surface.onUpdate(draw);
  draw();
</script>`;

const { windowId, watchCommand } = await tool("open_window", {
  id: "demo-priority-map",
  title: "Что делать первым",
  size: { width: 860, height: 620 },
  spec: { kind: "html", html },
  state: {
    tasks: {
      search: { label: "Поиск по заметкам", effort: 0.62, value: 0.86 },
      export: { label: "Экспорт в PDF", effort: 0.3, value: 0.42 },
      onboarding: { label: "Первый запуск", effort: 0.2, value: 0.74 },
    },
  },
});
console.log("Карта открыта. Дождаться выбора:\n ", watchCommand);

// Агент добавляет задачу на лету: iframe не перезагружается, сработает surface.onUpdate.
await new Promise((resolve) => setTimeout(resolve, 1500));
await tool("update_window", {
  windowId,
  statePatch: { tasks: { sync: { label: "Синхронизация", effort: 0.84, value: 0.6 } } },
});
