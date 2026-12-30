// A chart's rows: what it draws, as numbers in one unit each (named in the
// column's title), for a screen reader's table in a chart's place.

/** The rows a chart draws: its columns' titles and a row of plain values each. */
export interface ChartRows {
  columns: string[];
  rows: (string | number | null)[][];
}

/** `rows` as a clipboard holds a table: as text (tabs and line breaks in a cell are spaces) and as HTML. */
export function tableOf(rows: string[][]): { text: string; html: string } {
  const plain = (s: string) => s.replace(/[\t\r\n]+/g, " ");
  const safe = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
  const line = (tag: string) => (r: string[]) => `<tr>${r.map((c) => `<${tag}>${safe(c)}</${tag}>`).join("")}</tr>`;
  const [head, ...body] = rows;
  return {
    text: rows.map((r) => r.map(plain).join("\t")).join("\n"),
    html: `<meta charset="utf-8"><table><thead>${head ? line("th")(head) : ""}</thead><tbody>${body.map(line("td")).join("")}</tbody></table>`,
  };
}
