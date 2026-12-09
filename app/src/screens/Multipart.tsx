// Multipart health: incomplete uploads, their bytes (ListParts), age and
// cost; the lifecycle verdict; adding an abort rule and aborting stale
// uploads, both behind the guard.

import { cleanup, type JSX, Scroll, signal, Text, View } from "nsh";
import { DataTable, type DataTableSort } from "nsh/base";
import { bytes, count, date, duration, money } from "../format";
import { type Key, t } from "../i18n";
import { core } from "../phrases";
import { Icon } from "../ui/icon";
import { api, asError, watch } from "../native";
import { bucket, endpoint, offerCommands, prefix, report, settings } from "../store";
import type { MpuReport, Plan, UploadRow } from "../types";
import { sectionLabel } from "../labels";
import { titleCells, Await, Badge, ProgressBar, Button, Card, Disclosure, Empty, Field, Heading, ICON, Path, ROW, rowHeight, sortRows, Stat, TABLE, ToolBar, TYPE, COLUMN, TEXT } from "../ui/kit";
import { ConfirmPlan } from "../ui/confirm";
import { Document } from "../ui/record";
import { here, remember } from "../ui/overview";

/** The sheet's page: it has the sheet's height, so its table fills what the rest leaves. */
function Sheet(props: { children: JSX.Element }) {
  return (
    <View testID="screen-multipart" class="min-h-0 flex-1 gap-4 p-4">
      {props.children}
    </View>
  );
}
const FILL = "min-h-0 flex-1 gap-4";
const TABLE_BOX = "min-h-40 flex-1";

