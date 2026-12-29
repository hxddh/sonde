// What each output was made of and what became of it, and a finding as a picture: its objects, and what was done to them.

import { computed, signal } from "nsh";
import { Button as BaseButton } from "nsh/base";
import { count, duration } from "../../format";
import { t } from "../../i18n";
import { say } from "../../phrases";
import type { Evidence, Lineage, Why } from "../../types";
import { SimpleTable, textual } from "../kit";
import { fileOf, filesApart, Rows } from "./arrived";
import { type Mark, pieces, seen, upper } from "./objects";
import { type Picked, picksPlace } from "./picked";
import { type LegendItem, pressedRow, rowsHeight, TimeAxis } from "./system";

type Output = Lineage["outputs"][number];

export const hasLineage = (w: Why | null | undefined) => (w?.lineage?.outputs.length ?? 0) > 0;
export const lineageSaid = (l: Lineage) => upper(say(l.phrases, l.text));
export const lineageLegend = (l: Lineage): LegendItem[] => [
  { label: t("lineage.made"), swatch: "bg-chart-2" },
  { label: t("lineage.stood"), swatch: "bg-chart-1" },
  ...(l.stale + l.lost > 0 ? [{ label: t("lineage.wrong"), swatch: "bg-status-server" }] : []),
];
const staleOf = (o: Output) => o.inputs.reduce((least: number | null, i) => (i.staleMs === undefined ? least : Math.min(least ?? i.staleMs, i.staleMs)), null);
const version = (n: number) => (n === 0 ? t("lineage.before") : t("lives.version", { n }));
const inputSaid = (i: Output["inputs"][number]) => `${fileOf(i.key)} · ${version(i.version)}${i.staleMs === undefined ? "" : ` · ${t("lineage.staleAt", { at: duration(i.staleMs) })}`}`;
const fateSaid = (o: Output) => t(`lineage.${o.fate}`, { at: o.toMs === undefined ? "" : `+${duration(o.toMs)}` });

/** An output a row, over the run's time: from the first thing read for it to its write, then for as long as it stood.
 * Red from when an input was replaced to the write, and for as long as what nothing ever read was there. */
export function LineageRows(props: { why: Why; picked: Picked | null; onPick: (p: Picked | null) => void }) {
  const l = () => props.why.lineage!;
  const rows = () => l().outputs;
  const most = () => Math.max(1e-9, l().toMs);
  const lit = (o: Output) => !props.picked || (o.place !== undefined && picksPlace(props.picked, o.place, props.why));
  const marks = (o: Output): (Mark & { tone: string })[] => {
    const from = Math.min(o.wroteMs, ...o.inputs.map((i) => i.readMs));
    const stale = staleOf(o);
    const end = o.toMs ?? most();
    return [
      { ...seen({ from, to: stale === null ? o.wroteMs : Math.max(from, stale) }, most()), tone: "computing" },
      ...(stale === null ? [] : [{ ...seen({ from: Math.max(from, stale), to: o.wroteMs }, most()), tone: "failed" }]),
      { ...seen({ from: o.wroteMs, to: end }, most()), tone: o.fate === "lost" ? "failed" : "store" },
    ];
  };
  const laid = computed(() => rows().map((o) => pieces(marks(o).map((m) => (lit(o) ? m : { ...m, tone: "around" })), "track", 0, most())));
  const names = computed(() => new Map(filesApart(rows().map((o) => o.key)).map((n, i) => [rows()[i], n])));
  const hovered = signal<number | null>(null);
  const label = () => lineageSaid(l());
  return (
    <If when={!textual()} else={<SimpleTable columns={[t("lineage.output"), t("lineage.inputs"), t("lineage.written"), t("lineage.became")]} end={[2]} rows={rows().map((o) => [o.key, o.inputs.map(inputSaid).join("; "), `+${duration(o.wroteMs)}`, fateSaid(o)])} />}>
      <BaseButton
        testID="lineage-press"
        accessibilityLabel={label()}
        onPress={() => {
          const i = pressedRow(hovered(), rows(), (o) => o.inputs.length);
          const place = i === null ? undefined : rows()[i].place;
          if (place) props.onPick(props.picked && "place" in props.picked && props.picked.place === place ? null : { place });
        }}
        class="rounded-(--radius)"
      >
        <Rows
          testID="lineage"
          rows={rows()}
          laid={laid()}
          most={most()}
          height={rowsHeight(rows().length)}
          name={(o) => names().get(o) ?? fileOf(o.key)}
          tip={(o) => ({ title: o.key, lines: [...o.inputs.slice(0, 5).map(inputSaid), ...(o.inputs.length + (o.moreInputs ?? 0) > 5 ? [t("lineage.more", { n: count(o.inputs.length + (o.moreInputs ?? 0) - 5) })] : []), fateSaid(o), ...(o.place ? [o.place] : [])] })}
          label={label()}
          axis={() => <TimeAxis domain={[0, most()]} />}
          onHover={(i) => hovered.set(i)}
        />
      </BaseButton>
    </If>
  );
}

