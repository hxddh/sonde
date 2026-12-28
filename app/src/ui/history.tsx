// A run's History: did the change work? This run held to what holds its
// program (CI), against the run before (or its baseline: two runs compared,
// their charts inline), under faults, and the program over its runs.

import { effect, List, resource, Scroll, signal, Text, untracked, View } from "nsh";
import { DatePicker, DiffView, TextView } from "nsh/base";
import { now } from "../clock";
import { bytes, costColumn, count, date, day, duration, factor, hm, moments } from "../format";
import { t } from "../i18n";
import { say } from "../phrases";
import { scenarioLabel, trialDone } from "../trials";
import { running } from "../run";
import { liveTrial, stopTrial, trialNotes, trialNow, trying } from "./trial";
import { api, asError } from "../native";
import { copy, offerCommands, report, runsChanged, runsTick } from "../store";
import type { CodeChange, GitStamp, HeldBy, ProgramHistory, RunPoint, TomlPlan, Trend, Trial } from "../types";
import { Icon } from "./icon";
import { ModalBody, Actions, Await, Badge, Button, Card, Choice, CONTROL, Disclosure, Empty, ICON, ListRow, Modal, Muted, Notice, PageHeader, POPUP, POPUP_MOTION, Prose, Section, SimpleTable, Title, textual, SIZES, TEXT, WIDTH } from "./kit";
import { Chart, commitText, cost, makeupLegend, makeupRows, makeupSaid, RunMakeup, RunTrend } from "./plots";
import { StoreCoverage } from "./coverage";
import { capital, programOf, scrubCommand } from "./runview";
import { Comparison } from "./compare";
import { runName } from "./manage";

export { scenarioLabel };


export const STANDING = { survived: "ok", leftovers: "ok", told: "ok", degraded: "warn", broke: "fail", untested: "quiet", unclear: "quiet", refused: "refused" } as const;

/** When a verdict was given: its time of day where that is today, else its day and time. */
const moment = (at: string) => {
  const d = new Date(at);
  return !Number.isNaN(d.getTime()) && d.toDateString() === new Date(now()).toDateString() ? hm(at) : date(at);
};

/** A scenario's verdicts over the program's runs, in a few words, when there are two or more: how many of
 * them stood as the last did and since when — "Broke in 3 of 3 runs, since 08:33", or "Survived in 1 of 3
 * runs, since 08:40; broke before". */
export function trialSince(x: Trial): string | null {
  const h = x.history ?? [];
  const last = h[h.length - 1];
  if (!last || h.length < 2) return null;
  const word = (s: Trial["standing"]) => t(`trial.${s}`).toLowerCase();
  let i = h.length - 1;
  while (i >= 0 && h[i].standing === last.standing) i--;
  const streak = h.length - 1 - i;
  const at = moment(h[i + 1].at);
  const said = i >= 0 ? t("trial.sinceChanged", { now: word(last.standing), at, k: count(streak), n: count(h.length), was: word(h[i].standing) }) : t("trial.sinceSame", { now: word(last.standing), at, k: count(streak), n: count(h.length) });
  return said.charAt(0).toUpperCase() + said.slice(1);
}

/** A scenario of a trial as the verdicts list it: its verdict once it has one (`trial`), else how it stands so
 * far; `onOpen` opens its own run. */
export interface VerdictRow {
  scenario: string;
  trial: Trial | null;
  state: "waiting" | "running" | "done";
  onOpen?: () => void;
}

/** What a trial found, in figures: the faults and their retries (and those
 * no retry was owed for), the wait before a retry, what it did to the load
 * and to the run's time. What went wrong is said once, by its reasons
 * ([`trialReasons`]). What the verdict does not say (whether the waits were
 * jittered, with too few of them) is left unsaid. */
