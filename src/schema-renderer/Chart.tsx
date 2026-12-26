import { useEffect, useRef, useState } from "react";

import { isObject, type Json } from "../json.ts";
import { useLive } from "./context.ts";
import type { ChartNode, Series } from "./types.ts";

/** Больше серий цветом надёжно не различить: столько проверенных токенов в theme.css. */
const MAX_SERIES = 6;
const PAD = { top: 12, right: 16, bottom: 24 };

/** Круглые деления оси, всегда включающие ноль. */
function ticks(values: number[]): number[] {
  const low = Math.min(0, ...values);
  const high = Math.max(0, ...values);
  const raw = (high - low || 1) / 4;
  const power = 10 ** Math.floor(Math.log10(raw));
  const step = [1, 2, 2.5, 5, 10].find((m) => m * power >= raw)! * power;
  const out: number[] = [];
  for (let n = Math.floor(low / step); n * step < high + step; n++) out.push(Number((n * step).toPrecision(12)));
  return out;
}

/** Столбик со скруглённым концом и прямым основанием. */
function barPath(x: number, width: number, base: number, end: number): string {
  const r = Math.min(4, width / 2, Math.abs(base - end));
  const s = end < base ? 1 : -1;
  return `M${x} ${base}V${end + s * r}Q${x} ${end} ${x + r} ${end}H${x + width - r}Q${x + width} ${end} ${x + width} ${end + s * r}V${base}Z`;
}

/** Линия с разрывами на месте пропусков. */
function linePath(points: (readonly [number, number] | null)[]): string {
  let pen = "M";
  return points.map((p) => {
    if (!p) {
      pen = "M";
      return "";
    }
    const command = `${pen}${p[0]} ${p[1]}`;
    pen = "L";
    return command;
  }).join("");
}