// --- a finding, drawn ---

type Did = Evidence["rows"][number]["marks"][number]["did"];
const DID: Record<Did, { tone: string; swatch: string }> = {
  read: { tone: "store", swatch: "bg-chart-1" },
  wrote: { tone: "computing", swatch: "bg-chart-2" },
  deleted: { tone: "waiting", swatch: "bg-chart-4" },
  failed: { tone: "failed", swatch: "bg-status-server" },
  listed: { tone: "around", swatch: "bg-state-around" },
  looked: { tone: "around", swatch: "bg-state-around" },
};
/** The least of the picture a request takes: a few of them, some milliseconds each, over seconds. */
const LEAST = 0.02;

export const evidenceLegend = (e: Evidence): LegendItem[] => (["read", "wrote", "deleted", "failed", "listed", "looked"] as const).filter((d) => e.rows.some((r) => r.marks.some((m) => m.did === d))).map((d) => ({ label: t(`evidence.${d}`), swatch: DID[d].swatch }));
export const evidenceSaid = (e: Evidence) => t("evidence.text", { n: count(e.rows.reduce((n, r) => n + r.marks.length, 0)), objects: count(e.rows.length) });

/** A finding's objects, a row each, and what was done to them from the first of it to the last. */
export function EvidencePicture(props: { evidence: Evidence }) {
  const all = () => props.evidence.rows.flatMap((r) => r.marks);
  const names = computed(() => new Map(filesApart(props.evidence.rows.map((r) => r.on)).map((n, i) => [props.evidence.rows[i], n])));
  const from = () => Math.min(...all().map((m) => m.fromMs));
  const most = () => Math.max(1e-6, Math.max(...all().map((m) => m.toMs)) - from());
  const laid = computed(() =>
    props.evidence.rows.map((r) => {
      // (each begins after the one before it: a write a moment after a read is seen beside it)
      let at = 0;
      const least = most() * Math.min(LEAST, 1 / Math.max(1, r.marks.length));
      const marks = r.marks.map((m) => {
        const start = Math.min(Math.max(m.fromMs - from(), at), most() - least);
        const end = Math.max(m.toMs - from(), start + least);
        at = end + least / 4;
        return { from: start, to: end, tone: DID[m.did].tone };
      });
      return pieces(marks, "track", 0, most());
    }),
  );
  const line = (m: Evidence["rows"][number]["marks"][number]) => `#${m.request} ${t(`evidence.${m.did}`)} · +${duration(m.fromMs)}${m.place ? ` · ${m.place}` : ""}`;
  return (
    <If when={!textual()} else={<SimpleTable columns={[t("lives.object"), t("evidence.what")]} rows={props.evidence.rows.flatMap((r) => r.marks.map((m) => [r.on, line(m)]))} />}>
      <Rows
        testID="evidence"
        rows={props.evidence.rows}
        laid={laid()}
        most={most()}
        height={rowsHeight(props.evidence.rows.length)}
        name={(r) => names().get(r) ?? fileOf(r.on)}
        tip={(r) => ({ title: r.on, lines: [...r.marks.slice(0, 8).map(line), ...(r.marks.length > 8 ? [t("lineage.more", { n: count(r.marks.length - 8) })] : [])] })}
        label={evidenceSaid(props.evidence)}
        axis={() => <TimeAxis domain={[0, most()]} lengths />}
        onHover={() => {}}
      />
    </If>
  );
}