export function trialText(x: Trial): string {
  const d = x.data;
  if (d) {
    const p = (key: string, args: Record<string, string> = {}) => say([{ key: `trial.data.${key}`, args }], "");
    const most = x.standing === "leftovers" ? d.wrong.reduce((a, b) => (b.extra >= a.extra ? b : a)) : null;
    const left = most ? p("leftovers", { n: count(d.wrong.length), key: most.key ?? "", most: count(most.extra) }) : "";
    if (d.stopped !== undefined && d.stopped !== null) {
      const right = d.tried - d.stopped - d.wrong.length;
      return p("denied", { tried: count(d.tried) }) + (d.stopped ? p("denied.stopped", { n: count(d.stopped) }) : "") + (right > 0 && x.standing !== "unclear" ? p("denied.right", { n: count(right) }) : "") + (left ? left : (d.told ? p("denied.told", { n: count(d.told) }) : "") + (d.wrong.length > (d.told ?? 0) ? p("denied.wrong", { n: count(d.wrong.length - (d.told ?? 0)) }) : ""));
    }
    const done = x.scenario === "crash" ? p(d.tried === d.writes ? "crash.all" : "crash", { tried: count(d.tried), writes: count(d.writes) }) : p("copies");
    const found = left ? left : d.wrong.length ? (x.scenario === "crash" ? p("wrong", { n: count(d.wrong.length) }) : "") : d.tried && x.standing !== "unclear" ? p("same", { n: count(d.objects) }) : "";
    return done + found + (d.varying && x.standing !== "unclear" ? p("varying", { n: count(d.varying) }) : "");
  }
  const parts: string[] = [];
  if (x.faults > 0) parts.push(x.retried === x.faults ? t("trial.allRetried", { n: count(x.faults) }) : t("trial.retried", { n: count(x.faults), m: count(x.retried) }));
  if (x.notRetryable) parts.push(t("trial.notRetryable", { n: count(x.notRetryable) }));
  if (x.retryMode) parts.push(t("trial.retryMode", { mode: x.retryMode }));
  if (x.backoffMs) {
    const [lo, , hi] = x.backoffMs;
    // jittered or in step only where the verdict says which
    parts.push(hi - lo < 1 ? t("trial.after", { t: duration(lo) }) : t(x.jitter === undefined || x.jitter === null ? "trial.afterRange" : x.jitter ? "trial.afterJitter" : "trial.afterStep", { lo: duration(lo), hi: duration(hi) }));
  }
  // sent again sooner than the store's x-amz-retry-after asked
  if (x.retryAfterEarly && x.retryAfterMs) parts.push(t("trial.retryAfterEarly", { n: count(x.retryAfterEarly), t: duration(x.retryAfterMs) }));
  if (x.delayed) parts.push(t("trial.delayed", { n: count(x.delayed) }));
  // more requests than the clean run: so many times its load; fewer: the two counts (never "0.1×")
  if (x.cleanRequests > 0 && x.requests > x.cleanRequests) parts.push(t("trial.load", { x: factor(x.requests / x.cleanRequests) }));
  if (x.cleanRequests > 0 && x.requests < x.cleanRequests) parts.push(t("trial.loadFewer", { n: count(x.requests), of: count(x.cleanRequests) }));
  // how long it took against the clean run, once that is more than a blink apart
  if (x.wallMs && x.cleanWallMs && Math.abs(x.wallMs - x.cleanWallMs) >= Math.max(50, x.cleanWallMs * 0.1)) parts.push(t("trial.took", { t: duration(x.wallMs), clean: duration(x.cleanWallMs) }));
  if (x.wroteTwice > 0) parts.push(t("trial.twice", { n: count(x.wroteTwice) }));
  return parts.join(" · ");
}

/** A verdict's scenario as it was asked for: its id, and how hard it pressed when that was more than once (`slowdown:3`, what `sonde run --trial=` takes). */
export const trialAsked = (x: Trial): string => (x.times && x.times > 1 ? `${x.scenario}:${x.times}` : x.scenario);

/** Why a trial is not "survived", a sentence each, in the reader's language.
 * The one place each of these is said: [`trialText`] is the figures only. */
export function trialReasons(x: Trial): string[] {
  return (x.finding?.why ?? []).map((said) => say(said.map((p) => ({ key: p.key, args: p.args ?? {} })), "")).filter(Boolean);
}

/** A verdict in a line: the scenario and its id, why it is not "survived" (or what it found) and how it stood
 * over the program's runs, cut at the line's end; its standing at the row's end, and a chevron where a press
 * opens its run. A scenario not judged yet says how it stands so far. */
function VerdictLine(props: { row: VerdictRow; first: boolean; testID: string; historyID: string }) {
  const x = () => props.row.trial;
  const why = () => {
    const v = x();
    if (!v) return "";
    return (v.standing === "survived" ? trialText(v) : (trialReasons(v)[0] ?? trialText(v))) || "";
  };
  const gone = () => !!x() && !x()!.run;
  // where it turned: "at PutObject b/state (etl.py:12)", the program's line when the run named its callers
  const where = () => {
    const w = x()?.standing === "survived" ? null : x()?.finding?.where;
    return w ? t("trial.at", { what: `${w.kind} ${w.key}${w.caller ? ` (${w.caller})` : ""}` }) : "";
  };
  return (
    <ListRow
      divided
      first={props.first}
      testID={props.testID}
      label={x() ? `${t(`trial.${x()!.standing}`)}: ${scenarioLabel(props.row.scenario)}` : scenarioLabel(props.row.scenario)}
      disabled={!props.row.onOpen}
      onPress={() => props.row.onOpen?.()}
      trailing={
        <>
          <If when={x()} else={<Badge label={props.row.state === "running" ? t("trial.running") : t("trial.waiting")} tone={props.row.state === "running" ? "info" : "quiet"} />}>
            {(v) => <Badge label={t(`trial.${v().standing}`)} tone={STANDING[v().standing]} />}
          </If>
          <If when={props.row.onOpen}>
            <Icon name="chevron-right" size={ICON.small} />
          </If>
        </>
      }
    >
      <View class={`min-w-0 flex-1 flex-row items-baseline gap-2 ${gone() ? "opacity-60" : ""}`}>
        <Text class={`shrink-0 ${TEXT.body}`}>{scenarioLabel(props.row.scenario)}</Text>
        <Text testID="trial-id" class={`shrink-0 ${TEXT.codeQuiet}`}>{x() ? trialAsked(x()!) : props.row.scenario}</Text>
        {/* why, where it turned (the request and the program's line), then how it stood over the program's runs:
            one quiet line. What is cut first is the history (the same on every row), then the reason's end */}
        <View class="min-w-0 flex-1 flex-row items-baseline gap-2">
          <Text testID="trial-why" class={`min-w-0 shrink ${TEXT.note} line-clamp-1`}>{[why(), where(), gone() ? t("trial.runGone") : ""].filter(Boolean).join(" · ")}</Text>
          <If when={x() && trialSince(x()!)}>{(h) => <Text testID={props.historyID} class={`min-w-28 flex-1 ${TEXT.note} line-clamp-1`}>{h()}</Text>}</If>
        </View>
      </View>
    </ListRow>
  );
}

