#!/bin/bash
# Agent Surface installer for macOS / установка Agent Surface на macOS
#
#   curl -fsSL https://raw.githubusercontent.com/qwertymypass/agent-surface/main/install.sh | bash
#   curl -fsSL …/install.sh | bash -s -- --connect
#
# Совместим с bash 3.2 из macOS. Весь код в функциях, а main вызывается последней строкой:
# оборванная загрузка ничего не выполнит.
#
# Рекурсивных удалений здесь нет намеренно: всё лишнее переезжает во временную папку,
# которую macOS очищает сама, так что ошибка в пути не сотрёт чужие файлы.
set -euo pipefail

REPO="${AGENT_SURFACE_REPO:-qwertymypass/agent-surface}"
ASSET="Agent-Surface-macos.zip"
# Переопределяются для зеркал и тестов.
RELEASE_URL="${AGENT_SURFACE_RELEASE_URL:-https://github.com/$REPO/releases/latest/download}"
SOURCE_URL="${AGENT_SURFACE_SOURCE_URL:-https://codeload.github.com/$REPO/tar.gz/refs/heads/main}"

NAME="agent-surface"
PORT="${AGENT_SURFACE_PORT:-4390}"
MCP_URL="http://127.0.0.1:$PORT/mcp"
INSTALL_DIR="${AGENT_SURFACE_INSTALL_DIR:-/Applications}"
APP="$INSTALL_DIR/Agent Surface.app"

CLAUDE_SKILLS="${CLAUDE_CONFIG_DIR:-$HOME/.claude}/skills"
CODEX_DIR="${CODEX_HOME:-$HOME/.codex}"
OPENCODE_SKILLS="$HOME/.config/opencode/skills"
CURSOR_DIR="$HOME/.cursor"
ANTIGRAVITY_SKILLS="$HOME/.gemini/config/skills"

RUSSIAN=""
WORK=""

# say "English" "Русский"
say() { if [ -n "$RUSSIAN" ]; then printf '%s\n' "$2"; else printf '%s\n' "$1"; fi; }
fail() { say "Error: $1" "Ошибка: $2" >&2; exit 1; }
has() { command -v "$1" >/dev/null 2>&1; }

usage() {
  say "Usage: install.sh [options]
  --connect       connect all detected agents without asking
  --no-connect    do not touch agent configs
  --from-source   build locally instead of downloading a release
  --no-launch     do not open the app after installing
  --uninstall     remove the app and its agent connections" \
"Использование: install.sh [параметры]
  --connect       подключить всех найденных агентов без вопроса
  --no-connect    не трогать конфиги агентов
  --from-source   собрать на месте, а не скачивать релиз
  --no-launch     не открывать приложение после установки
  --uninstall     удалить приложение и подключения к агентам"
}

# ---------------------------------------------------------------- приложение

download_release() {
  say "Downloading the latest release…" "Скачиваю последний релиз…"
  curl -fsSL --retry 2 -o "$WORK/$ASSET" "$RELEASE_URL/$ASSET" 2>/dev/null || return 1
  curl -fsSL --retry 2 -o "$WORK/$ASSET.sha256" "$RELEASE_URL/$ASSET.sha256" ||
    fail "the release has no checksum file" "в релизе нет файла с контрольной суммой"
  (cd "$WORK" && shasum -a 256 -c "$ASSET.sha256" >/dev/null 2>&1) ||
    fail "checksum mismatch, the download is damaged" "контрольная сумма не совпала, загрузка повреждена"
  mkdir "$WORK/app"
  ditto -x -k "$WORK/$ASSET" "$WORK/app"
  BUILT="$WORK/app/Agent Surface.app"
}

