// An operation's requests in time, and a run in a sentence.

import { computed, signal, View } from "nsh";
import { Button as BaseButton } from "nsh/base";
import { Area, Bar, Plot, PlotAxis } from "nsh/base/plot";
import { bytes, count, duration, factor, percent } from "../../format";
import { t } from "../../i18n";
import { programsOf, tookMs } from "../../signals";
import type { Coverage, Profile, RecordSummary } from "../../types";
import { pressedRow, AXIS_LABEL, CROSS_BAND, CROSS_LINE, ChartNote, ChartTip, GUTTER, GUTTER_CHARS, axisName, HEADROOM, INACTIVE, LABEL, Legend, MOTION, STRIP, TICK_ROOM, groupName, pct, rowsHeight, statusTone, tipValue, tones, tail, TimeAxis, BARS, TIP } from "./system";
import { TEXT } from "../kit";

/** An operation's requests in time: a bar from each one's start to its end, so waits and overlaps show. */
/** A key as a row's name: its last two parts (`…/manifest/00012.json`). */
const short = (key: string) => {
  const parts = key.split("/").filter(Boolean);
  return parts.length > 2 ? `…/${parts.slice(-2).join("/")}` : key;
};

/** The part of a request's bar in which it waited for the program to send its body. */
const SENT = { fill: "fill-muted-foreground", swatch: "bg-muted-foreground" } as const;

/** How many requests the waterfall draws, a row each at the one pitch. */
const WATERFALL_ROWS = 12;

/** A part of a multipart upload that held it up: one that took at least this many times its siblings' median, and
 * at least `STRAGGLER_MS` (a few milliseconds over a median of one is no straggler). */
export const STRAGGLER = { times: 2, leastMs: 100 } as const;

/** The parts of an upload (its `UploadPart`s) that straggled, by id, each with how many times the parts' median it
 * took; none where it has fewer than three parts. Of the parts that were stored: a 2xx (no `<Error>` in it), the last
 * attempt of each part number (a fast 503 or a retry is not a part's time). */
export function stragglersOf(records: RecordSummary[]): Map<number, number> {
  const last = new Map<number | string, RecordSummary>();
  for (const r of records) {
    if (r.kind !== "UploadPart" || r.status === null || r.status < 200 || r.status >= 300 || r.errorIn2xx) continue;
    // (a part with no number known stands alone)
    const k = r.part ?? `#${r.id}`;
    const was = last.get(k);
    if (!was || new Date(r.time).getTime() >= new Date(was.time).getTime()) last.set(k, r);
  }
  const parts = [...last.values()];
  const out = new Map<number, number>();
  if (parts.length < 3) return out;
  const ms = parts.map(tookMs).sort((a, b) => a - b);
  const mid = ms.length >> 1;
  const median = ms.length % 2 ? ms[mid] : (ms[mid - 1] + ms[mid]) / 2;
  if (median <= 0) return out;
  for (const r of parts) if (tookMs(r) >= STRAGGLER.times * median && tookMs(r) >= STRAGGLER.leastMs) out.set(r.id, tookMs(r) / median);
  return out;
}

