---
name: agent-surface
description: >-
  Open native interactive windows on the user's Mac through the Agent Surface MCP server and get
  structured answers back. Use when a choice, form, plan, board, comparison table, chart or custom
  visualization is easier to click than to type, when the user asks to "show it in a window",
  "покажи в окне", "сделай доску", "спроси меня через форму", or instead of generating a
  one-off HTML file.
---

# Agent Surface

Agent Surface shows live windows and returns what the user did as JSON. MCP endpoint: `http://127.0.0.1:4390/mcp`.

## Pick the tool

| Situation | Tool |
|---|---|
| One quick answer, you need it now | `ask_window` blocks until submit, close or timeout |
| Board, plan, dashboard the user keeps open | `open_window` + `watchCommand` in the background |
| Show progress or new data in an open window | `update_window` with `statePatch` |
| See what changed while you were busy | `read_window` returns `diffSinceLastRead` |
| Find or clean up windows | `list_windows`, `close_window` |

Do not open a window for a yes/no question you can ask in one line of chat.

## Introduce yourself

The user often has several agents running. `open_window` and `ask_window` require `agent`, shown under the window title:

`"agent": {"name": "Claude Code", "project": "my-app", "task": "checkout redesign"}`

- `name` is your product, `project` is your working folder name, `task` is the topic of this conversation in 1-4 words.
- Next to it the user sees whether you are listening. You are listening only while `ask_window` or `watchCommand` runs,
  so restart `watchCommand` after every submit you handle.
- Prefix ids with the project (`my-app-release`), so they do not clash with other agents.
- `list_windows` shows whose each window is. Leave windows of other agents alone unless the user asks.
- To take over a window the user opened, call `open_window` with its `id`, `title` and your `agent`, then run `watchCommand`.

## Long-lived window loop

1. `open_window({id: "my-app-release", agent: {...}, ...})`. Use a stable `id`: the next session can reopen it.
2. Run the returned `watchCommand` as a **background** shell command **right away**, before you end your turn.
   Otherwise the user presses Send and nothing happens. Do not poll.
3. It exits on the next submit and prints one JSON line:
   `{"windowId","status":"submitted"|"closed","state","diff","payload"}`.
4. On `submitted`: act on `payload` and `diff`, show the result with `update_window`, go to step 2.
   On `closed`: the user closed the window, stop.

Submissions made while nobody is watching are queued and delivered to the next `watch`.
If your harness has no background commands, call `read_window` when the user says they are done.

## State rules

- `bind: "plan.mood"` reads and writes `state.plan.mood`.
- `statePatch` is deep-merged. `null` deletes a key, arrays are replaced whole.
- Reopening an existing `id` keeps the user's input: `state` only fills missing keys. Overwrite with `update_window`.
- `diffSinceLastRead` lists user changes only, not your own patches. Paths are JSON Pointers.
- `payload` is `{"action":"submit"}` for the main Send button, `{"action","value"}` for your own `button`,
  and anything you pass to `surface.send()` in HTML windows.
- `cancelled` means the user declined. Do not reopen the same question.
- `timeout` leaves the window open and returns `watchCommand`: keep waiting in the background.

## Schema windows (use these first)

```json
{
  "agent": {"name": "Claude Code", "project": "diary"},
  "title": "Вечерний чек-ин",
  "size": {"width": 480, "height": 560},
  "spec": {"kind": "schema", "root": [
    {"type": "rating", "bind": "mood", "label": "Настроение", "low": "на нуле", "high": "отлично"},
    {"type": "select", "bind": "day", "label": "Каким был день", "options": ["Тяжёлый", "Обычный", "Удачный"]},
    {"type": "textarea", "bind": "note", "label": "Что запомнилось"}
  ]}
}
```