/** The run under faults, on its History: a row per scenario, its verdict at its end; a press opens a trial's own
 * run (a row whose run is gone only says what it found), where what broke is a finding with its fix. A trial under way fills them as it goes, with how far
 * it is and its Stop; else "Run trials again" asks the plan again. */
function Trials(props: { trials: Trial[]; onOpen?: (path: string) => void; path: string; onTrials?: (only?: string[]) => void }) {
  // this run's trial while it runs, and once it ended until the kept verdicts are read
  const live = () => {
    const l = liveTrial();
    return l && l.path === props.path ? l : null;
  };
  const rows = (): VerdictRow[] => {
    const l = live();
    if (l) return l.steps.map((s) => ({ scenario: s.scenario, trial: s.trial ?? null, state: s.state }));
    return props.trials.map((x) => ({ scenario: x.scenario, trial: x, state: "done", onOpen: props.onOpen && x.run ? () => props.onOpen!(x.run!) : undefined }));
  };
  const going = () => !!live() && live()!.ended === null;
  const notes = () => (trialNotes()?.path === props.path ? trialNotes()!.notes : []);
  const progress = () => {
    const l = live()!;
    return t("trial.progress", { n: Math.min(trialDone(l.steps) + 1, l.steps.length), of: l.steps.length });
  };
  return (
    <Section
      testID="history-trials"
      title={t("trial.title")}
      plain
      action={
        <If
          when={going()}
          else={
            <If when={props.onTrials}>
              <Button small variant="outline" icon="flask-conical" label={t("trial.runAgain")} disabled={trying() || !!running()} onPress={() => props.onTrials?.(notSurvived(props.trials))} testID="trial-again" />
            </If>
          }
        >
          <View class="flex-row items-center gap-2">
            <Text testID="trial-progress" class={`tabular-nums ${TEXT.note}`}>{progress()}</Text>
            <Text testID="trial-elapsed" class={`tabular-nums ${TEXT.note}`}>{duration(Math.max(0, trialNow() - live()!.started), "counter")}</Text>
            {/* its own word: Stop ends the program, and the trial keeps nothing */}
            <Button small variant="destructive" icon="square" label={t("trial.stop")} onPress={stopTrial} testID="trial-cancel" />
          </View>
        </If>
      }
    >
      <Card pad="none" testID="trials">
        <Each of={rows()}>{(r, i) => <VerdictLine row={r()} first={i() === 0} testID={`trial-${r().scenario}`} historyID={`trial-history-${r().scenario}`} />}</Each>
      </Card>
      {/* what the trial said beside them: its data not tried and why, or where what it left is kept */}
      <Each of={notes()} key={(x) => x.key}>
        {(x) => <Prose testID="trial-note-said" class={TEXT.bodyQuiet} text={t("trial.note", { text: say([x()], x().key) })} />}
      </Each>
    </Section>
  );
}

/** What a run went through to pass, against its baseline's, as `sonde check` says it: none when neither retried nor
 * was throttled. */
export function retriedLine(run: RunPoint | undefined, base: RunPoint | null | undefined): string[] {
  const any = (p?: RunPoint | null) => !!p && ((p.retries ?? 0) > 0 || (p.throttled ?? 0) > 0);
  if (!run || (!any(run) && !any(base))) return [];
  const pair = (a: number | undefined, b: number) => (a !== undefined && a !== b ? `${count(a)} → ${count(b)}` : count(b));
  return [t("history.retried", { retries: pair(base ? (base.retries ?? 0) : undefined, run.retries ?? 0), throttled: pair(base ? (base.throttled ?? 0) : undefined, run.throttled ?? 0) })];
}

/** What a run read from the store against its baseline, as `sonde check` says it: when it moved by more than a tenth
 * and a MiB. Said, not held (`max-transfer` holds it). */
export function bytesLine(run: RunPoint | undefined, base: RunPoint | null | undefined): string[] {
  if (!run || !base) return [];
  const [a, b] = [base.bytesOut ?? 0, run.bytesOut ?? 0];
  const moved = Math.abs(b - a);
  return moved > 1 << 20 && moved > a / 10 ? [t("history.bytesRead", { a: bytes(a), b: bytes(b) })] : [];
}

/** The CI step Copy CI step copies: with a secret left `…` in its command, a YAML comment over it that says to
 * replace it (the step itself writes none: a variable set to one is the repository's secret, in its `env`). */
export function ciStep(ci: { step: string; hidden?: boolean }): string {
  return ci.hidden ? `# ${t("history.ciHidden")}\n${ci.step}` : ci.step;
}

/** The CI loop in a line: the `sonde.toml` that holds the program and what it holds it to, its limits by their own
 * names ("Held by ~/proj/sonde.toml · max-errors 2 · max-waiting 2 s · baseline"), or that none does. */
