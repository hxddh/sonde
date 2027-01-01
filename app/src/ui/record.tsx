// A request in full, with no state of the app's own: the inspector's view,
// in the app and in the web viewer. Its parts fold away (Accordion); an
// error body is highlighted as the XML it is (TextView).

import { type JSX, Text, View } from "nsh";
import { Editor, type EditorDiagnostic } from "nsh/base";
import { count, date, duration, logClock, moment, transfer } from "../format";
import { t } from "../i18n";
import { programsOf, tookMs } from "../signals";
import type { Header, RequestRecord } from "../types";
import { Back, Disclosure, ICON, KeyValue, ListRow, Notice, Title, TYPE, TEXT } from "./kit";
import { Icon } from "./icon";
import { callerOf, s3Code } from "../operations";
import { callerAsk, StatusMark } from "./runview";
import { scenarioLabel } from "../trials";

/** An XML document as code, read-only: the S3 error's code marked where it stands. */
export function Document(props: { text: string; testID?: string; mark?: boolean }) {
  const text = () => pretty(props.text.trim());
  const diagnostics = (): EditorDiagnostic[] => {
    if (!props.mark) return [];
    const lines = text().split("\n");
    const at = lines.findIndex((l) => l.includes("<Code>"));
    if (at < 0) return [];
    const code = /<Code>([^<]*)<\/Code>/.exec(lines[at])?.[1] ?? "";
    const message = /<Message>([^<]*)<\/Message>/.exec(text())?.[1] ?? code;
    const col = lines[at].indexOf("<Code>") + 6;
    return [{ range: { start: { line: at, column: col }, end: { line: at, column: col + code.length } }, severity: "error", message, source: "S3", code }];
  };
  return (
    <Editor
      testID={props.testID}
      value={text()}
      language="xml"
      readOnly
      lineNumbers={false}
      folding
      softWrap
      minRows={2}
      maxRows={18}
      fontSize={TYPE.small}
      diagnostics={diagnostics()}
      accessibilityLabel={props.mark ? diagnostics()[0]?.message : undefined}
      class="rounded-(--radius) border border-border bg-card"
    />
  );
}

/**
 * An XML document one element per line, indented: what S3 sends on one line
 * (after its declaration) reads as a document. Text stays as it was, an
 * element with only text (or nothing) stays on one line, and a document that
 * is already laid out is left alone.
 */
export function pretty(xml: string): string {
  const body = xml.replace(/^<\?xml[^>]*\?>\s*/, "");
  if (/\n\s+</.test(body)) return xml.trim();
  const tokens = body.match(/<!\[CDATA\[[\s\S]*?\]\]>|<!--[\s\S]*?-->|<[^>]+>|[^<]+/g) ?? [];
  const lines: string[] = [];
  let depth = 0;
  for (let k = 0; k < tokens.length; k++) {
    const tok = tokens[k];
    const pad = "  ".repeat(depth);
    if (tok.startsWith("</")) {
      depth = Math.max(0, depth - 1);
      lines.push("  ".repeat(depth) + tok);
    } else if (tok.startsWith("<") && !tok.startsWith("<!") && !tok.startsWith("<?") && !tok.endsWith("/>")) {
      // <a>text</a> and <a></a> on one line, the text as it was
      const next = tokens[k + 1];
      const after = tokens[k + 2];
      if (next?.startsWith("</")) {
        lines.push(pad + tok + next);
        k += 1;
      } else if (next !== undefined && !next.startsWith("<") && after?.startsWith("</")) {
        lines.push(pad + tok + next + after);
        k += 2;
      } else {
        lines.push(pad + tok);
        depth++;
      }
    } else if (!tok.startsWith("<") && !tok.trim()) {
      // whitespace between elements
    } else {
      lines.push(pad + (tok.startsWith("<") ? tok : tok.trim()));
    }
  }
  const decl = /^<\?xml[^>]*\?>/.exec(xml.trim())?.[0];
  return [decl, ...lines].filter(Boolean).join("\n");
}


const headerRows = (h: Header[]): [string, string][] => h.map((x) => [x.name, x.value]);

/** Whether a request opened its client's connection: sonde marks a connection's first request `x-sonde-conn: new`
 * (34.6; a run before has no mark, and says nothing of it). */
export const newConnection = (r: Pick<RequestRecord, "responseHeaders">): boolean => r.responseHeaders.some((h) => h.name.toLowerCase() === "x-sonde-conn" && h.value.trim().toLowerCase() === "new");

/** A request's moment as its inspector says it: its clock to the millisecond, and beside it where it stands in the
 * run, from the run's start (`+152 ms`), the moment every chart names. */
export function recordTime(time: string, runStart?: string | null): string {
  const at = date(time, "ms");
  const ms = runStart ? new Date(time).getTime() - new Date(runStart).getTime() : Number.NaN;
  return Number.isFinite(ms) && ms >= 0 && !logClock() ? `${at} · ${moment(ms)}` : at;
}

