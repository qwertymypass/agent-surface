import type { Json } from "../json.ts";

export type Spec = { kind: "schema"; root: Node } | { kind: "html"; html: string };

export type Tone = "neutral" | "accent" | "success" | "warning" | "danger";
export type CellStatus = "todo" | "wip" | "done";

export interface Item {
  id: string;
  label?: string;
}

export interface Series {
  name?: string;
  data: (number | null)[];
}

interface Field {
  bind: string;
  label?: string;
}

// --- раскладка
export interface StackNode { type: "stack"; children: Node[]; direction?: "vertical" | "horizontal"; gap?: number }
export interface GridNode { type: "grid"; children: Node[]; columns?: number; gap?: number }
export interface CardNode { type: "card"; children: Node[]; title?: string; subtitle?: string }
export interface SectionNode { type: "section"; children: Node[]; title?: string; description?: string }
export interface TabsNode { type: "tabs"; tabs: { label: string; children: Node[] }[]; bind?: string }
export interface DividerNode { type: "divider"; label?: string }

// --- отображение: значение либо в spec, либо в state по ключу bind
export interface TextNode { type: "text"; text?: string; bind?: string; tone?: Tone; size?: "small" | "normal" | "large" }
export interface MarkdownNode { type: "markdown"; text?: string; bind?: string }
export interface BadgeNode { type: "badge"; text?: string; bind?: string; tone?: Tone }
export interface MetricNode {
  type: "metric";
  label: string;
  value?: string | number;
  unit?: string;
  delta?: string;
  /** 0–100 */
  progress?: number;
  tone?: Tone;
  bind?: string;
}
export interface ChartNode {
  type: "chart";
  variant?: "line" | "bar";
  title?: string;
  labels?: string[];
  series?: Series[];
  height?: number;
  bind?: string;
}

// --- ввод
export interface ChecklistNode extends Field { type: "checklist"; items: (Item & { hint?: string })[] }
export interface MatrixNode extends Field { type: "matrix"; rows: Item[]; columns: Item[] }
export interface RatingNode extends Field { type: "rating"; low?: string; high?: string }
export interface SliderNode extends Field { type: "slider"; min?: number; max?: number; step?: number; unit?: string }
export interface SelectNode extends Field { type: "select"; options: (string | { value: string; label?: string })[] }
export interface InputNode extends Field { type: "input"; placeholder?: string; inputType?: "text" | "number" | "date" | "time" }
export interface TextareaNode extends Field { type: "textarea"; placeholder?: string; rows?: number }
/** state[bind] = { shapes: { id: Shape } }, см. shapes.ts */
export interface CanvasNode extends Field { type: "canvas"; height?: number }
export interface ButtonNode {
  type: "button";
  label: string;
  action: string;
  value?: Json;
  variant?: "default" | "primary" | "danger";
}

export type Node =
  | StackNode | GridNode | CardNode | SectionNode | TabsNode | DividerNode
  | TextNode | MarkdownNode | BadgeNode | MetricNode | ChartNode
  | ChecklistNode | MatrixNode | RatingNode | SliderNode | SelectNode | InputNode | TextareaNode | CanvasNode | ButtonNode;
