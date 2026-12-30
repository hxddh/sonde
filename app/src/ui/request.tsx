// A request of a run in the inspector: the request in full, the
// commands that redo it (aws s3api, curl without a signature), and its key's
// history in the run — every request to that key, whatever its
// operation, each a press away; the other attempts of its SDK call; and how
// the ranged reads of its object covered it.

import { resource, Text, View } from "nsh";
import { clock, count, duration } from "../format";
import { t } from "../i18n";
import { api } from "../native";
import { copy } from "../store";
import { tookMs } from "../signals";
import type { Attempt, KeyRequest, RequestContext, RequestRecord } from "../types";
import { Icon } from "./icon";
import { Button, Card, Disclosure, Heading, ICON, ListRow, Muted, Pressable, SELECTED, WIDTH, TEXT } from "./kit";
import { Chart, coverageSaid, RangeCoverage } from "./plots";
import { RecordView } from "./record";
import { StatusMark } from "./runview";

/** How many of a key's requests the inspector lists around the one shown. */
const AROUND = 12;

export function RecordDetail(props: { path: string; record: RequestRecord; onBack?: () => void; /** another request of the key pressed */ onRecord: (id: number) => void; /** the run's start: the request's moment said from it */ runStart?: string | null; /** its caller pressed: the operations it sent; `caller` the one chosen */ onCaller?: (place: string) => void; caller?: string | null }) {
  const r = () => props.record;
  const copyAs = (kind: "cli" | "curl") => {
    const text = api.runs.copy(props.path, r().id, kind);
    if (text) copy(text);
  };
  return (
    <RecordView
      record={r()}
      onBack={props.onBack}
      runStart={props.runStart}
      onCaller={props.onCaller}
      caller={props.caller}
      actions={
        <>
          <Button small variant="outline" icon="copy" label={t("requests.copyCli")} onPress={() => copyAs("cli")} testID="copy-cli" />
          <Button small variant="outline" icon="copy" label={t("requests.copyCurl")} onPress={() => copyAs("curl")} testID="copy-curl" />
        </>
      }
      more={
        <>
          <Attempts path={props.path} at={r().id} onRecord={props.onRecord} />
          <If when={r().key}>
            <KeyHistory path={props.path} bucket={r().bucket ?? ""} keyName={r().key!} at={r().id} onRecord={props.onRecord} />
          </If>
          <Coverage path={props.path} at={r().id} />
        </>
      }
    />
  );
}

/** What a request is part of, read once per request (Rust's: the attempts of its SDK call, its object's ranged reads). */
const contexts = new Map<string, Promise<RequestContext>>();
function contextOf(path: string, id: number): Promise<RequestContext> {
  const k = `${path}\n${id}`;
  let p = contexts.get(k);
  if (!p) {
    p = api.runs.requestContext(path, id).catch(() => ({ attempts: [], coverage: null }));
    // a few kept: the inspector goes back and forth between a request and its others
    if (contexts.size > 32) contexts.delete(contexts.keys().next().value!);
    contexts.set(k, p);
  }
  return p;
}

/** What stands between two attempts of a call: the wait after the one before ended ("→ 120 ms →"), where Rust timed
 * it (34.7), else the arrow alone. */
export const attemptGap = (a: Pick<Attempt, "waitMs">): string => (a.waitMs != null ? `→ ${duration(a.waitMs)} →` : "→");

/** The attempts of the SDK call a request was one of (its `amz-sdk-invocation-id`), in order: each its id and how
 * it was answered, a press opening it, and the wait between them (`#12 503 → 120 ms → #19 200`). Nothing for a call
 * of one attempt. */
