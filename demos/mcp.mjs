// Минимальный MCP-клиент поверх fetch: ровно то, что делает харнесс.
const PORT = process.env.AGENT_SURFACE_PORT ?? 4390;
const URL = `http://127.0.0.1:${PORT}/mcp`;
/** Подпись в заголовке окна. Настоящий агент называет себя и свой проект. */
const AGENT = { name: "Демо", project: "agent-surface" };
const OPENS = new Set(["open_window", "ask_window"]);
let id = 0;

async function rpc(method, params) {
  let response;
  try {
    response = await fetch(URL, {
      method: "POST",
      headers: {
        "content-type": "application/json",
        accept: "application/json, text/event-stream",
        "mcp-protocol-version": "2025-11-25",
      },
      body: JSON.stringify({ jsonrpc: "2.0", id: ++id, method, params }),
    });
  } catch {
    console.error(`Agent Surface не отвечает на ${URL}. Запустите приложение и повторите.`);
    process.exit(1);
  }
  const body = await response.text();
  // ask_window отвечает потоком SSE; итог всегда в последнем событии.
  const json = response.headers.get("content-type")?.startsWith("text/event-stream")
    ? body.split("\n").filter((line) => line.startsWith("data: ")).at(-1).slice(6)
    : body;
  const { result, error } = JSON.parse(json);
  if (error) throw new Error(error.message);
  return result;
}

export async function tool(name, args = {}) {
  const result = await rpc("tools/call", { name, arguments: OPENS.has(name) ? { agent: AGENT, ...args } : args });
  if (result.isError) throw new Error(result.content[0].text);
  return result.structuredContent;
}
