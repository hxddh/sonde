// Where a program runs as it is: each thing it relies on beside how each store it was replayed on answered, by that
// store's newest replay. A cell pressed says what it rests on.

import { signal, Text, View } from "nsh";
import { Button as BaseButton } from "nsh/base";
import { count, date } from "../format";
import { t } from "../i18n";
import { SYMBOL, verdictLabel, verdictTone } from "../labels";
import { core } from "../phrases";
import { endpoints } from "../store";
import type { Relied, StoresTried, StoreTried, Verdict } from "../types";
import { Badge, Button, Card, FOCUS, Muted, Section, SimpleTable, TEXT, textual, TONE, WIDTH } from "./kit";

const storeName = (id: string) => endpoints().find((e) => e.id === id)?.name ?? id;

/** How `store` answered the probe of `on`: null where its replay did not try it. */
const answerOf = (store: StoreTried, on: Relied): Relied | null => store.relies.find((r) => r.probe === on.probe) ?? null;
/** Not tried: no answer kept, or a probe that did not run. */
const tried = (v: Verdict | undefined) => v !== undefined && v !== "skipped" && v !== "error";

/** The matrix in a sentence: of the pairs of a store and a thing relied on, how many passed, differ, fail and were not tried. */
export function coverageSaid(c: StoresTried): string {
  const all = c.stores.flatMap((s) => c.relies.map((on) => answerOf(s, on)?.verdict));
  const n = (of: (v: Verdict | undefined) => boolean) => all.filter(of).length;
  const parts = [
    ["coverage.pass", n((v) => v === "pass")],
    ["coverage.differs", n((v) => v === "differs")],
    ["coverage.fails", n((v) => v === "fail" || v === "unsupported")],
    ["coverage.untried", n((v) => !tried(v))],
  ] as const;
  return [t("coverage.said", { n: count(c.relies.length), stores: count(c.stores.length) }), ...parts.filter(([, k]) => k > 0).map(([key, k]) => t(key, { n: count(k) }))].join(" · ");
}

export function StoreCoverage(props: { coverage: StoresTried; program: string; onOpen?: (path: string) => void }) {
  const c = () => props.coverage;
  /** the cell chosen: a store's place, and a thing relied on (-1: its replayed requests) */
  const chosen = signal<{ store: number; row: number } | null>(null);
  const cell = (store: number, row: number) => {
    const s = c().stores[store];
    if (row < 0) {
      // (a replay kept before 46.0 says not how many were answered otherwise)
      const known = s.compared != null && s.differ != null;
      const verdict: Verdict = !known || s.compared === 0 ? "skipped" : s.differ! > 0 ? "differs" : "pass";
      return { verdict, says: known ? t("coverage.requests", { n: count(s.compared! - s.differ!), of: count(s.compared!) }) : t("coverage.requestsUnknown") };
    }
    const a = answerOf(s, c().relies[row]);
    return { verdict: a?.verdict ?? ("skipped" as Verdict), says: a && a.verdict !== "skipped" ? core(a.summaryText, a.summary) : t("coverage.notTried") };
  };
  const rowName = (row: number) => (row < 0 ? t("coverage.replayed") : core(c().relies[row].titleText, c().relies[row].title));
  const rows = () => [-1, ...c().relies.map((_, i) => i)];
  const word = (v: Verdict) => (tried(v) ? verdictLabel(v) : t("coverage.none"));
  return (
    <Section testID="history-coverage" title={t("coverage.title", { program: props.program })} description={coverageSaid(c())} plain>
      <If when={!textual()} else={<SimpleTable columns={[t("coverage.relies"), ...c().stores.map((s) => storeName(s.endpoint))]} rows={rows().map((r) => [rowName(r), ...c().stores.map((_, i) => word(cell(i, r).verdict))])} />}>
        <Card>
          <View testID="coverage" class="gap-1">
            <View class="flex-row items-end gap-1">
              <Text class={`min-w-0 flex-1 ${TEXT.note}`}>{t("coverage.relies")}</Text>
              <Each of={c().stores} key={(s) => s.endpoint}>{(s) => <Text class={`${WIDTH.figure} text-center line-clamp-2 ${TEXT.small}`}>{storeName(s().endpoint)}</Text>}</Each>
            </View>
            <Each of={rows()}>
              {(row) => (
                <View class="flex-row items-center gap-1">
                  <View class="min-w-0 flex-1">
                    <Text class={`line-clamp-1 ${TEXT.small}`}>{rowName(row())}</Text>
                  </View>
                  <Each of={c().stores} key={(s) => s.endpoint}>
                    {(s, i) => {
                      const x = () => cell(i(), row());
                      const on = () => chosen()?.store === i() && chosen()?.row === row();
                      return (
                        <BaseButton
                          testID={`coverage-${i()}-${row()}`}
                          accessibilityLabel={`${rowName(row())}, ${storeName(s().endpoint)}: ${word(x().verdict)}`}
                          accessibilityState={{ selected: on() }}
                          onPress={() => chosen.set(on() ? null : { store: i(), row: row() })}
                          class={`h-7 ${WIDTH.figure} flex-row items-center justify-center gap-1 rounded-(--radius-sm) border ${on() ? "border-foreground" : "border-transparent"} ${tried(x().verdict) ? TONE[verdictTone(x().verdict)].badge : "bg-bar-track"} hover:border-border ${FOCUS}`}
                        >
                          {/* its mark and its word: never by colour alone */}
                          <Text class={`${TEXT.small} ${tried(x().verdict) ? TONE[verdictTone(x().verdict)].text : "text-muted-foreground"}`}>{`${SYMBOL[tried(x().verdict) ? x().verdict : "skipped"]} ${word(x().verdict)}`}</Text>
                        </BaseButton>
                      );
                    }}
                  </Each>
                </View>
              )}
            </Each>
          </View>
          {/* what the cell rests on: the request that showed the need, what the store answered, and the replay that asked */}
          <If when={chosen()}>
            {(at) => {
              const s = () => c().stores[at().store];
              const x = () => cell(at().store, at().row);
              const on = () => c().relies[at().row];
              return (
                <View testID="coverage-evidence" class="mt-3 gap-2 border-t border-border pt-3">
                  <View class="flex-row flex-wrap items-center gap-2">
                    <Badge label={word(x().verdict)} tone={verdictTone(x().verdict)} />
                    <Text class={`min-w-0 flex-1 ${TEXT.body}`}>{`${rowName(at().row)} · ${storeName(s().endpoint)}`}</Text>
                    <If when={props.onOpen}>
                      <Button small variant="outline" label={t("coverage.open")} onPress={() => props.onOpen!(s().run)} testID="coverage-open" />
                    </If>
                  </View>
                  <Text class={TEXT.small}>{x().says}</Text>
                  <If when={on()}>
                    <Muted class="text-small">{t("coverage.need", { kind: on().kind, n: on().requests, seen: core(on().seenText, on().seen) })}</Muted>
                  </If>
                  <Muted class="text-small">{t("coverage.replay", { at: date(s().created) })}</Muted>
                </View>
              );
            }}
          </If>
        </Card>
      </If>
    </Section>
  );
}
