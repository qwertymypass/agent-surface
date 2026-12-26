import { isObject, type Json } from "../json.ts";
import { useLive } from "./context.ts";
import { Markdown } from "./markdown.tsx";
import type { BadgeNode, MarkdownNode, MetricNode, TextNode } from "./types.ts";

const show = (value: Json | undefined): string =>
  value === undefined || value === null ? "" : typeof value === "object" ? JSON.stringify(value) : String(value);

export function Text({ node }: { node: TextNode }) {
  const text = show(useLive(node.bind, node.text));
  return (
    <p className="text" data-tone={node.tone} data-size={node.size}>
      {text}
    </p>
  );
}

export function MarkdownBlock({ node }: { node: MarkdownNode }) {
  return <Markdown source={show(useLive(node.bind, node.text))} />;
}

export function Badge({ node }: { node: BadgeNode }) {
  return (
    <span className="badge" data-tone={node.tone ?? "neutral"}>
      {show(useLive(node.bind, node.text))}
    </span>
  );
}

/** В state может лежать просто значение или объект `{value, progress, delta, tone}`. */
export function Metric({ node }: { node: MetricNode }) {
  const live = useLive(node.bind, node.value);
  const { value, progress, delta, tone } = isObject(live as Json)
    ? { ...node, ...(live as Partial<MetricNode>) }
    : { ...node, value: live as string | number | undefined };
  const percent = typeof progress === "number" ? Math.max(0, Math.min(100, progress)) : null;
  return (
    <div className="metric" data-tone={tone ?? "accent"}>
      <span className="muted">{node.label}</span>
      <span className="metric-value">
        {typeof value === "number" ? value.toLocaleString("ru-RU") : (value ?? "—")}
        {node.unit && <small> {node.unit}</small>}
      </span>
      {percent !== null && (
        <span className="meter" role="progressbar" aria-label={node.label} aria-valuenow={percent} aria-valuemin={0} aria-valuemax={100}>
          <i style={{ width: `${percent}%` }} />
        </span>
      )}
      {delta && <small className="muted">{delta}</small>}
    </div>
  );
}