export function Waterfall(props: { records: RecordSummary[]; onRecord?: (id: number) => void; /** the parts that held an upload up, by id, with how many times the median each took: said at their bar's end, and the slowest drawn when not all can be */ stragglers?: Map<number, number> }) {
  // a loop, not a spread: an operation may hold more requests than a call takes arguments
  const t0 = computed(() => props.records.reduce((m, r) => Math.min(m, new Date(r.time).getTime()), Infinity));
  /** With stragglers and more requests than rows: the slowest (the stragglers among them), in time order. */
  const slowest = () => !!props.stragglers?.size && props.records.length > WATERFALL_ROWS;
  const shown = computed(() => {
    if (!slowest()) return props.records.slice(0, WATERFALL_ROWS);
    const keep = new Set([...props.records].sort((a, b) => tookMs(b) - tookMs(a)).slice(0, WATERFALL_ROWS).map((r) => r.id));
    return props.records.filter((r) => keep.has(r.id));
  });
  const rows = computed(() =>
    // the first few (or the slowest), in the order the list below has them: a bar is its row
    shown().map((r) => {
      const s = new Date(r.time).getTime() - t0();
      // the wait for the first byte, then the body: one bar in two shades
      const first = r.firstByteMs != null && r.firstByteMs < r.latencyMs ? r.firstByteMs : null;
      const late = props.stragglers?.get(r.id);
      return { id: r.id, op: r.kind, target: r.target, start: s, firstEnd: s + (first ?? Math.max(r.latencyMs, 0.3)), sentEnd: s + programsOf(r).sending, sending: programsOf(r).sending, end: s + Math.max(r.latencyMs, 0.3), part: r.part, tone: statusTone(r.status, r.errorIn2xx), status: r.status, ms: r.latencyMs, took: tookMs(r), first, late: late === undefined ? "" : t("waterfall.times", { n: factor(late) }) };
    }));
  // a row by its key's end; where two rows would read the same, by both ends of the key, and requests of one object
  // (an upload's parts) by what each of them is
  const names = computed(() => {
    const twice = (of: string[]) => new Set(of.filter((x, i) => of.indexOf(x) !== i));
    const keys = rows().map((r) => short(r.target));
    const ends = keys.map((k) => tail(k, GUTTER_CHARS));
    const [sameKey, sameEnd] = [twice(keys), twice(ends)];
    return keys.map((k, i) => (sameKey.has(k) ? `${rows()[i].op}${rows()[i].part ? ` ${rows()[i].part}` : ""}` : sameEnd.has(ends[i]) ? axisName(k) : ends[i]));
  });
  const hovered = signal<number | null>(null);
  const end = () => Math.max(...rows().map((r) => r.end), 1);
  const tip = () => {
    const r = hovered() === null ? null : rows()[hovered()!];
    return r ? { title: `${r.status ?? "—"} ${r.op}`, lines: [r.target, `+${duration(r.start)} · ${duration(r.took)}`, ...(r.first != null ? [t("waterfall.firstByte", { ms: duration(r.first - r.sending) })] : []), ...(r.sending >= 0.1 ? [t("waterfall.sending", { ms: duration(r.sending) })] : []), ...(r.late ? [t("waterfall.straggler", { n: r.late })] : [])] } : null;
  };
  // a request that waited for its body, a twentieth of its time or more: the program's part of its bar
  const anySent = () => rows().some((r) => r.sending >= Math.max(0.1, r.ms / 20));
  const anyFirst = () => rows().some((r) => r.first != null);
  return (
    <If when={props.records.length > 1}>
      <BaseButton
        testID="waterfall"
        accessibilityLabel={t("profile.waterfallText", { n: props.records.length, time: duration(end()) })}
        disabled={!props.onRecord}
        onPress={() => {
          // the bar under the pointer; with Return (no pointer), the first
          const i = pressedRow(hovered(), rows());
          const r = i === null ? null : rows()[i];
          if (r) props.onRecord?.(r.id);
        }}
      >
        <Plot
          data={rows()}
          yScale={{ type: "band", ...BARS.rows }}
          // (room after a straggler's bar for what it says)
          xScale={{ type: "linear", domain: [0, end() * (rows().some((r) => r.late) ? 1.15 : 1)] }}
          colorScale={tones()}
          accessibilityLabel={t("profile.waterfallText", { n: props.records.length, time: duration(end()) })}
          accessibilityValue={tipValue(tip())}
          appearGeneration={props.records[0]?.id}
          motion={MOTION}
          crossLineClass={CROSS_BAND}
          tooltipPlacement="pointer"
          tooltipOffset={10}
          tooltipContent={<ChartTip tip={tip()} />}
          onHoverChange={({ index }) => hovered.set(index)}
          class={`${TICK_ROOM} ${GUTTER}`}
          style={{ height: rowsHeight(rows().length) }}
        >
          {/* the body's part a lighter shade of the bar, the wait for its first byte the full one */}
          {/* a part that held its upload up says how many times the parts' median it took, at its bar's end */}
          <Bar base="start" value="end" color="tone" cornerRadii={TIP.span} inactiveOpacity={INACTIVE} stagger={0.4} style={anyFirst() ? { opacity: 0.45 } : undefined} label={(_, i) => rows()[i]?.late ?? ""} labelClass={LABEL.bar} />
          <If when={anyFirst()}>
            <Bar base="start" value="firstEnd" color="tone" cornerRadii={TIP.span} inactiveOpacity={INACTIVE} stagger={0.4} />
          </If>
          <If when={anySent()}>
            <Bar base="start" value="sentEnd" class={SENT.fill} cornerRadii={TIP.span} inactiveOpacity={INACTIVE} stagger={0.4} />
          </If>
          {/* (in the face every axis name is in, which the gutter's characters are reckoned for: a mono key outgrew it
              in Chinese, cut at its end as well as its start) */}
          <PlotAxis placement="left" format={(i) => names()[i] ?? ""} labelClass={AXIS_LABEL} />
          {/* from the operation's first request: lengths of time, on the one axis's ticks */}
          <TimeAxis domain={[0, end()]} lengths />
        </Plot>
        <If when={anyFirst() || props.records.length > WATERFALL_ROWS}>
          <Legend gutter items={anyFirst() ? [...(anySent() ? [{ label: t("waterfall.sendingKey"), swatch: SENT.swatch }] : []), { label: t("waterfall.firstByteKey"), swatch: "bg-bar" }, { label: t("waterfall.bodyKey"), swatch: "bg-bar/45" }] : []}>
            <If when={props.records.length > WATERFALL_ROWS}>
              <ChartNote>{slowest() ? t("waterfall.slowest", { n: WATERFALL_ROWS, of: count(props.records.length) }) : t("waterfall.more", { n: props.records.length - WATERFALL_ROWS })}</ChartNote>
            </If>
          </Legend>
        </If>
      </BaseButton>
    </If>
  );
}

