# Agent Surface

**English** | [Русский](README.ru.md)

Live windows for AI agents on macOS. Your agent opens a native window over MCP: a question, a board, a chart, a sketchpad. You click, type or draw, and the agent gets a structured answer with a list of what changed. No throwaway HTML files, no pasting answers back into chat.

Works with Claude Code, Codex, OpenCode, Cursor, Antigravity and any other Streamable HTTP MCP client.

![A release board with status cells and metrics](docs/board.png)

## Install

```bash
curl -fsSL https://raw.githubusercontent.com/qwertymypass/agent-surface/main/install.sh | bash
```

The script installs the app into `/Applications`, launches it and offers to connect the agents it finds. It needs macOS 13 or newer. If there is no ready-made release, it builds the app from source, which takes Rust 1.94+, Node.js 22.18+ and Xcode Command Line Tools.

The app lives in the menu bar and has no Dock icon. Then ask your agent, for example: *"ask me in a window how my day went"*.

| Task | Command |
|---|---|
| Connect all detected agents without a question | `curl -fsSL …/install.sh \| bash -s -- --connect` |
| Leave agent settings alone | `… \| bash -s -- --no-connect` |
| Install from a cloned repository | `./install.sh --from-source` |
| Update | Run the install command again |
| Uninstall, keeping your windows and drawings | `… \| bash -s -- --uninstall` |

The interface is currently in Russian only.

## Connect an agent by hand

The address is the same for everyone: `http://127.0.0.1:4390/mcp`

**Claude Code**

```bash
claude mcp add --transport http --scope user agent-surface http://127.0.0.1:4390/mcp
```

**Codex**, `~/.codex/config.toml`. Codex stops a tool after 60 seconds by default, which is too short for a question to a human:

```toml
[mcp_servers.agent-surface]
url = "http://127.0.0.1:4390/mcp"
tool_timeout_sec = 900
```

**OpenCode 2**

```bash
opencode mcp add agent-surface --global --url http://127.0.0.1:4390/mcp
```

**Cursor**, `~/.cursor/mcp.json`

```json
{ "mcpServers": { "agent-surface": { "url": "http://127.0.0.1:4390/mcp" } } }
```

**Antigravity**

```bash
agy mcp add agent-surface http://127.0.0.1:4390/mcp
```

Also copy `skills/agent-surface` into your agent's skills folder, such as `~/.claude/skills/`. It teaches the agent when to open a window and how to wait for the answer.

## Several agents at once

Every window shows under its title which agent and project it belongs to, and what that agent is doing:

| Status | Meaning |
|---|---|
| слушает (listening) | The agent is waiting and gets your answer as soon as you press Send |
| получил ответ (got the answer) | The agent took your last answer and is not waiting for the next one yet |
| не слушает (not listening) | Your answer will be saved, but write to the agent in chat so it takes a look |
| не подключён (not connected) | You opened this window yourself and no agent has joined it |

The menu bar icon lists windows with the same labels. An agent cannot take over a window another agent is listening to.

## Canvas

![A sketch with shapes, an arrow and handwriting](docs/canvas.png)

A small sketchpad: pen, line, arrow, rectangle, ellipse, text and eraser. Open one from the menu bar («Новый холст») or ask your agent for it. The agent receives shapes with labels, which shapes an arrow connects, and a PNG of the drawing. It can also draw a diagram for you to correct.

- Tools: `V` select, `P` pen, `L` line, `A` arrow, `R` rectangle, `O` ellipse, `T` text, `E` eraser.
- Double-click a shape with the select tool to label it. `⇧` straightens lines and makes squares and circles.
- `⌘Z` and `⇧⌘Z` undo and redo, `⌫` deletes the selected shape. «Очистить» clears everything and can be undone.

## Tools

| Tool | What it does |
|---|---|
| `ask_window` | Opens a dialog and waits: `{status, windowId, state, payload}` |
| `open_window` | Opens a long-lived window: `{windowId, watchCommand}` |
| `update_window` | Changes the UI and deep-merges `statePatch` in place |
| `read_window` | State, `diffSinceLastRead`, `lastSubmittedPayload` |
| `list_windows` | Open and saved windows |
| `close_window` | Closes a window; `remove: true` also deletes its data |

- **Answers are not lost.** If no agent is waiting when you press Send, the window says so and the answer is queued.
- **Your input is not overwritten.** Reopening a window by `id` only adds missing keys to its state.
- **The diff lists only your changes**, not the agent's own patches.
- **After an `ask_window` timeout the window stays open**, and the agent gets a command to keep waiting.

Two kinds of windows: `schema` builds the UI from ready-made components, `html` runs custom HTML in a sandbox. Components, formats and the HTML SDK are described in [SKILL.md](skills/agent-surface/SKILL.md).

## Command line

```bash
BIN="/Applications/Agent Surface.app/Contents/MacOS/agent-surface"
"$BIN" watch <windowId>      # waits for Send, prints {windowId, status, state, diff, payload}
"$BIN" list
"$BIN" show <windowId>       # full record, does not mark anything as read
"$BIN" serve --headless      # server without windows, for tests
```

`watch` survives an app restart: it keeps reconnecting for a minute. Set `AGENT_SURFACE_PORT` to change the port (`4390`) and `AGENT_SURFACE_HOME` to move the data (`~/.agent-surface`).

## Security

- The server listens on `127.0.0.1` only and rejects requests with a foreign `Host` or `Origin`, so websites in your browser cannot reach it.
- There is no authentication: any program running as your user can open and read windows.
- HTML windows run in `<iframe sandbox="allow-scripts">` with no network and no access to the app.
- Data in `~/.agent-surface` is readable only by you and is not encrypted.
- The app is signed ad hoc and not notarized by Apple. A copy downloaded with a browser is blocked by macOS; the install command is not affected.

## Development

```bash
npm install
npm run app:dev        # app with hot reload
npm test               # client-side sync and canvas logic
npm run build          # types and UI build
cd src-tauri && cargo test
npm run demo:schema    # release board and an evening check-in
npm run demo:html      # priority map in SVG
```

```
src-tauri/src/
  store.rs      state, submission queue, saving to disk
  windows.rs    service layer and the WindowHost trait
  app.rs        Tauri implementation: windows, menus, menu bar icon
  server.rs     HTTP, WebSocket, Origin check
  mcp.rs        MCP protocol and the six tools
  spec.rs       spec validation with errors an agent can act on
  json.rs       merge and diff
  cli.rs        subcommands
src/
  model.ts            window state with unconfirmed edits
  connection.ts       reconnecting WebSocket
  schema-renderer/    components for kind: "schema"
  html-sandbox/       iframe and window.surface
  theme.css           colors and tokens
```

`WindowHost` separates the logic from Tauri, so integration tests run over real HTTP and WebSocket without a screen. The MCP server supports both protocol generations: the `initialize` handshake (up to `2025-11-25`) and stateless (`2026-07-28`).

To publish a release, set the same version in `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml` and `package.json`, then push a tag:

```bash
git tag v0.1.0 && git push origin v0.1.0
```

GitHub Actions builds the app for Apple Silicon and Intel and attaches it to the release, where the installer picks it up.

## License

[MIT](LICENSE)
