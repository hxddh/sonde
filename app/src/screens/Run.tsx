// A new run: the command bar Runs shows when no run is chosen, and what a
// run started from it needs — the program's own terminal (its output as it
// prints, keys back to it) and, for a program that sent sonde nothing, how
// each common SDK is pointed at it. Type a command and press Return: sonde
// starts it, its requests signed for the endpoint in the toolbar, and its
// run opens as the newest in the list.

import { cleanup, computed, effect, resource, Text, View, type ViewRef } from "nsh";
import { Terminal, type TerminalRef } from "nsh/base";
import { t } from "../i18n";
import { api } from "../native";
import { busy, command, cwd, input, lastRun, onOutput, output, resize, running, start, startedAt } from "../run";
import { endpoint, endpoints, report } from "../store";
import type { NoRequestsText, Phrase, RunView, SuggestedCommand } from "../types";
import { say } from "../phrases";
import { Icon } from "../ui/icon";
import { Button, Card, CARD, Empty, Field, IconButton, KeyValue, popupMenu, SURFACE, TEXT, Tip, Title } from "../ui/kit";
import { Elsewhere, scrubCommand } from "../ui/runview";
import { RecordPanel, recordOpen } from "../ui/runparts";

/** The last part of a folder's path: what its prompt says. */
const folderName = (dir: string) => dir.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || dir;

/** The command: the one field that matters, its Run at its end; where it runs behind its `⋯`, said at the field's
 * start (as a shell's prompt does) once it is not the usual. What the program may do is its project's (sonde.toml's
 * `[record] policy`). */
function CommandBar() {
  let more: ViewRef | undefined;
  // a press says why it cannot run (another program running, no command, no endpoint), never a control that does nothing
  const run = () => {
    if (running()) return busy();
    if (!command().trim()) return report({ kind: "config", message: t("run.needCommand") });
    const id = endpoint();
    if (!id) return report({ kind: "config", message: t("run.chooseEndpoint") });
    start(command(), id);
  };
  const options = () =>
    void popupMenu(
      [
        { label: t("run.cwdPick"), icon: "folder", run: () => void api.runs.pickFolder().then((f) => f && cwd.set(f), report) },
        { label: t("run.cwdHome"), checked: !cwd(), onSelect: () => cwd.set("") },
        ...(cwd() ? [{ label: cwd(), checked: true, onSelect: () => {} }] : []),
      ],
      more,
    );
  return (
    <View class="gap-2">
      <View class="flex-row items-center gap-2">
        <Field
          bare
          mono
          rest
          class="min-w-0 flex-1"
          testID="run-command"
          label={t("run.command")}
          value={command()}
          placeholder={t("run.placeholder")}
          onChange={(v) => command.set(v)}
          onSubmit={run}
          leading={
            <View class="flex-row items-center gap-1" tooltip={cwd() ? <Tip text={cwd()} /> : undefined}>
              <Text class={`font-mono ${TEXT.bodyQuiet}`}>{cwd() ? `${folderName(cwd())} $` : "$"}</Text>
            </View>
          }
          trailing={<IconButton inField ref={(r) => (more = r)} icon="ellipsis" label={t("run.options")} testID="run-options" onPress={options} />}
        />
        {/* the one primary of the place (the Record… form's Start recording, while that is open) */}
        <Button variant={recordOpen() ? "outline" : "primary"} icon="play" label={t("run.start")} shortcut="enter" onPress={run} testID="run-start" />
      </View>
      <If when={!endpoints().some((e) => e.id === endpoint())}>
        <View class="flex-row items-center gap-2">
          <Icon name="server" />
          <Text class={`min-w-0 flex-1 ${TEXT.note} line-clamp-1`}>{t("run.chooseEndpoint")}</Text>
        </View>
      </If>
      <Suggestions />
    </View>
  );
}

/** What the chosen folder likely runs, while the field is empty: a press puts one in it (none found: nothing said). */
function Suggestions() {
  const asked = () => (running() || command().trim() ? null : cwd().trim() || null);
  const found = resource(asked, async (dir): Promise<SuggestedCommand[]> => {
    if (!dir) return [];
    try {
      return await api.runs.suggest(dir);
    } catch {
      return [];
    }
  });
  return (
    <If when={asked() && (found() ?? []).length > 0 ? found() : null}>
      {(list) => (
        <View testID="run-suggestions" class="flex-row flex-wrap items-center gap-2">
          <Text class={TEXT.meta}>{t("run.suggested")}</Text>
          <Each of={list()} key={(c) => c.command}>
            {(c, i) => <Button small variant="outline" icon="square-terminal" label={c().command} tip={t("run.suggestedFrom", { file: c().from })} onPress={() => command.set(c().command)} testID={`run-suggest-${i()}`} />}
          </Each>
        </View>
      )}
    </If>
  );
}

