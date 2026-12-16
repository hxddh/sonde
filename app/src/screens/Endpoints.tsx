// Endpoints: add, edit, import from AWS profiles, test connectivity. (Whether a program works on one is asked
// from its run: Compare › On another store…)

import { batch, cleanup, computed, effect, platform, signal, Text, untracked, View } from "nsh";
import { count, duration } from "../format";
import { t } from "../i18n";
import { vendorName } from "../labels";
import { api, asError } from "../native";
import { endpoint, endpoints, endpointsMode, notify, refreshEndpoints, report } from "../store";
import type { ConnectivityReport, EndpointView, Failure, SondeError } from "../types";
import { Actions, Badge, Button, Card, Check, Choice, Dot, Empty, Field, FORM, Heading, IconButton, IconTile, More, Muted, Notice, Page, PageHeader, Row, SwitchRow, confirmAlert, TEXT } from "../ui/kit";
import { CELL, ConfigNotice, GRID } from "./Settings";

type Draft = {
  id: string;
  name: string;
  url: string;
  region: string;
  pathStyle: boolean;
  caFile: string;
  vendor: string;
  credentials: string;
  profile: string;
  buckets: string;
};

/** Where a CA file is, as the system writes a path. */
const CA_EXAMPLE = platform.os === "windows" ? "C:\\certs\\ca.pem" : "/etc/ssl/my-ca.pem";
const blank = (): Draft => ({ id: "", name: "", url: "", region: "us-east-1", pathStyle: false, caFile: "", vendor: "other", credentials: "default", profile: "", buckets: "" });

const fromView = (e: EndpointView): Draft => ({ id: e.id, name: e.name, url: e.url, region: e.region, pathStyle: e.pathStyle, caFile: e.caFile ?? "", vendor: e.vendor, credentials: "keep", profile: "", buckets: e.buckets.join(", ") });

/** The field of the form a refused save is about, from what the refusal says: its id (taken, or not
 * letters and digits), its URL (not one, or not http), its profile (none named). None: said as a toast. */
export type RefusedField = "id" | "url" | "profile";
export function refusedField(why: string): RefusedField | null {
  if (/\bURL\b/.test(why)) return "url";
  if (/\bprofile name\b/.test(why)) return "profile";
  if (/\bid\b/.test(why)) return "id";
  return null;
}

