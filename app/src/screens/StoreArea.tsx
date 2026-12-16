// Buckets: the store's side, in one place. The endpoint's buckets in the
// sidebar, buckets only (a prefix is the objects' own, opened there);
// beside it one row of sections — the chosen prefix's objects (an object's
// versions open from its inspector), its size and its incomplete uploads.
// The row is the one way to each (a finding whose fix
// is one of them opens it too); a terminal has the same row. Each section's
// commands are in the palette and on their shortcuts too.

import { cleanup, effect, resource, Text, untracked, View } from "nsh";
import { Tree, type TreeItem } from "nsh/base";
import { isAvailable } from "nsh/desktop";
import { t } from "../i18n";
import { sectionLabel } from "../labels";
import { api, asError } from "../native";
import { bucket, chooseBucket, copy, endpoint, endpoints, go, prefix, showInSidebar, STORE_TABS, type StoreTab, storeTab } from "../store";
import { Icon } from "../ui/icon";
import { Button, IconButton, Loading, Notice, popupMenu, READING, ROWS, Segmented, SideHeader, TEXT } from "../ui/kit";
import { failureOf, failureTitle } from "./Endpoints";
import type { SondeError } from "../types";
import { bytes, count } from "../format";
import { here } from "../ui/overview";
import { Browse } from "./Browse";
import { Capacity } from "./Capacity";
import { Multipart } from "./Multipart";

function screen(s: StoreTab) {
  switch (s) {
    case "browse":
      return <Browse />;
    case "multipart":
      return <Multipart />;
    case "capacity":
      return <Capacity />;
  }
}

const bucketId = (b: string) => `b:${b}`;

/** The endpoint's buckets, a row each: the sidebar lists buckets only (a prefix is opened among the objects, whose
 * path says it). The state lives with the place; the list itself is drawn in the sidebar, under the places. */
function useBuckets() {
  const buckets = resource(endpoint, (ep) => api.buckets(ep));
  // no bucket open yet: the first, rather than a page asking for one
  effect(() => {
    const list = buckets.error() ? null : buckets();
    if (!list?.length) return;
    untracked(() => {
      if (!bucket() || !list.some((b) => b.name === bucket())) chooseBucket(list[0].name);
    });
  });
  const refresh = () => buckets.refetch();
  const items = (): TreeItem[] => (buckets.error() ? [] : (buckets() ?? [])).map((bk) => ({ id: bucketId(bk.name), label: bk.name }));
  const selected = () => (bucket() ? bucketId(bucket()!) : null);
  const choose = (id: string) => {
    if (id.startsWith("b:")) chooseBucket(id.slice(2));
  };

  const menu = (b: string) => {
    if (!isAvailable) return;
    void popupMenu([
      { label: t("store.copyName"), icon: "copy", run: () => copy(b) },
      { label: t("store.copyUri"), icon: "link", run: () => copy(`s3://${b}/`) },
    ]);
  };

  const list = () => (
    <View class="flex-1">
      <SideHeader title={t("browse.buckets")}>
        <IconButton icon="refresh-cw" label={t("common.refresh")} onPress={refresh} testID="buckets-refresh" />
      </SideHeader>
      {/* on their way, failed (why, and again), none, or the tree: each said truly */}
      {/* (why, and what to do, in the place itself: never a transport's words beside "Choose a bucket") */}
      <If when={buckets.error()}>
        <View class="gap-2 px-3">
          <Text testID="buckets-error" class={TEXT.error}>{`${t("store.bucketsFailed")}: ${listTitle(listFailureOf(asError(buckets.error())))}`}</Text>
          <View class="flex-row">
            <Button small variant="outline" icon="refresh-cw" label={t("error.retry")} onPress={refresh} />
          </View>
        </View>
      </If>
      <If when={!buckets.error() && buckets.state() === "pending"}>
        <Loading class="px-4" />
      </If>
      <If when={!buckets.error() && buckets.state() !== "pending" && (buckets() ?? []).length === 0}>
        <Text class={`px-4 ${TEXT.note}`}>{t("store.noBuckets")}</Text>
      </If>
      <Tree
        testID="bucket-tree"
        accessibilityLabel={t("browse.buckets")}
        items={items()}
        selected={selected()}
        onSelectedChange={({ selected: id }) => choose(id)}
        class="min-h-0 flex-1"
        listClass="px-2 pb-2"
        // the tree marks its focused row itself; a ring would be cut by the rows around it
        itemClass={ROWS.tree}
        renderItem={(entry) => (
          <View testID={`bucket-${entry.label}`} onContextMenu={() => menu(entry.label)} class="h-7 flex-row items-center gap-2 px-1">
            <Icon name="database" tint="foreground" />
            <Text class="min-w-0 flex-1 text-body line-clamp-1 text-foreground">{entry.label}</Text>
          </View>
        )}
      />
    </View>
  );
  return { list, error: () => buckets.error() };
}