export function heldSaid(p: HeldBy | null | undefined, /** the program has a baseline run */ baseline: boolean): string {
  if (!p) return t("history.heldByNone");
  const parts = [t("history.heldBy", { path: p.path ?? "sonde.toml" })];
  // each limit under its name in the file: what to look for there
  if (p.maxRequests != null) parts.push(`max-requests ${count(p.maxRequests)}`);
  if (p.maxErrors != null) parts.push(`max-errors ${count(p.maxErrors)}`);
  if (p.maxWaitingMs != null) parts.push(`max-waiting ${duration(p.maxWaitingMs)}`);
  if (p.maxTransferBytes != null) parts.push(`max-transfer ${bytes(p.maxTransferBytes)}`);
  if (p.findings > 0) parts.push(t("history.heldFindings", { n: count(p.findings) }));
  if (baseline || p.baseline) parts.push(t("history.heldBaseline"));
  return parts.join(" · ");
}

/** The head of the History: which `sonde.toml` holds the program, in one quiet line; beside it, when there is one to
 * write (none yet, or one whose limits this run is under), "Write sonde.toml…". */
function HeldLine(props: { h: ProgramHistory; onWrite?: () => void }) {
  return (
    <View testID="history-ci" class="flex-row flex-wrap items-center gap-2">
      <Text testID="history-held" class={`min-w-0 flex-1 ${TEXT.note}`}>{heldSaid(props.h.project, !!props.h.baseline)}</Text>
      <If when={props.onWrite}>
        {(write) => <Button small variant="ghost" icon="pencil" label={t("hold.open")} onPress={() => write()()} testID="history-hold" />}
      </If>
    </View>
  );
}

/** The sonde.toml that holds the program to this run — the one `sonde check --init` writes, or the change to the one
 * there is — shown whole as a diff first, written only on a yes and only as shown (refused if the file changed since,
 * written whole or not at all). */
function HoldDialog(props: { path: string; plan: TomlPlan; onClose: () => void; onDone: () => void }) {
  const busy = signal(false);
  const done = signal<string | null>(null);
  const close = () => {
    if (busy()) return;
    if (done() !== null) props.onDone();
    done.set(null);
    props.onClose();
  };
  const make = async () => {
    busy.set(true);
    try {
      done.set((await api.runs.tomlWrite(props.path, props.plan)).place);
    } catch (e) {
      report(e);
    } finally {
      busy.set(false);
    }
  };
  const hint = () => t(props.plan.before === null ? "hold.hint" : "hold.hintChange", { place: props.plan.place });
  return (
    <Modal open size="wide" onClose={close} testID="hold-dialog" describe={hint()}>
      <Title>{t("hold.title")}</Title>
      <Muted class="text-body">{hint()}</Muted>
      <DiffView
        testID="hold-diff"
        oldValue={props.plan.before ?? ""}
        newValue={props.plan.after}
        language="toml"
        layout="unified"
        inline="word"
        contextLines={3}
        class="rounded-(--radius) border border-border"
        style={{ height: SIZES.dialogScroll }}
      />
      <If when={done() !== null}>
        <Notice testID="hold-done" tone="info" icon="check" text={t("hold.wrote", { place: done() ?? "" })} />
      </If>
      <If
        when={done() === null}
        else={
          <Actions>
            <Button variant="primary" label={t("common.close")} onPress={close} testID="hold-close" />
          </Actions>
        }
      >
        <Actions>
          <Button variant="ghost" label={t("common.cancel")} onPress={close} disabled={busy()} testID="hold-cancel" />
          <Button variant="primary" label={t("hold.write")} onPress={() => void make()} loading={busy()} testID="hold-make" />
        </Actions>
      </If>
    </Modal>
  );
}

function Verdicts(props: { h: ProgramHistory; path: string }) {
  const c = () => props.h.check!;
  const open = signal(false);
  const failed = () => c().verdicts.filter((v) => !v.ok);
  // each figure in its own unit: times as times, cost as cost, the rest counted
  const value = (what: string, v: number) => (what === "waiting" || what === "p95" ? duration(v) : what === "cost" ? cost(v, props.h.runs[0]?.currency ?? "USD") : what === "transfer" ? bytes(v) : count(Math.round(v)));
  // what went past, figure by figure, then the warnings that are new, then what it went through to pass
  const lines = () => [...failed().map((v) => `${t(`verdict.${v.what}` as never)}: ${value(v.what, v.value)} > ${value(v.what, v.limit)}`), ...c().newWarnings.map((w, i) => say(c().newWarningPhrases?.[i], w)), ...retriedLine(props.h.runs.find((r) => r.path === props.path), props.h.baselinePoint), ...bytesLine(props.h.runs.find((r) => r.path === props.path), props.h.baselinePoint)].join("\n");
  return (
    <>
      <Notice testID="history-check" tone={c().passed ? "info" : "warn"} icon={c().passed ? "circle-check" : undefined} title={c().empty ? t("history.nothingReached") : c().passed ? t("history.passed") : t("history.failed")} text={lines()}>
        {/* what CI would comment on the pull request, read here first */}
        <If when={props.h.markdown}>
          <Button small variant="outline" icon="scroll-text" label={t("history.commentOpen")} onPress={() => open.set(true)} testID="history-comment" />
        </If>
        {/* the step that makes CI write that comment: the GitHub Action, with the program's command */}
        <If when={props.h.ci}>
          {(ci) => <Button small variant="ghost" icon="copy" label={t("history.copyCi")} onPress={() => copy(ciStep(ci()))} testID="history-copy-ci" />}
        </If>
      </Notice>
      <If when={open()}>
        <Modal open size="wide" onClose={() => open.set(false)} testID="comment-preview">
          <Title>{t("history.comment")}</Title>
          <Muted class="text-small">{t("history.commentHint")}</Muted>
          <Card pad="none">
            <Scroll style={{ maxHeight: SIZES.dialogScroll }} contentClass="p-4">
              <TextView testID="comment-markdown" markdown={props.h.markdown!} class={TEXT.body} />
            </Scroll>
          </Card>
          <Actions>
            <Button variant="ghost" label={t("common.close")} onPress={() => open.set(false)} />
            <Button variant="primary" icon="copy" label={t("history.copyComment")} onPress={() => copy(props.h.markdown!)} testID="comment-copy" />
          </Actions>
        </Modal>
      </If>
    </>
  );
}


