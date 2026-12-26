import { Canvas } from "./Canvas.tsx";
import { Chart } from "./Chart.tsx";
import { SurfaceContext, type Surface } from "./context.ts";
import { Badge, MarkdownBlock, Metric, Text } from "./display.tsx";
import { ActionButton, Checklist, Input, Matrix, Rating, Select, Slider, Textarea } from "./interactive.tsx";
import { Card, Divider, Grid, Section, Stack, Tabs } from "./layout.tsx";
import type { Node } from "./types.ts";

export function SchemaRenderer({ root, ...surface }: Surface & { root: Node }) {
  return (
    <SurfaceContext value={surface}>
      <NodeView node={root} />
    </SurfaceContext>
  );
}

export function Nodes({ nodes }: { nodes: Node[] }) {
  // Ключ по bind удерживает фокус, когда агент вставляет узлы выше поля ввода.
  const used = new Map<string, number>();
  return nodes.map((node) => {
    const base = `${node.type}:${"bind" in node ? node.bind : ""}`;
    const n = used.get(base) ?? 0;
    used.set(base, n + 1);
    return <NodeView key={`${base}:${n}`} node={node} />;
  });
}

function NodeView({ node }: { node: Node }) {
  switch (node.type) {
    case "stack": return <Stack node={node} />;
    case "grid": return <Grid node={node} />;
    case "card": return <Card node={node} />;
    case "section": return <Section node={node} />;
    case "tabs": return <Tabs node={node} />;
    case "divider": return <Divider node={node} />;
    case "text": return <Text node={node} />;
    case "markdown": return <MarkdownBlock node={node} />;
    case "badge": return <Badge node={node} />;
    case "metric": return <Metric node={node} />;
    case "chart": return <Chart node={node} />;
    case "checklist": return <Checklist node={node} />;
    case "matrix": return <Matrix node={node} />;
    case "rating": return <Rating node={node} />;
    case "slider": return <Slider node={node} />;
    case "select": return <Select node={node} />;
    case "input": return <Input node={node} />;
    case "textarea": return <Textarea node={node} />;
    case "canvas": return <Canvas node={node} />;
    case "button": return <ActionButton node={node} />;
    default: return node satisfies never;
  }
}