// --- an object's bytes, as its ranged reads covered them -------------------------------

/** The sentence under the coverage strip: what the ranged reads came to against the object's size. */
export const coverageSaid = (c: Coverage) =>
  t(c.again > 0 ? "coverage.text" : "coverage.textOnce", { reads: count(c.reads), read: bytes(c.readBytes), size: bytes(c.size), times: factor(c.readBytes / Math.max(1, c.size)), again: percent(c.again / Math.max(1, c.size)) });

/** An object's bytes from its first to its last, as the run's ranged reads of it covered them: how many reads each
 * stretch had (a step: once in the quantity's colour, more than once in the second's), what none read left on the
 * track. Its sentence says what they came to against the object's size. */
export function RangeCoverage(props: { coverage: Coverage }) {
  const c = () => props.coverage;
  // a step at each stretch's start, and back to none where the next does not begin at its end
  const rows = () => {
    const out: { x: number; n: number; from: number; to: number }[] = [];
    let at = 0;
    for (const s of c().spans) {
      if (s.from > at) out.push({ x: at, n: 0, from: at, to: s.from - 1 });
      out.push({ x: s.from, n: s.times, from: s.from, to: s.to });
      at = s.to + 1;
    }
    if (at < c().size) out.push({ x: at, n: 0, from: at, to: c().size - 1 });
    // the step's last level held to the object's end
    const last = out[out.length - 1];
    if (last) out.push({ ...last, x: c().size });
    return out.map((r) => ({ ...r, once: Math.min(r.n, 1), again: Math.max(r.n, 1) }));
  };
  const top = () => Math.max(2, ...c().spans.map((s) => s.times)) * HEADROOM.plot;
  const hovered = signal<number | null>(null);
  const tip = () => {
    const r = hovered() === null ? null : rows()[hovered()!];
    return r ? { title: `${bytes(r.from)} – ${bytes(r.to + 1)}`, lines: [r.n === 0 ? t("coverage.none") : t("coverage.times", { n: r.n })] } : null;
  };
  return (
    <View class="gap-2">
      <Plot
        testID="range-coverage"
        data={rows()}
        xScale={{ type: "linear", domain: [0, c().size] }}
        yScale={{ type: "linear", domain: [0, top()] }}
        accessibilityLabel={coverageSaid(c())}
        accessibilityValue={tipValue(tip())}
        appearGeneration={c().size}
        motion={MOTION}
        crossLineClass={CROSS_LINE}
        tooltipPlacement="pointer"
        tooltipOffset={10}
        tooltipContent={<ChartTip tip={tip()} />}
        onHoverChange={({ index }) => hovered.set(index)}
        class={`${TICK_ROOM} ${STRIP} w-full`}
      >
        <Area x="x" y0={0} y1="once" curve="stepAfter" class="fill-chart-1" hoverDotClass="hidden" />
        <Area x="x" y0={1} y1="again" curve="stepAfter" class="fill-chart-4" hoverDotClass="hidden" />
        {/* the object from its first byte to its last: its size at the end */}
        <PlotAxis tickValues={[0, c().size]} format={(v) => bytes(v)} labelClass={LABEL.bucket} />
      </Plot>
      <Legend items={[{ label: t("coverage.once"), swatch: "bg-chart-1" }, ...(c().again > 0 ? [{ label: t("coverage.again"), swatch: "bg-chart-4" }] : [])]} />
    </View>
  );
}

// --- what a run comes to, in a sentence ------------------------------------------

/** Whether a run's requests have times (a CloudTrail file's have none). */
export const timed = (p: Profile | null | undefined) => p?.timed !== false;
/** Whether how many requests were in flight at once is known, and so the waiting: not of a log's, to the second. */
export const overlaps = (p: Profile | null | undefined) => timed(p) && !p?.wholeSeconds;