/** Where the program went past its baseline: the run, its commit, the last
 * within; and the code that changed between them, a press away. */
function SinceRow(props: { h: ProgramHistory }) {
  const s = () => props.h.since!;
  const open = signal(false);
  // each run by its commit, else (a run outside git) by its time, as the CLI names it by its file: never "at no commit"
  const named = (g: GitStamp | undefined, run: string | undefined) => {
    const at = run === undefined ? undefined : props.h.runs.find((r) => r.path === run)?.created;
    return commitText(g) || (at ? date(at) : t("history.noCommit"));
  };
  const text = () =>
    t("history.since", {
      n: s().runsAgo + 1,
      commit: named(s().firstPastCommit, s().firstPast),
      last: named(s().lastWithinCommit, s().lastWithin),
    });
  // (only between runs recorded here: a run from elsewhere has no code of this machine's to show)
  const canDiff = () => !!(s().recorded && s().lastWithin && s().firstPastCommit && s().lastWithinCommit && s().firstPastCommit!.commit !== s().lastWithinCommit!.commit);
  return (
    <View testID="history-since" class="flex-row items-center gap-2">
      <Icon name="git-compare-arrows" tint="warn" />
      <Text class={`min-w-0 flex-1 tabular-nums ${TEXT.small}`}>{text()}</Text>
      <If when={canDiff()}>
        <Button small variant="outline" icon="git-compare-arrows" label={t("history.codeChangeOpen")} onPress={() => open.set(true)} testID="history-code-change" />
      </If>
      <If when={open()}>
        <CodeChangeDialog before={s().lastWithin!} after={s().firstPast} onClose={() => open.set(false)} />
      </If>
    </View>
  );
}

/** The trends drawn, 4 at most: the runs that have the figure, three or more, and how it is read of one. */
function workTrends(h: ProgramHistory): { trend: Trend; history: ProgramHistory; of: (r: RunPoint) => number | null }[] {
  return (h.trends ?? [])
    .map((trend) => {
      const of = (r: RunPoint): number | null => {
        if (trend.figure === "own") return r.ownMs ?? null;
        if (trend.figure === "total") return r.programMs ?? null;
        if (trend.figure === "again") return r.operations?.length ? ((r.againRequests ?? 0) * 100) / Math.max(1, r.requests) : null;
        const o = r.operations?.find((k) => k.kind === trend.kind && k.on === trend.on);
        return o ? (trend.figure === "count" ? o.count : o.medianRequests) : null;
      };
      return { trend, of, history: { ...h, limits: null, runs: h.runs.filter((r) => of(r) !== null) } };
    })
    .filter((w) => w.history.runs.length > 2)
    .slice(0, 4);
}

/** What a trend's figure is, as a title: "Requests for 1 commit to demo/orders". */
const trendOf = (x: Trend) => capital(say(x.phrases.slice(0, -1), x.text));
const trendValue = (x: Trend) => (v: number) => (x.figure === "own" || x.figure === "total" ? duration(v) : x.figure === "again" ? `${Math.round(v)}%` : count(Math.round(v)));

/** What the program does worse than it did, each with the run it began at: one line a figure, a press opens that run. */
function WorseRows(props: { h: ProgramHistory; onOpen?: (path: string) => void }) {
  // (more calls may be more work, and are the comparison's to say)
  const rows = () => (props.h.trends ?? []).filter((x) => x.worse && x.figure !== "count");
  return (
    <If when={rows().length}>
      <View testID="history-worse" class="gap-1">
        <Each of={rows()} key={(x) => trendOf(x)}>
          {(x) => {
            const at = () => (x().worse!.steadily ? undefined : props.h.runs[x().worse!.run]);
            const commit = () => commitText(props.h.commits?.[x().worse!.run] ?? undefined);
            return (
              <View class="flex-row items-center gap-2">
                <Icon name="arrow-up" tint="warn" />
                <Text class={`min-w-0 flex-1 tabular-nums ${TEXT.small}`}>{[capital(say(x().phrases, x().text)), at() ? commit() : ""].filter(Boolean).join(" · ")}</Text>
                <If when={at() && props.onOpen}>
                  <Button small variant="outline" label={t("history.openWorse")} onPress={() => props.onOpen?.(at()!.path)} testID="history-worse-open" />
                </If>
              </View>
            );
          }}
        </Each>
      </View>
    </If>
  );
}

/** The code between two runs, file by file (the ones whose lines sent the
 * later run's findings' requests first), those findings on their lines. */