function Attempts(props: { path: string; at: number; onRecord: (id: number) => void }) {
  const read = resource(
    () => [props.path, props.at] as const,
    ([p, id]) => contextOf(p, id),
  );
  const list = () => read()?.attempts ?? [];
  return (
    <If when={list().length > 1}>
      <View class="gap-2" testID="attempts">
        <Heading quiet count={list().length}>{t("attempts.title")}</Heading>
        <View class="flex-row flex-wrap items-center gap-1">
          <Each of={list()} key={(a) => `${a.id}`}>
            {(a, i) => (
              <>
                <If when={i() > 0}>
                  <Text class={`tabular-nums ${TEXT.note}`} testID={`attempt-wait-${i()}`} accessibilityLabel={a().waitMs != null ? t("attempts.waited", { t: duration(a().waitMs!) }) : undefined}>
                    {attemptGap(a())}
                  </Text>
                </If>
                <If
                  when={a().id !== props.at}
                  else={
                    // the one shown: marked, not pressed
                    <View class={`flex-row items-center gap-1 rounded-(--radius-sm) px-1 py-1 ${SELECTED}`} testID={`attempt-${i()}`}>
                      <Text class={`tabular-nums ${TEXT.small}`}>{`#${a().id}`}</Text>
                      <StatusMark status={a().status} injected={a().injected ? "injected" : null} failed={a().errorIn2xx} />
                    </View>
                  }
                >
                  <Pressable label={t("attempts.open", { id: `${a().id}`, n: a().attempt })} tip={t("attempts.attempt", { n: a().attempt })} onPress={() => props.onRecord(a().id)} testID={`attempt-${i()}`}>
                    <View class="flex-row items-center gap-1">
                      <Text class={`tabular-nums ${TEXT.small}`}>{`#${a().id}`}</Text>
                      <StatusMark status={a().status} injected={a().injected ? "injected" : null} failed={a().errorIn2xx} />
                    </View>
                  </Pressable>
                </If>
              </>
            )}
          </Each>
        </View>
      </View>
    </If>
  );
}

/** The object a ranged read read, as the run's ranged reads of it covered it: a strip of its bytes, how many read
 * each stretch, and what they came to against its size. Nothing unless it is one of two or more. */
function Coverage(props: { path: string; at: number }) {
  const read = resource(
    () => [props.path, props.at] as const,
    ([p, id]) => contextOf(p, id),
  );
  return (
    <If when={read()?.coverage}>
      {(c) => (
        <Chart title={t("coverage.title")} text={coverageSaid(c())} testID="coverage">
          <RangeCoverage coverage={c()} />
        </Chart>
      )}
    </If>
  );
}

/** Every request of the record's key in the run, in time order, the one shown marked: what
 * happened to the key before and after it (written, read back, deleted, read again). Said only
 * when the key had more than this one. */
function KeyHistory(props: { path: string; bucket: string; keyName: string; at: number; onRecord: (id: number) => void }) {
  const list = resource(
    () => [props.path, props.bucket, props.keyName] as const,
    async ([p, b, k]): Promise<KeyRequest[]> => {
      try {
        return await api.runs.keyHistory(p, b, k);
      } catch {
        return [];
      }
    },
  );
  // a window of them around the one shown
  const shown = () => {
    const all = list() ?? [];
    const i = Math.max(0, all.findIndex((x) => x.id === props.at));
    const from = Math.max(0, Math.min(i - Math.floor(AROUND / 2), all.length - AROUND));
    return { rows: all.slice(from, from + AROUND), from, total: all.length };
  };
  return (
    <If when={(list()?.length ?? 0) > 1}>
      <Disclosure open title={t("keyHistory.title")} count={list()!.length} testID="key-history">
        <Card pad="none">
          <Each of={shown().rows} key={(x) => `${x.id}`}>
            {(x, i) => (
              <ListRow
                divided
                first={i() === 0}
                testID={`key-request-${shown().from + i()}`}
                label={`${x().kind} ${clock(x().time, "ms")}`}
                selected={x().id === props.at}
                disabled={x().id === props.at}
                onPress={() => props.onRecord(x().id)}
                trailing={
                  // its time, then (another request than the one shown) the chevron, at the row's end
                  <>
                    <Text class={`shrink-0 tabular-nums ${TEXT.note}`}>{duration(tookMs(x()))}</Text>
                    {/* (the one shown keeps the chevron's room, so the times stand in one column) */}
                    <View class={x().id === props.at ? "opacity-0" : ""}>
                      <Icon name="chevron-right" size={ICON.small} />
                    </View>
                  </>
                }
              >
                <View class={WIDTH.status}>
                  <StatusMark status={x().status} injected={x().injected} failed={x().errorIn2xx} />
                </View>
                <Text class={`min-w-0 flex-1 ${TEXT.small} line-clamp-1`}>{x().kind}</Text>
                <Text class={`shrink-0 ${TEXT.time}`}>{clock(x().time, "ms")}</Text>
              </ListRow>
            )}
          </Each>
        </Card>
        <If when={shown().total > shown().rows.length}>
          <Muted class={TEXT.captionSize}>{t("keyHistory.more", { n: count(shown().rows.length), of: count(shown().total) })}</Muted>
        </If>
      </Disclosure>
    </If>
  );
}