build_from_source() {
  local missing="" dir here
  xcode-select -p >/dev/null 2>&1 || missing="$missing
  Xcode Command Line Tools: xcode-select --install"
  has cargo || missing="$missing
  Rust 1.94+: https://rustup.rs"
  has npm || missing="$missing
  Node.js 22.18+: https://nodejs.org"
  [ -z "$missing" ] || fail "to build from source, install:$missing" "для сборки из исходников установите:$missing"

  here="$(cd "$(dirname "${BASH_SOURCE[0]:-.}")" 2>/dev/null && pwd || true)"
  if [ -f "${BASH_SOURCE[0]:-}" ] && [ -f "$here/src-tauri/tauri.conf.json" ]; then
    dir="$here"
  else
    dir="$WORK/source"
    mkdir "$dir"
    curl -fsSL --retry 2 "$SOURCE_URL" | tar -xz -C "$dir" --strip-components 1 ||
      fail "could not download the source code" "не удалось скачать исходники"
  fi
  say "Building from source, this takes a few minutes…" "Собираю из исходников, это займёт несколько минут…"
  if ! (cd "$dir" && npm ci --no-fund --no-audit && npx tauri build --bundles app) >"$WORK/build.log" 2>&1 </dev/null; then
    tail -30 "$WORK/build.log" >&2
    fail "the build failed" "сборка не удалась"
  fi
  BUILT="${CARGO_TARGET_DIR:-$dir/src-tauri/target}/release/bundle/macos/Agent Surface.app"
}

# Останавливает только приложение из этой папки. Процессы `watch` не трогает: они переподключатся сами.
stop_app() {
  pkill -TERM -f "^$APP/Contents/MacOS/agent-surface\$" 2>/dev/null || return 0
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    pgrep -f "^$APP/Contents/MacOS/agent-surface\$" >/dev/null || return 0
    sleep 0.3
  done
}

install_app() {
  codesign --verify --deep "$BUILT" 2>/dev/null ||
    fail "the app signature is broken" "подпись приложения повреждена"
  mkdir -p "$INSTALL_DIR" 2>/dev/null || true
  [ -w "$INSTALL_DIR" ] || fail \
    "no write access to $INSTALL_DIR. Try: AGENT_SURFACE_INSTALL_DIR=~/Applications" \
    "нет прав на запись в $INSTALL_DIR. Попробуйте: AGENT_SURFACE_INSTALL_DIR=~/Applications"
  stop_app
  # Старая версия уходит в сторону и возвращается, если новую не удалось скопировать.
  if [ -e "$APP" ]; then mv "$APP" "$WORK/previous.app"; fi
  if ! ditto "$BUILT" "$APP"; then
    if [ -e "$APP" ]; then mv "$APP" "$WORK/incomplete.app"; fi
    if [ -e "$WORK/previous.app" ]; then mv "$WORK/previous.app" "$APP"; fi
    fail "could not copy the app" "не удалось скопировать приложение"
  fi
  say "Installed: $APP" "Установлено: $APP"
}

launch_app() {
  # LaunchServices не передаёт окружение терминала, поэтому настройки указываем явно.
  local vars=()
  if [ -n "${AGENT_SURFACE_PORT:-}" ]; then vars+=(--env "AGENT_SURFACE_PORT=$AGENT_SURFACE_PORT"); fi
  if [ -n "${AGENT_SURFACE_HOME:-}" ]; then vars+=(--env "AGENT_SURFACE_HOME=$AGENT_SURFACE_HOME"); fi
  open -n ${vars[@]+"${vars[@]}"} "$APP"
  for _ in $(seq 40); do
    if curl -fs -m 2 "http://127.0.0.1:$PORT/health" 2>/dev/null | grep -q "\"$NAME\""; then
      say "Running. Look for the icon in the menu bar." "Запущено. Иконка в menu bar, справа вверху."
      return
    fi
    sleep 0.3
  done
  fail "the app did not start on port $PORT" "приложение не ответило на порту $PORT"
}

# ---------------------------------------------------------------- агенты

AGENTS="claude codex opencode cursor antigravity"