function Form(props: { initial: Draft; editing: boolean; onDone: () => void; onSaved?: (id: string) => void }) {
  const d = signal<Draft>(props.initial);
  const set = (k: keyof Draft, v: string | boolean) => {
    const f = refused()?.field;
    if (f === k || (k === "name" && f === "id")) refused.set(null);
    d.update((x) => ({ ...x, [k]: v }));
  };
  const vendors = api.vendors();
  // an id from the name: its ASCII letters and digits ("endpoint" for a name
  // with none), made unique among the endpoints there are, so adding never
  // replaces one
  const idFor = (x: Draft) => {
    if (props.editing) return x.id;
    const base = x.name.trim().toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "") || "endpoint";
    const taken = new Set(endpoints().map((e) => e.id));
    let id = base;
    for (let i = 2; taken.has(id); i++) id = `${base}-${i}`;
    return id;
  };
  const save = () => {
    const x = d();
    // what is missing is said on its field: Save is never a control that does nothing
    if (!x.url.trim()) return void refused.set({ field: "url", why: t("endpoints.urlNeeded") });
    const id = idFor(x);
    try {
      api.saveEndpoint({
        adding: !props.editing,
        id,
        // an endpoint with no name is called by its id: the one it is saved under
        name: x.name.trim() || id,
        url: x.url.trim(),
        region: x.region.trim(),
        pathStyle: x.pathStyle,
        caFile: x.caFile.trim() || null,
        vendor: x.vendor,
        buckets: x.buckets.split(",").map((b) => b.trim()).filter(Boolean),
        credentials: x.credentials,
        profile: x.profile.trim() || null,
      });
      refreshEndpoints();
      props.onSaved?.(id);
      props.onDone();
    } catch (e) {
      // the field the save was refused for says why under itself (and to a screen reader); anything else is a toast
      const why = asError(e).message;
      const field = refusedField(why);
      refused.set(field ? { field, why } : null);
      if (!field) report(e);
    }
  };
  // which field a save was refused for, until it is typed in again
  const refused = signal<{ field: RefusedField; why: string } | null>(null);
  const errorOf = (field: RefusedField) => (refused()?.field === field ? refused()!.why : null);
  const creds = [
    ...(props.editing ? [{ value: "keep", title: t("endpoints.cred.keep") }] : []),
    { value: "default", title: t("endpoints.cred.default") },
    { value: "profile", title: t("endpoints.cred.profile") },
    { value: "env", title: t("endpoints.cred.env") },
    { value: "imds", title: t("endpoints.cred.imds") },
    { value: "anonymous", title: t("endpoints.cred.anonymous") },
  ];
  return (
    <View testID="endpoint-form" class="gap-4">
      <Heading>{props.editing ? t("endpoints.edit") : t("endpoints.addTitle")}</Heading>
      {/* its id (what runs and settings name it by) is made from the name, once: never asked for */}
      <Field label={t("endpoints.field.name")} value={d().name} onChange={(v) => set("name", v)} onSubmit={save} testID="ep-name" error={errorOf("id")} />
      <View class={GRID}>
        <Choice
          class={CELL}
          label={t("endpoints.field.vendor")}
          value={d().vendor}
          items={vendors.map((v) => ({ value: v.id, title: vendorName(v) }))}
          onChange={(v) => {
            const info = vendors.find((x) => x.id === v);
            batch(() => {
              if (info) {
                // the old vendor's address and region, untouched, follow the vendor
                const was = vendors.find((x) => x.id === d().vendor);
                const wasUrl = was ? was.urlTemplate.replace("{region}", d().region || was.region) : "";
                const region = !d().region || d().region === "us-east-1" || d().region === was?.region ? info.region : d().region;
                if (!d().url || d().url === wasUrl) set("url", info.urlTemplate.replace("{region}", region));
                set("pathStyle", info.pathStyle);
                set("region", region);
              }
              set("vendor", v);
            });
          }}
        />
        <Field class={CELL} label={t("endpoints.field.region")} value={d().region} onChange={(v) => set("region", v)} onSubmit={save} testID="ep-region" mono />
      </View>
      <Field label={t("endpoints.field.url")} value={d().url} onChange={(v) => set("url", v)} onSubmit={save} placeholder="https://s3.eu-west-1.amazonaws.com" testID="ep-url" mono error={errorOf("url")} />
      <SwitchRow label={t("endpoints.field.pathStyle")} checked={d().pathStyle} onChange={(v) => set("pathStyle", v)} testID="ep-path-style" />
      <View class={GRID}>
        <Choice class={CELL} label={t("endpoints.field.credentials")} value={d().credentials} items={creds} onChange={(v) => set("credentials", v)} testID="ep-creds" />
        <If when={d().credentials === "profile"} else={<View class={CELL} />}>
          <Field class={CELL} label={t("endpoints.field.profile")} value={d().profile} onChange={(v) => set("profile", v)} onSubmit={save} mono error={errorOf("profile")} />
        </If>
      </View>
      {/* the two rarely needed, side by side: the form's foot stays in a short window */}
      <View class={GRID}>
        <Field class={CELL} label={t("endpoints.field.ca")} value={d().caFile} onChange={(v) => set("caFile", v)} onSubmit={save} placeholder={CA_EXAMPLE} mono />
        <Field class={CELL} label={t("endpoints.field.buckets")} value={d().buckets} onChange={(v) => set("buckets", v)} onSubmit={save} placeholder="logs, backups" mono />
      </View>
      <Actions note={<Muted class="text-small">{t("endpoints.cred.note")}</Muted>}>
        <Button variant="ghost" label={t("common.cancel")} onPress={props.onDone} testID="ep-cancel" />
        <Button variant="primary" label={t("common.save")} onPress={save} testID="ep-save" />
      </Actions>
    </View>
  );
}

/** The store's codes for keys it does not take (sonde-core's `refuses_keys`). AccessDenied, or a 403 alone, is keys
 * taken and this request refused (a key allowed one bucket, not the list). */
const KEYS_REFUSED = ["InvalidAccessKeyId", "SignatureDoesNotMatch", "ExpiredToken", "InvalidToken"];

/** What failed, from the error a store's answer (or none) gave: as sonde-core's `ConnectivityReport::failure_of`. */
export function failureOf(e: SondeError): Failure {
  if (e.kind === "credentials") return "credentials";
  // nothing answered: a transport error alone (a CA file that cannot be read is `config`, no connection tried)
  if (e.kind === "transport") return "unreachable";
  if (e.code && KEYS_REFUSED.includes(e.code)) return "keysRefused";
  return "other";
}

/** A test's or a listing's failure in its words: what failed, as a title. */
export const failureTitle = (f: Failure) => t(`endpoints.failed.${f}`);

/** What to do next about a failure of the endpoint `id`, as `sonde endpoints test` says it: where to look, by what
 * failed (the endpoint's URL and credentials named). */
function nextStep(f: Failure, id: string, creds?: string | null): string {
  const e = endpoints().find((x) => x.id === id);
  return t(`endpoints.next.${f}`, { url: e?.url ?? "", creds: creds || e?.credentials || "" });
}