function CodeChangeDialog(props: { before: string; after: string; onClose: () => void }) {
  // a failure (no repository, a commit gone) is said in place
  const change = resource(
    () => [props.before, props.after] as const,
    ([a, b]): Promise<CodeChange> => api.runs.codeChange(a, b),
  );
  const ext = (p: string) => p.split(".").pop() ?? "";
  return (
    // one frame while its change loads and once it is there: the dialog keeps its size
    <Modal open steady size="wide" onClose={props.onClose} testID="code-change">
      <Title>{t("history.codeChange")}</Title>
      <ModalBody>
      <Await loading={change.loading()} error={change.error() && asError(change.error()).kind === "elsewhere" ? t("history.codeChangeElsewhere") : change.error()} retry={() => change.refetch()}>
        <If when={change()}>
          {(x) => (
            <View class="gap-3">
              <Muted class="font-mono text-small">{`${x().from.slice(0, 7)} → ${x().to.slice(0, 7)}`}</Muted>
              <If when={x().files.length} else={<Muted>{t("history.noCodeChange")}</Muted>}>
                <Each of={x().files} key={(f) => f.path}>
                  {(f, i) => (
                    <Disclosure title={f().path} count={f().notes.length || undefined} open={i() === 0}>
                      <DiffView
                        oldValue={f().old}
                        newValue={f().new}
                        language={ext(f().path)}
                        layout="unified"
                        inline="word"
                        contextLines={3}
                        annotations={f().notes.map((n, k) => ({ id: `${k}`, side: "new" as const, line: Math.max(0, n.line - 1) }))}
                        renderAnnotation={(a) => <Notice tone="warn" icon="radio" class="mx-2 my-1" text={f().notes[Number(a.id)]?.text ?? ""} />}
                        class="rounded-(--radius) border border-border"
                        style={{ height: SIZES.dialogScroll }}
                      />
                    </Disclosure>
                  )}
                </Each>
              </If>
              <If when={x().more > 0}>
                <Muted class="text-small">{t("history.moreFiles", { n: x().more })}</Muted>
              </If>
            </View>
          )}
        </If>
      </Await>
      </ModalBody>
      <Actions>
        <Button variant="primary" label={t("common.close")} onPress={props.onClose} testID="code-change-close" />
      </Actions>
    </Modal>
  );
}

/** The Runs pane of a run: its program over its runs. */
/** The scenarios a trial did not survive (broke or degraded): what "Run trials again" ticks, as `sonde run`'s
 * `after a change` names them (a trial of the data is `sonde run`'s alone); none: every scenario. */
export function notSurvived(trials: Trial[]): string[] | undefined {
  const names = trials.filter((x) => !x.data && (x.standing === "broke" || x.standing === "degraded")).map((x) => x.scenario);
  return names.length ? names : undefined;
}

/** The runs a run can be compared with on its History, newest first: the run before, the baseline, the program's
 * other runs up to it, and one a link asked for (a replay) — each said by what it is and when it ran. */
export function againstItems(path: string, x: ProgramHistory | null | undefined, asked: string | null, previous: string | null): { value: string; title: string }[] {
  const runs = (x?.runs ?? []).filter((r) => r.path !== path).reverse();
  const when = moments(runs.map((r) => r.created));
  const said = (p: string, created: string | undefined, name?: string) => {
    const at = created ? when(created) : "";
    if (p === previous) return t("history.againstBefore", { when: at });
    if (p === x?.baseline) return t("history.againstBaseline", { when: at });
    return t("history.againstRun", { name: name ?? at, when: at });
  };
  const items = runs.map((r) => ({ value: r.path, title: said(r.path, r.created) }));
  if (asked && asked !== path && !items.some((i) => i.value === asked)) {
    const info = (() => {
      try {
        return api.runs.list().find((r) => r.path === asked);
      } catch {
        return undefined;
      }
    })();
    items.unshift({ value: asked, title: said(asked, info?.created, info ? runName(info) : undefined) });
  }
  return items;
}

/** A run's History: did the change work? What holds the program and whether this run passed (CI), what changed
 * against the run before (or the baseline, or a run a link asked for: its charts inline), how it stood under faults,
 * and its program's trends where there are three runs or more to draw. */
