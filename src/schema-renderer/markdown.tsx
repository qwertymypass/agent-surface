import type { ReactNode } from "react";

/**
 * Небольшое подмножество Markdown: заголовки, списки, таблицы, цитаты, код, ссылки.
 * Собирает React-элементы, а не HTML-строку, поэтому разметка агента не может внедрить скрипт.
 */
export function Markdown({ source }: { source: string }) {
  return <div className="markdown">{blocks(source.replace(/\r\n?/g, "\n").split("\n"))}</div>;
}

const FENCE = /^\s*```/;
const HEADING = /^(#{1,4})\s+(.*)$/;
const RULE = /^\s*([-*_])(\s*\1){2,}\s*$/;
const QUOTE = /^\s*>\s?/;
const BULLET = /^\s*[-*+]\s+/;
const ORDERED = /^\s*\d+[.)]\s+/;
const TABLE_RULE = /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$/;

function blocks(lines: string[]): ReactNode[] {
  const out: ReactNode[] = [];
  let i = 0;
  /** Забирает подряд идущие строки, подходящие под образец. */
  const take = (pattern: RegExp) => {
    const taken: string[] = [];
    while (i < lines.length && pattern.test(lines[i])) taken.push(lines[i++].replace(pattern, ""));
    return taken;
  };
  const isTable = (at: number) => lines[at].includes("|") && TABLE_RULE.test(lines[at + 1] ?? "") && lines[at + 1].includes("|");

  while (i < lines.length) {
    const line = lines[i];
    const key = out.length;
    const heading = HEADING.exec(line);
    if (!line.trim()) {
      i++;
    } else if (FENCE.test(line)) {
      const code: string[] = [];
      for (i++; i < lines.length && !FENCE.test(lines[i]); i++) code.push(lines[i]);
      i++;
      out.push(<pre key={key}><code>{code.join("\n")}</code></pre>);
    } else if (heading) {
      const Tag = `h${Math.min(heading[1].length + 1, 5)}` as "h2" | "h3" | "h4" | "h5";
      out.push(<Tag key={key}>{inline(heading[2])}</Tag>);
      i++;
    } else if (RULE.test(line)) {
      out.push(<hr key={key} />);
      i++;
    } else if (QUOTE.test(line)) {
      out.push(<blockquote key={key}>{blocks(take(QUOTE))}</blockquote>);
    } else if (BULLET.test(line)) {
      out.push(<ul key={key}>{take(BULLET).map((item, n) => <li key={n}>{inline(item)}</li>)}</ul>);
    } else if (ORDERED.test(line)) {
      const start = parseInt(line.trim(), 10);
      out.push(<ol key={key} start={start}>{take(ORDERED).map((item, n) => <li key={n}>{inline(item)}</li>)}</ol>);
    } else if (isTable(i)) {
      const head = cells(line);
      const rows: string[][] = [];
      for (i += 2; i < lines.length && lines[i].includes("|"); i++) rows.push(cells(lines[i]));
      out.push(
        <div className="table-scroll" key={key}>
          <table>
            <thead><tr>{head.map((cell, n) => <th key={n}>{inline(cell)}</th>)}</tr></thead>
            <tbody>
              {rows.map((row, r) => <tr key={r}>{head.map((_, n) => <td key={n}>{inline(row[n] ?? "")}</td>)}</tr>)}
            </tbody>
          </table>
        </div>,
      );
    } else {
      const text = [line];
      const starts = [FENCE, HEADING, RULE, QUOTE, BULLET, ORDERED];
      for (i++; i < lines.length && lines[i].trim() && !starts.some((p) => p.test(lines[i])) && !isTable(i); i++) {
        text.push(lines[i]);
      }
      out.push(<p key={key}>{inline(text.join("\n"))}</p>);
    }
  }
  return out;
}

const cells = (line: string) => line.trim().replace(/^\||\|$/g, "").split("|").map((cell) => cell.trim());

const INLINE = /`([^`]+)`|\*\*(.+?)\*\*|~~(.+?)~~|\*([^*\s][^*]*)\*|(?<!\w)_([^_\s][^_]*)_(?!\w)|\[([^\]]+)\]\(([^)\s]+)\)/;

function inline(text: string): ReactNode[] {
  const out: ReactNode[] = [];
  let rest = text;
  for (let match = INLINE.exec(rest); match; match = INLINE.exec(rest)) {
    if (match.index > 0) out.push(rest.slice(0, match.index));
    const [whole, code, bold, strike, star, underscore, label, href] = match;
    const key = out.length;
    if (code) out.push(<code key={key}>{code}</code>);
    else if (bold) out.push(<strong key={key}>{inline(bold)}</strong>);
    else if (strike) out.push(<s key={key}>{inline(strike)}</s>);
    else if (star ?? underscore) out.push(<em key={key}>{inline(star ?? underscore)}</em>);
    else if (/^https?:\/\//i.test(href)) {
      out.push(<a key={key} href={href} target="_blank" rel="noreferrer">{inline(label)}</a>);
    } else out.push(label);
    rest = rest.slice(match.index + whole.length);
  }
  if (rest) out.push(rest);
  return out;
}
