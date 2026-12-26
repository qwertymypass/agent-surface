import { useId, useState } from "react";

import { patchFor, read } from "../json.ts";
import { useSurface } from "./context.ts";
import { Nodes } from "./SchemaRenderer.tsx";
import type { CardNode, DividerNode, GridNode, SectionNode, StackNode, TabsNode } from "./types.ts";

export function Stack({ node }: { node: StackNode }) {
  return (
    <div className="stack" data-direction={node.direction ?? "vertical"} style={{ gap: node.gap }}>
      <Nodes nodes={node.children} />
    </div>
  );
}

export function Grid({ node }: { node: GridNode }) {
  const columns = Math.max(1, Math.min(12, node.columns ?? 2));
  // Колонка не уже 150px: в узком окне сетка сама уменьшает их число.
  const min = `max(150px, calc(${100 / columns}% - var(--gap)))`;
  return (
    <div className="grid" style={{ gridTemplateColumns: `repeat(auto-fit, minmax(min(100%, ${min}), 1fr))`, gap: node.gap }}>
      <Nodes nodes={node.children} />
    </div>
  );
}

export function Card({ node }: { node: CardNode }) {
  return (
    <section className="card">
      {(node.title || node.subtitle) && (
        <header>
          {node.title && <h3>{node.title}</h3>}
          {node.subtitle && <p className="muted">{node.subtitle}</p>}
        </header>
      )}
      <Nodes nodes={node.children} />
    </section>
  );
}

export function Section({ node }: { node: SectionNode }) {
  return (
    <section className="section">
      {(node.title || node.description) && (
        <header>
          {node.title && <h2>{node.title}</h2>}
          {node.description && <p className="muted">{node.description}</p>}
        </header>
      )}
      <Nodes nodes={node.children} />
    </section>
  );
}

export function Divider({ node }: { node: DividerNode }) {
  return node.label ? <div className="divider">{node.label}</div> : <hr />;
}

export function Tabs({ node }: { node: TabsNode }) {
  const { state, onPatch } = useSurface();
  const [local, setLocal] = useState(node.tabs[0]?.label);
  const id = useId();
  const wanted = node.bind ? read(state, node.bind) : local;
  const active = Math.max(0, node.tabs.findIndex((tab) => tab.label === wanted));
  const select = (index: number) => {
    const { label } = node.tabs[index];
    if (node.bind) onPatch(patchFor(node.bind, label));
    else setLocal(label);
  };

  const onKeyDown = (event: React.KeyboardEvent<HTMLDivElement>) => {
    const step = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
    if (!step) return;
    const next = (active + step + node.tabs.length) % node.tabs.length;
    select(next);
    (event.currentTarget.children[next] as HTMLElement).focus();
  };

  return (
    <div className="tabs">
      <div className="segmented" role="tablist" onKeyDown={onKeyDown}>
        {node.tabs.map((tab, i) => (
          <button
            key={i}
            type="button"
            role="tab"
            id={`${id}-tab-${i}`}
            aria-controls={`${id}-panel`}
            aria-selected={i === active}
            tabIndex={i === active ? 0 : -1}
            onClick={() => select(i)}
          >
            {tab.label}
          </button>
        ))}
      </div>
      <div className="stack" role="tabpanel" id={`${id}-panel`} aria-labelledby={`${id}-tab-${active}`} key={active}>
        <Nodes nodes={node.tabs[active]?.children ?? []} />
      </div>
    </div>
  );
}