/** Why a listing of the buckets failed. A test's failures, and one of its own: keys that may read a bucket but not
 * list them all (AccessDenied on ListBuckets) are not refused keys, and still open a bucket named to them. */
type ListFailure = ReturnType<typeof failureOf> | "denied";
function listFailureOf(e: SondeError): ListFailure {
  const f = failureOf(e);
  return f === "other" && (e.code === "AccessDenied" || (e.status === 403 && !e.code)) ? "denied" : f;
}
const listTitle = (f: ListFailure) => (f === "denied" || f === "other" ? t(`store.listFailed.${f}`) : failureTitle(f));
/** What to do next about a listing that failed (Buckets has no test: refresh is its "again"). */
function listNext(f: ListFailure): string {
  const id = endpoint() ?? "";
  const e = endpoints().find((x) => x.id === id);
  return t(`store.listNext.${f}`, { url: e?.url ?? "", creds: e?.credentials ?? "", id });
}

/** The buckets could not be listed and none is chosen: what failed and what to do next, then the store's own words.
 * In place of the sections, which have no bucket to be about. (With a bucket chosen, by a link or from a run, its
 * sections show and the sidebar says the listing failed: keys scoped to one bucket still browse it.) */
function BucketsFailed(props: { error: unknown }) {
  const e = () => asError(props.error);
  const f = () => listFailureOf(e());
  return (
    <View testID="buckets-failed" class="flex-1 items-center justify-center p-6">
      <View class={READING}>
        <Notice tone="error" title={`${t("store.bucketsFailed")}: ${listTitle(f())}`} text={`${listNext(f())}\n${e().message}`} />
      </View>
    </View>
  );
}

/** What is known of the bucket and prefix shown, said in its section's title: "Size · 1.2 GiB",
 * "Incomplete uploads · 12" (a warn dot while any is stale). What the v20 tiles said,
 * without the tiles: found out as the objects open (`useBucketFacts`), nothing while it is not known. */
const knownOf = (s: StoreTab): { said?: string; mark?: { tone: "warn"; label: string } } => {
  const k = here();
  if (s === "capacity" && k.size) return { said: bytes(k.size.totalBytes) };
  if (s === "multipart" && k.mpu && k.mpu.totalUploads > 0)
    return { said: count(k.mpu.totalUploads), mark: k.mpu.staleUploads > 0 ? { tone: "warn", label: t("mpu.stale", { n: count(k.mpu.staleUploads), age: t("common.days", { n: k.mpu.thresholdDays }) }) } : undefined };
  return {};
};

/** The sections of Buckets, in one row: Objects, Size, Incomplete uploads; each with what is known of it. */
const sections = () =>
  STORE_TABS.map((s) => {
    const title = s === "browse" ? t("nav.objects") : sectionLabel(s);
    const k = knownOf(s);
    return { value: s, title: k.said ? `${title} · ${k.said}` : title, mark: k.mark };
  });

/** A section, rebuilt per section and per place (endpoint, bucket, prefix): each owns its jobs,
 * and another bucket's report is never left under this one's name. */
function Section() {
  return (
    <Each of={[{ tab: storeTab(), at: `${storeTab()}\n${endpoint()}\n${bucket()}\n${prefix()}` }]} key={(x) => x.at}>
      {(x) => <View class="min-h-0 flex-1">{screen(x().tab)}</View>}
    </Each>
  );
}

export function StoreArea() {
  // the buckets are the sidebar's list while this place shows
  const { list, error } = useBuckets();
  cleanup(showInSidebar("store", list));
  return (
    <View class="flex-1" testID="screen-store">
      <If when={!bucket() && error()} else={
        <>
          {/* the sections (each says the bucket and prefix it is about itself) */}
          <View class="flex-row items-center px-4 pt-4">
            <Segmented testID="store-section" value={storeTab()} items={sections()} onChange={(s) => go(s as StoreTab)} />
          </View>
          <Section />
        </>
      }>
        {(e) => <BucketsFailed error={e()} />}
      </If>
    </View>
  );
}