export function Chart({ node }: { node: ChartNode }) {
  const live = useLive(node.bind, null) as Json;
  const data = isObject(live) ? { ...node, ...(live as Partial<ChartNode>) } : node;
  const series = (data.series ?? []).filter((s): s is Series => Array.isArray(s?.data)).slice(0, MAX_SERIES);
  const count = Math.max(0, ...series.map((s) => s.data.length));
  const labels = Array.from({ length: count }, (_, i) => data.labels?.[i] ?? String(i + 1));

  const box = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(0);
  const [hover, setHover] = useState<number | null>(null);
  useEffect(() => {
    const observer = new ResizeObserver(([entry]) => setWidth(entry.contentRect.width));
    observer.observe(box.current!);
    return () => observer.disconnect();
  }, []);

  const values = series.flatMap((s) => s.data).filter((v): v is number => typeof v === "number" && Number.isFinite(v));
  const height = Math.max(120, Math.min(600, node.height ?? 200));
  const scale = ticks(values);
  const [low, high] = [scale[0], scale[scale.length - 1]];
  const format = (v: number) => v.toLocaleString("ru-RU", { notation: high >= 10_000 ? "compact" : "standard", maximumFractionDigits: 2 });
  const left = 12 + Math.max(...scale.map((t) => format(t).length)) * 7;
  const plot = Math.max(0, width - left - PAD.right);
  const band = plot / Math.max(1, count);
  const y = (v: number) => PAD.top + (1 - (v - low) / (high - low)) * (height - PAD.top - PAD.bottom);
  const x = (i: number) => left + band * (i + 0.5);
  // Подписи прореживаем, чтобы они не наезжали друг на друга.
  const longest = Math.max(1, ...labels.map((l) => l.length));
  const every = Math.max(1, Math.ceil((longest * 7 + 10) / Math.max(1, band)));
  const color = (i: number) => `var(--series-${i + 1})`;
  const bar = Math.max(1, Math.min(24, (band * 0.7) / Math.max(1, series.length) - 2));
  const isBar = data.variant === "bar";
  const active = hover !== null && hover < count ? hover : null;

  return (
    <figure className="chart">
      {(data.title || series.length > 1) && (
        <figcaption>
          {data.title && <span className="field-label">{data.title}</span>}
          {series.length > 1 && (
            <span className="legend muted">
              {series.map((s, i) => (
                <span key={i}><i style={{ background: color(i) }} />{s.name ?? `Серия ${i + 1}`}</span>
              ))}
            </span>
          )}
        </figcaption>
      )}
      <div
        ref={box}
        className="chart-box"
        style={{ height }}
        onPointerMove={(e) => {
          const at = Math.floor((e.clientX - e.currentTarget.getBoundingClientRect().left - left) / band);
          setHover(at >= 0 && at < count ? at : null);
        }}
        onPointerLeave={() => setHover(null)}
      >
        {values.length === 0 && <p className="placeholder">Нет данных</p>}
        {width > 0 && values.length > 0 && (
          <svg width={width} height={height} aria-hidden="true">
            {scale.map((t) => (
              <g key={t}>
                <line x1={left} x2={width - PAD.right} y1={y(t)} y2={y(t)} stroke={t === 0 ? "var(--text-3)" : "var(--border)"} />
                <text x={left - 8} y={y(t) + 4} textAnchor="end">{format(t)}</text>
              </g>
            ))}
            {labels.map((label, i) => i % every === 0 && (
              <text key={i} x={x(i)} y={height - 6} textAnchor="middle">{label}</text>
            ))}
            {active !== null && (isBar
              ? <rect x={left + band * active} y={PAD.top} width={band} height={height - PAD.top - PAD.bottom} fill="var(--text)" opacity="0.06" />
              : <line x1={x(active)} x2={x(active)} y1={PAD.top} y2={height - PAD.bottom} stroke="var(--text-3)" />)}
            {series.map((s, si) => {
              if (isBar) {
                const start = -((bar + 2) * series.length - 2) / 2 + si * (bar + 2);
                return s.data.map((v, i) => typeof v === "number" && v !== 0 && (
                  <path key={`${si}-${i}`} d={barPath(x(i) + start, bar, y(0), y(v))} fill={color(si)} />
                ));
              }
              const points = s.data.map((v, i) => (typeof v === "number" ? ([x(i), y(v)] as const) : null));
              const last = points.findLast((p) => p !== null);
              const marked = active !== null ? points[active] : last;
              return (
                <g key={si}>
                  <path d={linePath(points)} fill="none" stroke={color(si)} strokeWidth="2" strokeLinejoin="round" strokeLinecap="round" />
                  {marked && <circle cx={marked[0]} cy={marked[1]} r="4" fill={color(si)} stroke="var(--surface)" strokeWidth="2" />}
                </g>
              );
            })}
          </svg>
        )}
        {active !== null && (
          <div className="tooltip" style={x(active) > width / 2 ? { right: width - x(active) + 12 } : { left: x(active) + 12 }}>
            <span className="muted">{labels[active]}</span>
            {series.map((s, i) => (
              <span key={i}>
                <i style={{ background: color(i) }} />
                <b>{typeof s.data[active] === "number" ? s.data[active].toLocaleString("ru-RU") : "—"}</b>
                {series.length > 1 && <span className="muted">{s.name ?? `Серия ${i + 1}`}</span>}
              </span>
            ))}
          </div>
        )}
      </div>
      {/* Те же данные для VoiceOver: SVG от него скрыт. */}
      <table className="visually-hidden">
        <caption>{data.title ?? "Данные графика"}</caption>
        <thead><tr><td />{series.map((s, i) => <th key={i} scope="col">{s.name ?? `Серия ${i + 1}`}</th>)}</tr></thead>
        <tbody>
          {labels.map((label, i) => (
            <tr key={i}><th scope="row">{label}</th>{series.map((s, n) => <td key={n}>{s.data[i] ?? "—"}</td>)}</tr>
          ))}
        </tbody>
      </table>
    </figure>
  );
}