/** The running program's own terminal: what it printed so far, then each piece as it comes; keys go back to it. */
export function ProgramTerminal() {
  let term: TerminalRef | undefined;
  const off = onOutput((d) => term?.write(d));
  cleanup(off);
  // a run starts on a clean terminal: the one before is its run's now
  let shownRun = startedAt();
  effect(() => {
    const at = startedAt();
    if (at !== shownRun) term?.reset();
    shownRun = at;
  });
  return (
    <Terminal
      ref={(r) => {
        term = r;
        // what was printed before this terminal was on screen
        const before = output();
        if (before) r.write(before);
      }}
      onData={({ data }) => input(data)}
      onResize={({ cols, rows }) => resize(cols, rows)}
      accessibilityLabel={scrubCommand(running()?.command ?? lastRun()?.command ?? "") || t("run.program")}
      cursorClass="bg-foreground/50"
      class={`flex-1 ${CARD} p-2`}
      testID="run-terminal"
    />
  );
}

/** A run that sent sonde nothing: how each client is pointed at it, the lines `sonde run` says (Rust's, its own
 * client's first), whichever way the run was opened; the program that ran here last, not found or stopped first,
 * says that instead. */
export function NoRequests(props: { command: string; /** the store it ran against: the demo's says less */ endpoint: string; /** where its requests went, when that is known */ elsewhere?: RunView["elsewhere"]; /** how the program ran here, when it is the last that did */ last?: { killed: boolean; exit: number | null } | null }) {
  // (where they went, when it was seen: that is what to change, not every way there is)
  const text = computed((): NoRequestsText => (props.elsewhere?.length ? { head: { key: props.elsewhere.some((g) => g.host) ? "noRequests.elsewhere" : "noRequests.head", args: {} }, ways: [] } : api.runs.noRequests(props.command, props.endpoint)));
  const one = (p: Phrase) => say([p], "");
  // it failed before its first request (a module missing, a bad argument, the wrong folder): its exit and its last
  // words first (38.0 said only how an SDK is pointed at sonde, and the output was gone), the ways still under them:
  // a program that failed for want of the store's address or keys is one of those
  const failed = () => (props.last && !props.last.killed && props.last.exit !== null && props.last.exit !== 0 && props.last.exit !== 127 ? props.last.exit : null);
  return (
    <If when={!props.last || (!props.last.killed && props.last.exit !== 127)} else={<Empty icon="activity" text={props.last?.killed ? t("run.stoppedEmpty") : t("run.notFound")} />}>
      <View testID="run-no-requests" class="flex-1 items-center justify-center gap-3 p-6">
        <If when={failed()} else={<Title center>{one(text().head)}</Title>}>{(code) => <ExitedEarly code={code()} />}</If>
        <Elsewhere of={props.elsewhere} none />
        <If when={text().intro}>{(intro) => <Text class={`${SURFACE.note} text-center ${TEXT.bodyQuiet}`}>{one(intro())}</Text>}</If>
        <If when={text().ways.length > 0}>
          <Card class={SURFACE.noteCard}>
            <KeyValue mono rows={text().ways.map((w) => [one(w.client), one(w.how)] as [string, string])} />
          </Card>
        </If>
        <If when={text().more}>{(more) => <Text class={`${SURFACE.note} text-center ${TEXT.note}`}>{one(more())}</Text>}</If>
        <If when={text().keys}>{(keys) => <Text class={`${SURFACE.note} text-center ${TEXT.note}`}>{one(keys())}</Text>}</If>
      </View>
    </If>
  );
}

/** How many of the program's last lines a run that failed before its first request shows. */
const LAST_LINES = 12;

/** The last lines the program printed, as text: its terminal's escapes (colours, the cursor) left out. */
export function lastLines(printed: string, n = LAST_LINES): string {
  const plain = printed
    .replace(/\u001b\][^\u0007\u001b]*(\u0007|\u001b\\)|\u001b\[[0-9;?]*[ -/]*[@-~]|\u001b[@-_]/g, "")
    .replace(/\r\n?/g, "\n");
  return plain.split("\n").filter((l) => l.trim()).slice(-n).join("\n");
}

/** A program that exited with an error before its first request: the code, and what it printed last (in place of
 * "Nothing reached sonde"). */
function ExitedEarly(props: { code: number }) {
  const lines = lastLines(output());
  return (
    <View testID="run-exited" class="items-center gap-3">
      <Title center>{t("run.exitNote", { code: `${props.code}` })}</Title>
      <Text class={`${SURFACE.note} text-center ${TEXT.bodyQuiet}`}>{t("run.exitedEarly")}</Text>
      <If when={lines}>
        <Card class={SURFACE.noteCard}>
          <View selectable>
            <Text testID="run-exited-output" class={TEXT.code}>{lines}</Text>
          </View>
        </Card>
      </If>
    </View>
  );
}

/** Runs with no run chosen: the command bar, and under it recording without a program — or, after a run that sent
 * nothing and was not kept, why. */
export function NewRun() {
  // the last run sent nothing: it was not kept, and what to point at sonde is said here
  const empty = () => !running() && !!lastRun()?.removed && !lastRun()?.deleted;
  return (
    <View class="flex-1" testID="run-new">
      <View class="shrink-0 px-4 pt-4">
        <CommandBar />
      </View>
      <If when={empty()} else={<View class="p-4"><RecordPanel /></View>}>
        <NoRequests command={lastRun()?.command ?? ""} endpoint={lastRun()?.endpoint ?? ""} last={lastRun()} />
      </If>
    </View>
  );
}