/** A request in full: status, timing, ids, then its parts: error, query, headers. */
export function RecordView(props: { record: RequestRecord; onBack?: () => void; actions?: JSX.Element; /** the app's own, under the actions: the key's other requests */ more?: JSX.Element; /** the run's start (its first operation's): the request's moment is said from it too */ runStart?: string | null; /** its caller pressed (the line of the program, an imported log's requester): the operations it sent; `caller` the one chosen */ onCaller?: (place: string) => void; caller?: string | null }) {
  const r = () => props.record;
  /** Who sent it, as the run's callers are named: its line of the program, else an imported log's requester. */
  const from = () => callerOf(r());
  const requested = () => !!r().requester && from() === r().requester;
  const facts = (): [string, string][] =>
    [
      [t("column.time"), recordTime(r().time, props.runStart)],
      [t("common.endpoint"), r().endpoint],
      [t("requests.latency"), duration(tookMs(r()))],
      ...(r().firstByteMs != null ? [[t("requests.firstByte"), duration(Math.max(0, r().firstByteMs! - programsOf(r()).sending))] as [string, string]] : []),
      // (besides the store's time, what was the program's)
      ...(programsOf(r()).sending >= 0.1 ? [[t("requests.sending"), duration(programsOf(r()).sending)] as [string, string]] : []),
      ...(programsOf(r()).taking >= 0.1 ? [[t("requests.taking"), duration(programsOf(r()).taking)] as [string, string]] : []),
      ...(r().requester ? [[t("requests.requester"), r().requester!] as [string, string]] : []),
      [t("requests.size"), transfer(r().requestBytes, r().responseBytes)],
      // (sonde's own client counts its retries; a program's request is one
      // attempt, its retries other records: no "0" said of it)
      ...(r().retries > 0 ? [[t("requests.retries"), count(r().retries)] as [string, string]] : []),
      // the first request its connection carried (no row where sonde did not mark it: a reused one, a run before 34.6)
      ...(newConnection(r()) ? [[t("requests.connection"), t("requests.connectionNew")] as [string, string]] : []),
      ["x-amz-request-id", r().requestId ?? "—"],
      ["x-amz-id-2", r().hostId ?? "—"],
      [t("requests.region"), r().region ?? "—"],
      ...(r().job ? ([[t("requests.job"), r().job!]] as [string, string][]) : []),
    ] as [string, string][];
  return (
    <View selectable class="gap-4" testID="record-detail">
      <View class="gap-2">
        <If when={props.onBack}>
          <Back onPress={() => props.onBack?.()} testID="record-back" />
        </If>
        <View class="flex-row items-center gap-2">
          <StatusMark status={r().status} text={r().status === null ? t("requests.transport") : undefined} injected={r().injected} code={s3Code(r().errorBody)} />
          <Title>{r().kind}</Title>
        </View>
        <Text class={`font-mono ${TEXT.captionSize} leading-4 text-muted-foreground`}>{`${r().method} ${r().url}`}</Text>
      </View>
      <If when={props.actions}>
        <View class="flex-row flex-wrap gap-2">{props.actions}</View>
      </If>
      {/* who sent it, one quiet line: a press is the operations it sent (where the run has callers at all) */}
      <If when={props.onCaller ? from() : null}>
        {(place) => (
          <ListRow testID="record-caller" label={callerAsk(place(), requested())} selected={props.caller === place()} onPress={() => props.onCaller!(place())} trailing={<Icon name="list-filter" size={ICON.small} />}>
            <Icon name={requested() ? "key-round" : "file"} size={ICON.small} />
            <Text class={`min-w-0 flex-1 font-mono ${TEXT.small} line-clamp-1`} style={{ textOverflow: "ellipsis-middle" }}>{place()}</Text>
          </ListRow>
        )}
      </If>
      {props.more}
      {/* sonde answered it in the store's place: the store is not to blame for what it says */}
      <If when={r().injected}>{(name) => <Notice testID="record-injected" icon="flask-conical" text={t("requests.injected", { scenario: scenarioLabel(name()) })} />}</If>
      <If when={r().transportError}>
        {(e) => (
          <Notice tone="error" icon="circle-x" text={e()} />
        )}
      </If>
      <If when={r().errorBody}>
        {(b) => (
          <Disclosure open title={t("requests.errorBody")} testID="record-error">
            <Document text={b()} mark testID="record-error-body" />
          </Disclosure>
        )}
      </If>
      <If when={r().requestBody}>
        {(b) => (
          <Disclosure open title={r().requestBodyTruncated ? t("requests.bodyCut") : t("requests.body")} testID="record-body">
            <Document text={b()} />
          </Disclosure>
        )}
      </If>
      <Disclosure open title={t("requests.facts")}>
        <KeyValue dense rows={facts()} />
      </Disclosure>
      <If when={r().query.length > 0}>
        <Disclosure open title={t("requests.query")} count={r().query.length}>
          <KeyValue dense mono rows={r().query.map(([k, v]) => [k, v])} />
        </Disclosure>
      </If>
      <Disclosure open title={t("requests.requestHeaders")} count={r().requestHeaders.length}>
        <KeyValue dense mono rows={headerRows(r().requestHeaders)} />
      </Disclosure>
      <Disclosure open title={t("requests.responseHeaders")} count={r().responseHeaders.length}>
        <KeyValue dense mono rows={headerRows(r().responseHeaders)} />
      </Disclosure>
    </View>
  );
}