/** What a test found, said once: reachable (a note) or not (what went wrong, and its request). */
function TestResult(props: { report: ConnectivityReport }) {
  const r = () => props.report;
  const facts = (): string => {
    const out: [string, string][] = [];
    if (r().credentialsSource) out.push([t("endpoints.credentials"), r().credentialsSource!]);
    if (r().bucketCount !== null) out.push([t("browse.buckets"), count(r().bucketCount!)]);
    if (r().owner) out.push([t("endpoints.owner"), r().owner!]);
    if (r().server) out.push([t("endpoints.server"), r().server!]);
    // who the credentials are, or why that is not known: one line
    // (not asked of a test that failed: 38.0 said "Other has no STS GetCallerIdentity" under a refusal)
    const who = r().ok ? [r().identity ? `${r().identity!.arn ?? ""} (${r().identity!.account ?? ""})` : "", r().identityNote ?? ""].filter(Boolean).join(" · ") : "";
    if (who) out.push([t("endpoints.identity"), who]);
    // what went wrong whole: the store's code and status, and the request id to quote
    const e = r().error;
    const said = e ? [e.message, [e.code, e.status ? `${e.status}` : null].filter(Boolean).join(" "), e.requestId ? `${t("common.requestId")}: ${e.requestId}` : ""].filter(Boolean).join(" · ") : null;
    // and what to do next: what to look at, or what to try the store with
    const next = r().ok ? t("endpoints.nextOk", { compare: t("compare.another") }) : nextStep(failed(r()), r().endpoint, r().credentialsSource);
    return [...(said ? [said] : []), ...out.map(([k, v]) => `${k}: ${v}`), next].join("\n");
  };
  return (
    <Notice testID="test-result" tone={r().ok ? "info" : "error"} icon={r().ok ? "circle-check" : undefined} title={testTitle(r())} text={facts()} />
  );
}

/** What failed in a test that failed. */
const failed = (r: ConnectivityReport): Failure => r.failure ?? (r.error ? failureOf(r.error) : "other");

/** A test's outcome in a few words: reachable in so long, or what failed (the keys refused are not "Not reachable"). */
const testTitle = (r: ConnectivityReport) => (r.ok ? t("endpoints.reachable", { ms: duration(r.latencyMs) }) : failureTitle(failed(r)));

function Import(props: { onDone: () => void }) {
  const items = api.importableProfiles();
  const chosen = signal<Record<string, boolean>>({});
  const names = () => items.filter((e) => chosen()[e.id]).map((e) => e.credentials.replace(/^profile /, ""));
  const doImport = () => {
    try {
      const n = api.importProfiles(names());
      refreshEndpoints();
      notify(t("welcome.imported", { n }));
      props.onDone();
    } catch (e) {
      report(e);
    }
  };
  return (
    <View class="gap-4">
      <Heading>{t("endpoints.importTitle")}</Heading>
      <If when={items.length > 0} else={<Muted>{t("endpoints.importNone")}</Muted>}>
        <View class="gap-2">
          <Each of={items}>
            {(e) => <Check label={`${e().name} — ${e().url}`} checked={!!chosen()[e().id]} onChange={(v) => chosen.update((c) => ({ ...c, [e().id]: v }))} />}
          </Each>
        </View>
      </If>
      <Actions>
        <Button variant="ghost" label={t("common.cancel")} onPress={props.onDone} />
        <Button variant="primary" label={t("welcome.importDo")} onPress={doImport} disabled={names().length === 0} testID="import-do" />
      </Actions>
    </View>
  );
}