title() {
  case "$1" in
    claude) echo "Claude Code" ;; codex) echo "Codex" ;; opencode) echo "OpenCode" ;;
    cursor) echo "Cursor" ;; antigravity) echo "Antigravity" ;;
  esac
}

detected() {
  case "$1" in
    cursor) [ -d "$CURSOR_DIR" ] ;;
    antigravity) has agy ;;
    *) has "$1" ;;
  esac
}

skill_dir() {
  case "$1" in
    claude) echo "$CLAUDE_SKILLS" ;; codex) echo "$CODEX_DIR/skills" ;; opencode) echo "$OPENCODE_SKILLS" ;;
    cursor) echo "$CURSOR_DIR/skills" ;; antigravity) echo "$ANTIGRAVITY_SKILLS" ;;
  esac
}

# У Cursor нет CLI для MCP. JXA есть в любой macOS и правит JSON без сторонних программ.
# cursor_config set|remove
cursor_config() {
  osascript -l JavaScript - "$1" "$CURSOR_DIR/mcp.json" "$NAME" "$MCP_URL" <<'JXA' >/dev/null 2>&1
function run([action, path, name, url]) {
  ObjC.import("Foundation");
  const files = $.NSFileManager.defaultManager;
  let config = {};
  if (files.fileExistsAtPath(path)) {
    const text = $.NSString.stringWithContentsOfFileEncodingError(path, $.NSUTF8StringEncoding, null).js;
    if (text.trim()) config = JSON.parse(text); // битый файл: ошибка, ничего не пишем
  } else if (action === "remove") return;
  config.mcpServers = config.mcpServers || {};
  if (action === "set") config.mcpServers[name] = { url };
  else delete config.mcpServers[name];
  const out = $(JSON.stringify(config, null, 2) + "\n");
  if (!out.writeToFileAtomicallyEncodingError(path, true, $.NSUTF8StringEncoding, null)) throw new Error("write");
}
JXA
}

# Все команды с </dev/null: иначе CLI прочитает остаток скрипта из `curl | bash`.
register() {
  case "$1" in
    claude)
      claude mcp get "$NAME" </dev/null >/dev/null 2>&1 ||
        claude mcp add --transport http --scope user "$NAME" "$MCP_URL" </dev/null >/dev/null 2>&1 ;;
    codex)
      codex mcp add "$NAME" --url "$MCP_URL" </dev/null >/dev/null 2>&1 || return 1
      # По умолчанию Codex обрывает инструмент через 60 секунд, а ask_window ждёт человека.
      if ! grep -A6 "^\[mcp_servers\.$NAME\]" "$CODEX_DIR/config.toml" | grep -q tool_timeout_sec; then
        perl -0pi -e "s/(\\[mcp_servers\\.$NAME\\]\\n)/\${1}tool_timeout_sec = 900\\n/" "$CODEX_DIR/config.toml"
      fi ;;
    opencode) opencode mcp add "$NAME" --global --url "$MCP_URL" </dev/null >/dev/null 2>&1 ;;
    cursor) cursor_config set ;;
    antigravity) agy mcp add "$NAME" "$MCP_URL" </dev/null >/dev/null 2>&1 ;;
  esac
}

unregister() {
  case "$1" in
    claude) claude mcp remove --scope user "$NAME" </dev/null >/dev/null 2>&1 ;;
    codex) codex mcp remove "$NAME" </dev/null >/dev/null 2>&1 ;;
    cursor) cursor_config remove ;;
    antigravity) agy mcp remove "$NAME" </dev/null >/dev/null 2>&1 ;;
    opencode)
      say "OpenCode: remove \"$NAME\" from ~/.config/opencode/opencode.json yourself, its CLI cannot do it" \
        "OpenCode: удалите \"$NAME\" из ~/.config/opencode/opencode.json сами, его CLI этого не умеет" ;;
  esac
}