export function HistoryPane(props: { path: string; onOpen?: (path: string) => void; /** "Run trials again": the trial's plan, the scenarios to tick at first */ onTrials?: (only?: string[]) => void; /** the run it is compared with (null: none) */ against?: string | null; /** the program's run before this one */ previous?: string | null; /** another chosen to compare with */ onAgainst?: (path: string) => void }) {
  // the program's own budget, where its project gives one
  const budget = () => {
    try {
      return api.runs.budget(props.path);
    } catch {
      return null;
    }
  };
  // a failure is said as one (with Try again), never as "one run so far"
  // read again when the runs change: a run ended, one was deleted, a baseline set elsewhere
  const h = resource(
    () => [props.path, runsTick()] as const,
    ([p]) => api.runs.history(p),
  );
  // a trial of this run that ended: its verdicts as they came give way to the kept ones once those are read
  effect(() => {
    const l = liveTrial();
    if (l && l.ended !== null && l.path === props.path && !h.loading()) untracked(() => liveTrial.set(null));
  });
  // the CI loop's commands, in the palette while the History shows: the Action's step, and (no sonde.toml) the one
  // that writes it
  offerCommands(
    () => t("palette.run"),
    () => {
      const x = h.error() ? null : h();
      const ci = x?.ci;
      if (!x || !ci) return [];
      return [{ id: "history-copy-ci", label: t("history.copyCi"), icon: "copy" as const, run: () => copy(ciStep(ci)) }, ...(plan() ? [{ id: "history-hold", label: t("hold.open"), icon: "pencil" as const, run: () => holding.set(true) }] : [])];
    },
  );
  const isBase = () => h()?.baseline === props.path;
  // the sonde.toml that would hold the program to this run (or the change to the one there is), read again as the
  // runs change and after a write
  const plan = resource(
    () => [props.path, runsTick()] as const,
    async ([p]) => {
      try {
        return await api.runs.tomlPlan(p);
      } catch {
        return null;
      }
    },
  );
  const coverage = resource(
    () => [props.path, runsTick()] as const,
    async ([p]) => {
      try {
        return await api.runs.coverage(p);
      } catch {
        return null;
      }
    },
  );
  const holding = signal(false);
  const toggle = () => {
    try {
      api.runs.setBaseline(props.path, !isBase());
      runsChanged();
      h.refetch();
    } catch (e) {
      report(e);
    }
  };
  const n = (v: number) => count(Math.round(v));
  // the runs' currency: each cost written with it
  const currencyOf = (h: ProgramHistory) => h.runs[0]?.currency ?? "USD";
  // a moment's day on the reader's calendar, as the picker's days are: YYYY-MM-DD
  const localDay = (at: string | number) => {
    const d = new Date(at);
    return Number.isNaN(d.getTime()) ? `${at}`.slice(0, 10) : `${d.getFullYear()}-${`${d.getMonth() + 1}`.padStart(2, "0")}-${`${d.getDate()}`.padStart(2, "0")}`;
  };
  // the runs of a stretch of days: a range, or every run
  const range = signal<[string | null, string | null] | null>(null);
  const within = (created: string) => {
    const r = range();
    const d = localDay(created);
    return !r || ((!r[0] || d >= r[0]) && (!r[1] || d <= r[1]));
  };
  // the runs of the range, each still with its commit
  const shown = (x: ProgramHistory): ProgramHistory => {
    const keep = x.runs.map((r) => within(r.created));
    return { ...x, runs: x.runs.filter((_, i) => keep[i]), commits: x.commits?.filter((_, i) => keep[i]) };
  };
  const daysAgo = (k: number) => localDay(now() - k * 86400000);
  // a picker's day is a local one: read at noon, so no zone moves it to the day before
  const rangeText = () => {
    const r = range();
    return r ? `${r[0] ? day(`${r[0]}T12:00:00`) : "…"} – ${r[1] ? day(`${r[1]}T12:00:00`) : "…"}` : t("history.allRuns");
  };
  /** A trend is drawn of three runs or more: of two, the comparison says it. */
  const TREND_LEAST = 3;
  const history = () => (h.error() ? null : (h() ?? null));
  const items = () => againstItems(props.path, history(), props.against ?? null, props.previous ?? null);
  const trials = () => (history()?.trials?.length ?? 0) > 0 || liveTrial()?.path === props.path;
  // nothing to say yet: one run of a program, no trial, nothing holding it
  const alone = () => {
    const x = history();
    return !props.against && !trials() && (!x || (x.runs.length < 2 && !x.check && !x.since));
  };
  const picker = () => (
    <DatePicker
      range
      value={range()}
      onChange={({ value }) => range.set(Array.isArray(value) ? value : null)}
      cleanable
      presets={[
        { label: t("history.last7"), value: [daysAgo(7), daysAgo(0)] },
        { label: t("history.last30"), value: [daysAgo(30), daysAgo(0)] },
      ]}
      accessibilityLabel={t("history.range")}
      align="end"
      offset={4}
      popupClass={`${POPUP} p-2 ${POPUP_MOTION.class}`}
      popupStartingClass={POPUP_MOTION.starting}
      popupEndingClass={POPUP_MOTION.ending}
      contentClass="flex-row gap-2"
      presetsClass="gap-1"
      presetClass={`rounded-(--radius-sm) px-2 py-1 ${TEXT.small} hover:bg-muted`}
      itemClass={`size-8 items-center justify-center rounded-(--radius-sm) ${TEXT.small} hover:bg-muted selected:bg-primary selected:text-primary-foreground`}
      trigger={
        // a small outline button
        <View testID="history-range" class={CONTROL.trigger}>
          <Icon name="calendar-clock" />
          <Text class={TEXT.small}>{rangeText()}</Text>
          <Icon name="chevron-down" size={ICON.small} />
        </View>
      }
    />
  );
  return (
    <Scroll testID="history-pane" class="min-h-0 flex-1" contentClass="gap-6 pb-4 pr-2">
      {/* the command is the run's header, over this pane: not said again */}
      <PageHeader title={t("history.question")}>
        {/* a run written elsewhere (`-o`) and listed here can be one too, as `check --set-baseline` makes it */}
        <If when={history()}>
          <Button small variant="outline" icon={isBase() ? "x" : "check"} label={isBase() ? t("history.clearBaseline") : t("history.makeBaseline")} tip={isBase() ? t("history.isBaseline") : undefined} onPress={toggle} testID="history-baseline" />
        </If>
      </PageHeader>
      <If when={holding() ? plan() : null}>
        {(p) => <HoldDialog path={props.path} plan={p()} onClose={() => holding.set(false)} onDone={() => (h.refetch(), plan.refetch())} />}
      </If>
      {/* asked again (a baseline set), what is shown stays until the answer is in */}
      <Await loading={h.loading() && !h()} error={h.error()} retry={() => h.refetch()}>
        <If when={history()}>
          {(x) => (
            <View class="gap-3">
              {/* the CI loop: what holds the program (or how to start it), and whether this run passed */}
              <If when={x().ci || x().project !== undefined}>
                <HeldLine h={x()} onWrite={plan() ? () => holding.set(true) : undefined} />
              </If>
              <If when={x().check}>
                <Verdicts h={x()} path={props.path} />
              </If>
              <If when={x().since}>
                <SinceRow h={x()} />
              </If>
              <WorseRows h={x()} onOpen={props.onOpen} />
            </View>
          )}
        </If>
      </Await>
      {/* how it stood under faults and what became of its data, before any chart: the first thing to know of it */}
      <If when={trials()}>
        <Trials trials={history()?.trials ?? []} path={props.path} onOpen={props.onOpen} onTrials={props.onTrials} />
      </If>
      {/* what changed: against the run before (or the baseline, or another run), its charts inline */}
      <If when={props.against}>
        {(b) => (
          <Section
            testID="history-compare"
            title={t("history.changed")}
            plain
            action={
              <If when={items().length > 1 && props.onAgainst}>
                <View class={WIDTH.long}>
                  <Choice testID="history-against" value={b()} items={items()} onChange={(v) => props.onAgainst?.(v)} />
                </View>
              </If>
            }
          >
            <Each of={[b()]} key={(p) => p}>
              {(p) => <Comparison a={props.path} b={p()} />}
            </Each>
          </Section>
        )}
      </If>
      {/* where else it runs as it is: each store it was replayed on, by what it relies on */}
      <If when={coverage()}>{(c) => <StoreCoverage coverage={c()} program={programOf(history()?.program) ?? history()?.program ?? ""} onOpen={props.onOpen} />}</If>
      {/* the program over its runs: a trend where there are three or more to draw */}
      <If when={history() && history()!.runs.length >= TREND_LEAST ? history() : null}>
        {(x) => (
          <Section testID="history-trends" title={t("history.title", { n: x().runs.length })} description={!textual() && x().baseline && shown(x()).runs.length > 0 ? t("history.hint") : undefined} plain action={picker()}>
            <If when={shown(x()).runs.length >= TREND_LEAST} else={<Empty compact text={t("history.noneInRange")} />}>
              <If
                when={!textual()}
                else={<SimpleTable columns={[t("column.time"), t("figure.requests"), t("profile.waiting"), t("profile.cost")]} rows={shown(x()).runs.map((r) => [date(r.created), n(r.requests), duration(r.waitingMs), cost(r.cost, r.currency)])} />}
              >
                <View class="flex-row flex-wrap gap-3">
                  {/* every run's time whole, by what it went to, and the commit that moved it */}
                  <If when={makeupRows(shown(x())).length >= TREND_LEAST ? makeupRows(shown(x())) : null}>
                    {(rows) => (
                      <Chart testID="history-makeup" class="w-full" title={t("makeup.title")} text={makeupSaid(rows())} how={t("makeup.hint")} legend={makeupLegend(rows())}>
                        <RunMakeup rows={rows()} onOpen={props.onOpen} />
                      </Chart>
                    )}
                  </If>
                  {/* what one operation takes, before the run's totals: those move with how much work it was given */}
                  <Each of={workTrends(shown(x()))} key={(w) => trendOf(w.trend)}>
                    {(w, i) => <RunTrend history={w().history} measure={`trend-${i()}`} of={w().of} title={trendOf(w().trend)} format={trendValue(w().trend)} onOpen={props.onOpen} />}
                  </Each>
                  {/* each named as a tile is (a capital, the thing counted); the cost's unit in its sentence, so its figure is short */}
                  <RunTrend history={shown(x())} measure="requests" title={t("trend.requests")} format={n} onOpen={props.onOpen} budget={budget()?.maxRequests} />
                  {/* the project's own limit on the waiting (sonde.toml's max-waiting), as a line */}
                  <RunTrend history={shown(x())} measure="waitingMs" title={t("trend.waiting")} format={duration} onOpen={props.onOpen} budget={budget()?.maxWaitingMs} />
                  {/* a cost's figure in one unit for every run, said once in its sentence ("in USD per 1,000 runs") */}
                  <RunTrend history={shown(x())} measure="cost" title={t("trend.cost")} format={(v) => costColumn([v, ...shown(x()).runs.map((r) => r.cost)], currencyOf(x())).figures[0]} unit={costColumn(shown(x()).runs.map((r) => r.cost), currencyOf(x())).unit} onOpen={props.onOpen} />
                  <RunTrend history={shown(x())} measure="errors" title={t("trend.errors")} format={n} onOpen={props.onOpen} budget={budget()?.maxErrors} />
                  <RunTrend history={shown(x())} measure="p95Ms" title={t("trend.p95")} format={duration} onOpen={props.onOpen} />
                  {/* what the store sent, where a run read any: what egress and max-transfer are about */}
                  <If when={shown(x()).runs.some((r) => (r.bytesOut ?? 0) > 0)}>
                    <RunTrend history={shown(x())} measure="bytesOut" title={t("trend.bytesOut")} format={bytes} onOpen={props.onOpen} budget={budget()?.maxTransferBytes} />
                  </If>
                  <RunTrend history={shown(x())} measure="warnings" title={t("trend.warnings")} format={n} onOpen={props.onOpen} />
                </View>
              </If>
            </If>
          </Section>
        )}
      </If>
      <If when={alone() && !h.loading()}>
        <Empty icon="list-clock" text={t("history.none")} />
      </If>
    </Scroll>
  );
}
