import { useId, useState, type ReactNode } from "react";

import { isObject } from "../json.ts";
import { useBind, useSurface } from "./context.ts";
import type {
  ButtonNode, CellStatus, ChecklistNode, InputNode, MatrixNode, RatingNode, SelectNode, SliderNode, TextareaNode,
} from "./types.ts";

/** Группа с подписью для наборов переключателей. */
function Group({ label, children }: { label?: string; children: ReactNode }) {
  return (
    <fieldset className="field">
      {label && <legend>{label}</legend>}
      {children}
    </fieldset>
  );
}

export function Checklist({ node }: { node: ChecklistNode }) {
  const [value, set] = useBind(node.bind);
  const { disabled } = useSurface();
  const checked = isObject(value) ? value : {};
  return (
    <Group label={node.label}>
      <div className="checklist">
        {node.items.map((item) => (
          <label key={item.id} className="check">
            <input
              type="checkbox"
              checked={checked[item.id] === true}
              disabled={disabled}
              onChange={(e) => set({ [item.id]: e.target.checked })}
            />
            <span>
              {item.label ?? item.id}
              {item.hint && <small className="muted">{item.hint}</small>}
            </span>
          </label>
        ))}
      </div>
    </Group>
  );
}

const NEXT: Record<CellStatus, CellStatus> = { todo: "wip", wip: "done", done: "todo" };
const STATUS_LABEL: Record<CellStatus, string> = { todo: "не начато", wip: "в работе", done: "готово" };

function StatusIcon({ status }: { status: CellStatus }) {
  return (
    <svg viewBox="0 0 18 18" width="18" height="18" aria-hidden="true">
      {status === "todo" && <circle cx="9" cy="9" r="6.5" fill="none" stroke="currentColor" strokeWidth="1.5" />}
      {status === "wip" && (
        <>
          <circle cx="9" cy="9" r="6.5" fill="none" stroke="currentColor" strokeWidth="1.5" />
          <path d="M9 5a4 4 0 0 1 0 8z" fill="currentColor" />
        </>
      )}
      {status === "done" && (
        <>
          <circle cx="9" cy="9" r="7.25" fill="currentColor" />
          <path d="M5.8 9.2l2.2 2.2 4.2-4.6" fill="none" stroke="var(--surface)" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round" />
        </>
      )}
    </svg>
  );
}