connect_agents() {
  local mode="$1" found="" names="" agent answer skill="$APP/Contents/Resources/skills/$NAME/SKILL.md"
  for agent in $AGENTS; do
    if detected "$agent"; then
      found="$found $agent"
      names="$names${names:+, }$(title "$agent")"
    fi
  done
  if [ "$mode" = no ] || [ -z "$found" ]; then
    say "MCP address for your agents: $MCP_URL" "Адрес MCP для агентов: $MCP_URL"
    return
  fi
  if [ "$mode" = ask ]; then
    # stdin занят скриптом, поэтому спрашиваем напрямую у терминала.
    if ! { : </dev/tty; } 2>/dev/null; then
      say "Found: $names. To connect them, run again with --connect" \
        "Найдены: $names. Чтобы подключить, запустите ещё раз с --connect"
      return
    fi
    say "Connect to $names? This adds an MCP server and a skill to their settings. [Y/n]" \
      "Подключить к $names? В их настройки добавятся MCP-сервер и скилл. [Y/n]"
    read -r answer </dev/tty || answer=n
    case "$answer" in
      "" | [Yy]* | [Дд]*) ;;
      *) say "Skipped. MCP address: $MCP_URL" "Пропускаю. Адрес MCP: $MCP_URL"; return ;;
    esac
  fi
  for agent in $found; do
    if register "$agent"; then
      mkdir -p "$(skill_dir "$agent")/$NAME"
      cp "$skill" "$(skill_dir "$agent")/$NAME/SKILL.md"
      say "Connected: $(title "$agent")" "Подключено: $(title "$agent")"
    else
      say "Could not connect $(title "$agent"), add it by hand: $MCP_URL" \
        "Не удалось подключить $(title "$agent"), добавьте вручную: $MCP_URL"
    fi
  done
  say "Restart open agent sessions to pick it up." "Перезапустите открытые сессии агентов, чтобы они увидели сервер."
}

uninstall() {
  local agent dir
  stop_app
  if [ -e "$APP" ]; then mv "$APP" "$WORK/"; fi
  for agent in $AGENTS; do
    dir="$(skill_dir "$agent")/$NAME"
    if [ -f "$dir/SKILL.md" ]; then
      unregister "$agent" || true
      rm -f "$dir/SKILL.md"
      rmdir "$dir" 2>/dev/null || true # непустую папку оставляем: в ней чужие файлы
    fi
  done
  say "Removed. Your windows and drawings are still in ~/.agent-surface" \
    "Удалено. Ваши окна и рисунки остались в ~/.agent-surface"
}

# ----------------------------------------------------------------

main() {
  local connect=ask source="" launch=1 remove=""
  case "${AGENT_SURFACE_LANG:-$(defaults read -g AppleLanguages 2>/dev/null | sed -n 2p)}" in *ru*) RUSSIAN=1 ;; esac
  while [ $# -gt 0 ]; do
    case "$1" in
      --connect) connect=yes ;;
      --no-connect) connect=no ;;
      --from-source) source=1 ;;
      --no-launch) launch="" ;;
      --uninstall) remove=1 ;;
      -h | --help) usage; return ;;
      *) usage >&2; return 2 ;;
    esac
    shift
  done

  [ "$(uname -s)" = Darwin ] || fail "Agent Surface works only on macOS" "Agent Surface работает только на macOS"
  WORK="$(mktemp -d)"
  if [ -n "$remove" ]; then uninstall; return; fi
  [ "$(sw_vers -productVersion | cut -d. -f1)" -ge 13 ] || fail "macOS 13 or newer is required" "нужна macOS 13 или новее"

  if [ -n "$source" ]; then
    build_from_source
  elif ! download_release; then
    say "No ready-made release found." "Готового релиза нет."
    build_from_source
  fi
  install_app
  if [ -n "$launch" ]; then launch_app; fi
  connect_agents "$connect"
}

main "$@"