export function Multipart() {
  // the prefix the objects show
  const pfx = prefix;
  const report_ = signal<MpuReport | null>((here().mpu ?? null));
  const progress = signal<string | null>(null);
  // why the first scan gave nothing: said in place, with Try again
  const failure = signal<string | null>(null);
  const plan = signal<Plan | null>(null);
  // the oldest first; a press on a title sorts by its column's values, not their text
  const uploadSort = signal<DataTableSort | null>({ key: "age", direction: "descending" });
  // the uploads' table measures itself: the key takes what the figures leave
  const tableWidth = signal(0);
  const KEY_ROOM = COLUMN.flag + COLUMN.age + COLUMN.parts + COLUMN.bytes + COLUMN.cost + 2;
  const keyWidth = () => (tableWidth() > 0 ? Math.max(COLUMN.keyLeast, tableWidth() - KEY_ROOM) : COLUMN.keyLeast);
  const sorted = (rows: UploadRow[]) =>
    sortRows(rows, uploadSort(), (u, key) =>
      key === "age" ? (u.ageDays ?? -1) : key === "parts" ? u.parts : key === "bytes" ? u.bytes : key === "cost" ? u.costPerMonth : key === "key" ? u.key : key === "uploadId" ? u.uploadId : u.stale ? 1 : 0,
    );
  let job: string | null = null;
  let gone = false;
  cleanup(() => {
    gone = true;
    if (job) api.cancelJob(job);
  });
  const scan = async () => {
    const ep = endpoint();
    const b = bucket();
    if (!ep || !b || progress() !== null) return;
    // busy from the press: a second one starts no second scan
    progress.set(t("common.loading"));
    failure.set(null);
    try {
      const started = await api.mpuScan(ep, b, pfx());
      if (gone) return void api.cancelJob(started);
      job = started;
      const r = await watch<MpuReport>(job, (e) => e.type === "Progress" && progress.set(core(e.progress.messageText, e.progress.message)));
      if (gone) return;
      report_.set(r);
      remember(r.endpoint, r.bucket, r.prefix, { mpu: r });
    } catch (e) {
      const err = asError(e);
      // over a report already shown, a toast; with nothing to show, the reason in its place
      if (!gone && err.kind !== "cancelled") report_() ? report(e) : failure.set(err.message);
    } finally {
      job = null;
      if (!gone) progress.set(null);
    }
  };
  const cancel = () => job && api.cancelJob(job);
  const planAbort = () => {
    const r = report_();
    if (!r) return;
    try {
      plan.set(api.planAbort(r.endpoint, r.bucket, r.uploads.filter((u) => u.stale)));
    } catch (e) {
      report(e);
    }
  };
  const planRule = async () => {
    const r = report_();
    if (!r) return;
    try {
      // the age the scan calls old: what Abort takes once, the rule takes for good
      plan.set(await api.planLifecycle(r.endpoint, r.bucket, r.prefix, r.thresholdDays));
    } catch (e) {
      report(e);
    }
  };
  // no rule is a caution (uploads may be kept and billed), not an error: nothing failed
  const tone = (s: string) => (s === "covered" ? "ok" : s === "unknown" ? "quiet" : "warn");
  const age = (r: MpuReport) => t("common.days", { n: r.thresholdDays });
  // the section's commands: in the palette and on their shortcuts, as on its row
  offerCommands(
    () => sectionLabel("multipart"),
    () => [
      { id: "mpu-scan", label: report_() ? t("overview.rescan") : t("common.scan"), icon: "refresh-cw", shortcut: "mod+shift+r", disabled: !bucket() || progress() !== null, run: () => void scan() },
      { id: "mpu-rule", label: t("mpu.generateRule"), icon: "plus", shortcut: "mod+shift+n", disabled: !report_() || report_()!.lifecycle.status === "covered", run: () => void planRule() },
      { id: "mpu-abort", label: report_() ? t("mpu.abortOlder", { age: age(report_()!) }) : t("mpu.abort"), icon: "trash", shortcut: "mod+shift+backspace", disabled: !report_() || report_()!.staleUploads === 0, run: planAbort },
    ],
  );
  if (!report_()) void scan();

  return (
    <Sheet>
      <ToolBar scope={`${bucket() ?? ""}/${pfx()}`}>
        {/* once, by hand: beside the rule that does it for good (its dialog says what goes) */}
        <If when={report_()}>
          {(r) => <Button small variant="outline" label={t("mpu.abortOlder", { age: age(r()) })} onPress={planAbort} disabled={r().staleUploads === 0} tip={r().staleUploads === 0 ? t("mpu.noneOlder", { age: age(r()) }) : undefined} testID="plan-abort" />}
        </If>
        <Button small variant={report_() ? "outline" : "primary"} label={report_() ? t("overview.rescan") : t("common.scan")} shortcut="mod+shift+r" onPress={scan} disabled={!bucket() || progress() !== null} testID="mpu-scan" />
        <If when={progress()}>
          <Button small variant="ghost" label={t("common.cancel")} onPress={cancel} testID="mpu-cancel" />
        </If>
      </ToolBar>
      {/* scanning again over what the last scan found */}
      <If when={report_() && progress()}>{(p) => <ProgressBar value={null} label={p()} />}</If>
      <Await loading={!report_() && progress() !== null} error={failure()} retry={scan} waiting={progress() ?? undefined} testID="mpu">
        <If when={report_()} else={<Empty icon="layers" text={bucket() ? t("mpu.notScanned") : t("common.chooseBucket")} />}>
          {(r) => (
            <View class={FILL}>
              {/* the figures side by side, the lifecycle's verdict and rule under them, full width */}
              <View class="flex-row flex-wrap gap-3">
                <Stat
                  class="min-w-44 flex-1"
                  label={t("overview.uploads")}
                  value={count(r().totalUploads)}
                  detail={`${bytes(r().totalBytes)} · ${t("mpu.stale", { n: count(r().staleUploads), age: age(r()) })}`}
                  tone={r().staleUploads ? "warn" : "plain"}
                  testID="mpu-size"
                />
                <Stat class="min-w-44 flex-1" label={t("mpu.costMonth")} value={money(r().costPerMonth, r().currency)} detail={`${t("mpu.costSoFar")}: ${money(r().costSoFar, r().currency)}`} testID="mpu-cost" />
              </View>
              <Card testID="lifecycle-verdict">
                {/* the verdict, and on its row what can be done about it */}
                <View class="min-h-8 flex-row flex-wrap items-center gap-2">
                  <Heading>{t("mpu.lifecycle")}</Heading>
                  {/* on the row's middle (a badge alone keeps to its start) */}
                  <View class="justify-center">
                    <Badge label={t(`mpu.lifecycle.${r().lifecycle.status}` as Key)} tone={tone(r().lifecycle.status)} />
                  </View>
                  <If when={r().lifecycle.status !== "covered"}>
                    <View class="flex-1" />
                    {/* the fix: a rule that aborts what is left, the section's one primary */}
                    <Button variant="primary" label={t("mpu.generateRule")} onPress={planRule} testID="plan-rule" />
                  </If>
                </View>
                <Text class={TEXT.body}>{core(r().lifecycle.messageText, r().lifecycle.message)}</Text>
                <If when={r().lifecycle.status !== "covered"}>
                  <Disclosure title={t("mpu.suggestedRule")}>
                    <Document text={r().lifecycle.suggestedRule} testID="lifecycle-rule" />
                  </Disclosure>
                </If>
              </Card>
              <If when={r().uploads.length > 0} else={<Empty text={t("mpu.noneFound")} />}>
                {/* the table takes the sheet's remaining height: no box of its own to scroll in a scroll */}
                <Card pad="none" class={TABLE_BOX} onWidth={(w) => tableWidth.set(w)}>
                  <DataTable
                    testID="uploads"
                    class="min-h-0 flex-1"
                    columns={[
                      // fits Buckets' section at the least window without a sideways scroll: how old, not the day it began
                      // the upload's id is the request inspector's: the columns that decide stay whole
                      { key: "flag", title: "", width: COLUMN.flag, resizable: false },
                      // the key takes the room the figures leave (the table measures itself), cut in its middle
                      { key: "key", title: t("mpu.key"), width: keyWidth(), minWidth: COLUMN.keyLeast, sortable: true },
                      { key: "age", title: t("mpu.age"), width: COLUMN.age, align: "end", sortable: true },
                      { key: "parts", title: t("mpu.parts"), width: COLUMN.parts, align: "end", sortable: true },
                      { key: "bytes", title: t("mpu.bytes"), width: COLUMN.bytes, align: "end", sortable: true },
                      { key: "cost", title: t("mpu.costMonth"), width: COLUMN.cost, align: "end", sortable: true },
                    ]}
                    // the titles as every table draws them: the key sorts, and the four figures at their end
                    renderHeaderCell={titleCells(() => [{}, { sortable: true }, ...Array.from({ length: 4 }, () => ({ sortable: true, align: "end" }))])}
                    // an old upload is marked in its first cell (an icon), not shouted: the one way a row says it
                    data={sorted(r().uploads).map((u) => ({ flag: u.stale ? "!" : "", key: u.key, age: u.ageDays == null ? "—" : duration(u.ageDays * 86400000, "age"), parts: count(u.parts), bytes: u.partsError ? "?" : bytes(u.bytes), cost: money(u.costPerMonth, r().currency) }))}
                    fontSize={TYPE.body}
                    rowHeight={rowHeight(ROW.table)}
                    classes={TABLE}
                    // figures at the end of their cells (no tabular digits in a cell: GTK cuts the last one)
                    renderCell={
                      (c) =>
                            c.key === "flag" ? (
                              c.text ? (
                                <Icon name="triangle-exclamation-point" size={ICON.small} tint="warn" />
                              ) : (
                                <View />
                              )
                            ) : c.key === "key" ? (
                              // a key is cut in its middle, never at its end: both ends tell two apart
                              <Text class={`${TEXT.body} line-clamp-1`} style={{ textOverflow: "ellipsis-middle" }}>{c.text}</Text>
                            ) : (
                              <View class="flex-1 items-end justify-center">
                                <Text class={`${TEXT.small} tabular-nums`}>{c.text}</Text>
                              </View>
                            )
                    }
                    sort={uploadSort()}
                    onSortChange={({ sort }) => uploadSort.set(sort)}
                  />
                </Card>
                <Text class={TEXT.meta}>{`${t("mpu.scanned")} ${date(r().scannedAt)}`}</Text>
              </If>
            </View>
          )}
        </If>
      </Await>
      <ConfirmPlan
        plan={plan()}
        onClose={(o) => {
          plan.set(null);
          if (o) void scan();
        }}
      />
    </Sheet>
  );
}