/** state[bind] = { cells: { строка: { колонка: статус } }, focus: { строка: true } } */
export function Matrix({ node }: { node: MatrixNode }) {
  const [value, set] = useBind(node.bind);
  const { disabled } = useSurface();
  const cells = isObject(value) && isObject(value.cells) ? value.cells : {};
  const focus = isObject(value) && isObject(value.focus) ? value.focus : {};
  const statusOf = (row: string, column: string): CellStatus => {
    const status = isObject(cells[row]) ? cells[row][column] : undefined;
    return status === "wip" || status === "done" ? status : "todo";
  };
  return (
    <Group label={node.label}>
      <div className="table-scroll">
        <table className="matrix">
          <thead>
            <tr>
              <td />
              {node.columns.map((column) => (
                <th key={column.id} scope="col" style={{ width: `${64 / node.columns.length}%` }}>{column.label ?? column.id}</th>
              ))}
            </tr>
          </thead>
          <tbody>
            {node.rows.map((row) => {
              const rowLabel = row.label ?? row.id;
              const starred = focus[row.id] === true;
              return (
                <tr key={row.id} data-focus={starred || undefined}>
                  <th scope="row">
                    <button
                      type="button"
                      className="star"
                      aria-pressed={starred}
                      aria-label={`В фокусе: ${rowLabel}`}
                      title={starred ? "Убрать из фокуса" : "Взять в фокус"}
                      disabled={disabled}
                      onClick={() => set({ focus: { [row.id]: starred ? null : true } })}
                    >
                      <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
                        <path d="M8 1.8l1.9 3.9 4.3.6-3.1 3 .7 4.2L8 11.5l-3.8 2 .7-4.2-3.1-3 4.3-.6z" strokeWidth="1.3" strokeLinejoin="round" />
                      </svg>
                    </button>
                    <span>{rowLabel}</span>
                  </th>
                  {node.columns.map((column) => {
                    const status = statusOf(row.id, column.id);
                    return (
                      <td key={column.id}>
                        <button
                          type="button"
                          className="cell"
                          data-status={status}
                          aria-label={`${rowLabel}, ${column.label ?? column.id}: ${STATUS_LABEL[status]}`}
                          title={STATUS_LABEL[status]}
                          disabled={disabled}
                          onClick={() => set({ cells: { [row.id]: { [column.id]: NEXT[status] } } })}
                        >
                          <StatusIcon status={status} />
                        </button>
                      </td>
                    );
                  })}
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </Group>
  );
}

export function Rating({ node }: { node: RatingNode }) {
  const [value, set] = useBind(node.bind);
  const { disabled } = useSurface();
  const name = useId();
  return (
    <Group label={node.label}>
      <div className="rating">
        {[1, 2, 3, 4, 5].map((n) => (
          <label key={n} data-filled={(typeof value === "number" && n <= value) || undefined}>
            <input type="radio" name={name} checked={value === n} disabled={disabled} onChange={() => set(n)} />
            {n}
          </label>
        ))}
      </div>
      {(node.low || node.high) && (
        <div className="scale muted">
          <span>{node.low}</span>
          <span>{node.high}</span>
        </div>
      )}
    </Group>
  );
}

export function Slider({ node }: { node: SliderNode }) {
  const [value, set] = useBind(node.bind);
  const { disabled } = useSurface();
  const { min = 0, max = 100, step = 1, unit } = node;
  const touched = typeof value === "number";
  const current = touched ? value : (min + max) / 2;
  const fill = max > min ? ((Math.min(max, Math.max(min, current)) - min) / (max - min)) * 100 : 0;
  return (
    <label className="field">
      <span className="field-head">
        <span className="field-label">{node.label}</span>
        {/* Нетронутый ползунок не притворяется ответом. */}
        <output className={touched ? "slider-value" : "slider-value muted"}>
          {touched ? `${current.toLocaleString("ru-RU")}${unit ? ` ${unit}` : ""}` : "не выбрано"}
        </output>
      </span>
      <input
        type="range"
        min={min}
        max={max}
        step={step}
        value={current}
        disabled={disabled}
        data-untouched={!touched || undefined}
        style={{ "--fill": `${fill}%` } as React.CSSProperties}
        onChange={(e) => set(Number(e.target.value))}
      />
    </label>
  );
}

export function Select({ node }: { node: SelectNode }) {
  const [value, set] = useBind(node.bind);
  const { disabled } = useSurface();
  const name = useId();
  const options = node.options.map((o) => (typeof o === "string" ? { value: o, label: o } : { value: o.value, label: o.label ?? o.value }));
  const compact = options.length <= 4 && options.reduce((sum, o) => sum + o.label.length, 0) <= 44;

  if (compact) {
    return (
      <Group label={node.label}>
        <div className="segmented">
          {options.map((o) => (
            <label key={o.value}>
              <input type="radio" name={name} checked={value === o.value} disabled={disabled} onChange={() => set(o.value)} />
              {o.label}
            </label>
          ))}
        </div>
      </Group>
    );
  }
  return (
    <label className="field">
      {node.label && <span className="field-label">{node.label}</span>}
      <select value={typeof value === "string" ? value : ""} disabled={disabled} onChange={(e) => set(e.target.value)}>
        <option value="" disabled>Выберите</option>
        {options.map((o) => <option key={o.value} value={o.value}>{o.label}</option>)}
      </select>
    </label>
  );
}

export function Input({ node }: { node: InputNode }) {
  const [value, set] = useBind(node.bind);
  const { disabled } = useSurface();
  const numeric = node.inputType === "number";
  // Черновик хранит промежуточный ввод вроде «1.», который число не сохранит.
  const [draft, setDraft] = useState("");
  const stored = typeof value === "string" || typeof value === "number" ? String(value) : "";
  const shown = numeric && draft !== "" && Number(draft) === value ? draft : stored;
  return (
    <label className="field">
      {node.label && <span className="field-label">{node.label}</span>}
      <input
        type={node.inputType ?? "text"}
        step={numeric ? "any" : undefined}
        value={shown}
        placeholder={node.placeholder}
        disabled={disabled}
        onChange={(e) => {
          const text = e.target.value;
          setDraft(text);
          set(numeric ? (text === "" ? null : Number(text)) : text);
        }}
      />
    </label>
  );
}

export function Textarea({ node }: { node: TextareaNode }) {
  const [value, set] = useBind(node.bind);
  const { disabled } = useSurface();
  return (
    <label className="field">
      {node.label && <span className="field-label">{node.label}</span>}
      <textarea
        rows={node.rows ?? 4}
        value={typeof value === "string" ? value : ""}
        placeholder={node.placeholder}
        disabled={disabled}
        onChange={(e) => set(e.target.value)}
      />
    </label>
  );
}

export function ActionButton({ node }: { node: ButtonNode }) {
  const { disabled, onAction } = useSurface();
  return (
    <button
      type="button"
      className="button"
      data-variant={node.variant ?? "default"}
      disabled={disabled}
      onClick={() => onAction({ action: node.action, ...(node.value === undefined ? {} : { value: node.value }) })}
    >
      {node.label}
    </button>
  );
}