export function Endpoints() {
  const mode = signal<"list" | "add" | "import" | { edit: EndpointView }>(endpointsMode());
  // the welcome asked for the form
  effect(() => {
    const m = endpointsMode();
    if (m !== "list") untracked(() => batch(() => (mode.set(m), endpointsMode.set("list"))));
  });
  let alive = true;
  cleanup(() => {
    alive = false;
  });
  // whether ~/.aws/config has profiles not configured yet: read again as the endpoints change (an import, a removal)
  const importable = computed(() => {
    endpoints();
    try {
      return api.importableProfiles().length > 0;
    } catch {
      return false;
    }
  });
  const tests = signal<Record<string, ConnectivityReport | "running">>({});
  // each endpoint's newest test: an older one still running (the endpoint since saved, and tested again) says nothing
  const asked = new Map<string, number>();
  const test = async (id: string) => {
    const n = (asked.get(id) ?? 0) + 1;
    asked.set(id, n);
    tests.update((x) => ({ ...x, [id]: "running" }));
    try {
      const r = await api.testEndpoint(id);
      if (!alive || asked.get(id) !== n || !endpoints().some((e) => e.id === id)) return;
      tests.update((x) => ({ ...x, [id]: r }));
    } catch (e) {
      if (!alive || asked.get(id) !== n) return;
      report(e);
      tests.update((x) => {
        const { [id]: _, ...rest } = x;
        return rest;
      });
    }
  };
  const forget = (id: string) => {
    // (a test still running for it says nothing)
    asked.set(id, (asked.get(id) ?? 0) + 1);
    tests.update((x) => {
      const { [id]: _, ...rest } = x;
      return rest;
    });
  };
  const remove = async (e: EndpointView) => {
    if (!(await confirmAlert({ title: t("endpoints.removeTitle", { name: e.name }), text: t("endpoints.removeText"), commit: t("common.remove") }))) return;
    try {
      api.removeEndpoint(e.id);
      forget(e.id);
      refreshEndpoints();
      notify(t("endpoints.removed", { name: e.name }));
    } catch (err) {
      report(err);
    }
  };
  const form = () => {
    const m = mode();
    if (m === "list") return null;
    if (m === "import") return <Import onDone={() => mode.set("list")} />;
    // saved, it is tested at once: its result under its row (38.0: untested until its ⋯ was found)
    if (m === "add") return <Form initial={blank()} editing={false} onDone={() => mode.set("list")} onSaved={(id) => void test(id)} />;
    return <Form initial={fromView(m.edit)} editing onDone={() => mode.set("list")} onSaved={(id) => void test(id)} />;
  };
  const row = (e: EndpointView) => {
    const r = () => tests()[e.id];
    return (
      <View testID={`endpoint-${e.id}`} class="gap-2">
        <View class="flex-row items-center gap-3">
          <IconTile icon="server" tint="foreground" />
          <View class="min-w-0 flex-1 gap-1">
            <View class="flex-row items-center gap-2">
              {/* how its last test went: a dot, its words in the result under the row */}
              <If when={r()}>
                {(x) => <Dot tone={x() === "running" ? "live" : (x() as ConnectivityReport).ok ? "ok" : "fail"} label={x() === "running" ? t("endpoints.testing") : testTitle(x() as ConnectivityReport)} />}
              </If>
              <Heading class="min-w-0 shrink line-clamp-1">{e.name}</Heading>
              <Badge label={vendorName(e)} />
              <If when={endpoint() === e.id}>
                <Badge label={t("endpoints.current")} tone="live" />
              </If>
            </View>
            <Text class={`${TEXT.codeQuiet} line-clamp-1`}>{`${e.url} · ${e.region || "—"} · ${e.credentials}`}</Text>
          </View>
          {/* its test, edit and removal, behind its ⋯ */}
          <More
            testID={`endpoint-more-${e.id}`}
            actions={() => [
              { label: r() ? t("endpoints.testAgain") : t("endpoints.test"), icon: "activity", run: () => void test(e.id), disabled: r() === "running" },
              { label: t("common.edit"), icon: "pencil", run: () => mode.set({ edit: e }) },
              { label: t("endpoints.removeMenu"), icon: "trash", run: () => void remove(e) },
            ]}
          />
        </View>
        <If when={typeof r() === "object" ? (r() as ConnectivityReport) : null}>{(rep) => <TestResult report={rep()} />}</If>
      </View>
    );
  };
  return (
    <Page testID="screen-endpoints">
      <View class={`${FORM} gap-6`}>
        <ConfigNotice />
        {/* what an endpoint is, in a line under the title: a page of one or two cards says what it is for */}
        <PageHeader title={t("endpoints.title")} subtitle={t("endpoints.about")}>
          {/* one primary at a time: while a form is open its Save is the one, and these wait for it */}
          {/* only while there are profiles to import (as the welcome offers them): none, no button */}
          <If when={importable()}>
            <Button variant="outline" label={t("endpoints.import")} onPress={() => mode.set("import")} disabled={mode() !== "list"} tip={mode() !== "list" ? t("endpoints.formOpen") : undefined} testID="import-endpoints" />
          </If>
          <Button variant={mode() === "list" ? "primary" : "outline"} icon="plus" label={t("endpoints.add")} onPress={() => mode.set("add")} disabled={mode() !== "list"} tip={mode() !== "list" ? t("endpoints.formOpen") : undefined} testID="add-endpoint" />
        </PageHeader>
        {/* the form in place, a card of its own: a sheet in the Settings
            window would cover its tabs and lose its icons (nsh-issues) */}
        <If when={form()}>{(f) => <Card testID="endpoint-form-card">{f()}</Card>}</If>
        <If
          when={endpoints().length > 0}
          else={<Empty icon="server" text={t("endpoints.noneYet")} />}
        >
          <Card pad="none">
            <Each of={endpoints()} key={(e) => e.id}>
              {(e, i) => <Row stack first={i() === 0}>{row(e())}</Row>}
            </Each>
          </Card>
        </If>
      </View>
    </Page>
  );
}