| Component | Fields | Value in state |
|---|---|---|
| `stack` | `children`, `direction`, `gap` | |
| `grid` | `children`, `columns`, `gap` | |
| `card`, `section` | `children`, `title`, `subtitle` / `description` | |
| `tabs` | `tabs: [{label, children}]`, `bind?` | label of the active tab |
| `divider` | `label?` | |
| `text`, `markdown`, `badge` | `text` or `bind`, `tone` | string |
| `metric` | `label`, `value` or `bind`, `unit`, `delta`, `progress` (0–100) | number, or `{value, progress, delta, tone}` |
| `chart` | `variant: line\|bar`, `labels`, `series: [{name, data}]` or `bind` | `{labels, series}`, up to 6 series |
| `checklist` | `bind`, `items: [{id, label, hint}]` | `{itemId: true}` |
| `matrix` | `bind`, `rows`, `columns` (both `[{id, label}]`) | `{cells: {row: {col: "todo"\|"wip"\|"done"}}, focus: {row: true}}` |
| `rating` | `bind`, `low`, `high` | 1–5 |
| `slider` | `bind`, `min`, `max`, `step`, `unit` | number |
| `select` | `bind`, `options` | string |
| `input` | `bind`, `inputType: text\|number\|date\|time` | string or number |
| `textarea` | `bind`, `rows` | string |
| `canvas` | `bind`, `label`, `height` (default 600) | `{shapes: {id: SHAPE}}`, see below |
| `button` | `label`, `action`, `value`, `variant` | sends `{action, value}` |

`tone`: `neutral`, `accent`, `success`, `warning`, `danger`. Untouched fields are absent from `state`.
Every window already has a "Send to agent ⌘↵" button. Add a `button` only for a different action.
Write labels in the user's language.

## Canvas

`canvas` is a small sketchpad: pen, line, arrow, rectangle, ellipse, text. Use it when the user wants to draw
or point at something, or to show a diagram they can correct. The plane is 1000 units wide.

- `rect`, `ellipse`: `{x, y, w, h, label?}`. `text`: `{x, y, text}`. `pen`: `{points: [x, y, x, y, …]}`
- `line`, `arrow`: `{x1, y1, x2, y2, from?, to?}`. `from` and `to` are ids of the shapes it connects: read the graph from them.
- `color`: `text`, `accent`, `success`, `warning`, `danger`

Results also carry `images: {<bind>: "/path/to.png"}`. Open the picture whenever there are `pen` strokes or layout matters.
Draw by patching shapes: `{"canvas": {"shapes": {"db": {"type": "rect", "x": 400, "y": 100, "w": 200, "h": 90, "label": "DB"}}}}`.
Set `from` and `to` yourself on arrows you add, then they follow the shapes. `null` deletes a shape.

The user can open a canvas from the menu bar without you. When they say "look at my sketch",
find the latest `canvas-…` window with `list_windows`, call `read_window`, then take it over as described above.

## HTML windows

For what the components cannot draw: graphs, maps, drag and drop, custom SVG.

```html
<button id="go">Выбрать</button>
<script>
  const draw = (state) => { document.getElementById("go").textContent = state.label ?? "Выбрать"; };
  surface.onUpdate(draw);          // changes from the agent, not from your own setState
  draw(surface.state);
  document.getElementById("go").onclick = () => {
    surface.setState({ picked: "a" });   // deep merge, synced immediately
    surface.send({ action: "pick", id: "a" });
  };
</script>
```

- The sandbox has no network: inline all scripts, styles, images (`data:`) and data.
- Style with theme variables so light and dark both work: `--bg --surface --surface-2 --border --text --text-2
  --accent --on-accent --success --warning --danger --series-1`…`--series-6 --radius --font --mono`.
- Push new data with `statePatch`. Sending a new `spec.html` reloads the page inside.
- Keep positions and selections in `surface.state`, otherwise they are lost on reload.

## If the server does not respond

Ask the user to launch Agent Surface.app (it lives in the menu bar). Setup for each harness is in the project README.
