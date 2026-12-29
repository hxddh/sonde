// Asking an agent of a run (`sonde review`): who, what it is given (to be read before it goes), the wait for its answer.

import { announce, cleanup, resource, Scroll, signal, Text, untracked, View } from "nsh";
import { bytes, count } from "../format";
import { lang, t } from "../i18n";
import { api, asError } from "../native";
import { report } from "../store";
import type { ReviewPlan } from "../types";
import { Actions, Button, Card, Check, Choice, Disclosure, Field, Loading, Modal, ModalBody, Muted, Notice, SIZES, TEXT, Title } from "./kit";
import { reviewSaid } from "./review";

/** How many reviews have been kept since the app started: a run's view is read again (its claims come with it). */
export const reviewsKept = signal(0);
/** The command an agent was last asked with, until the app ends. */
const lastCommand = signal<string | null>(null);

/** Under the findings: asking an agent, or asking again. */
export function AskAgent(props: { path: string; again: boolean; /** a review was kept with the run */ onKept: () => void }) {
  const open = signal(false);
  return (
    <View>
      <Button small variant="ghost" icon="sparkles" label={t(props.again ? "review.askAgain" : "review.ask")} onPress={() => open.set(true)} testID="review-ask" />
      <If when={open()}>
        <ReviewDialog path={props.path} onClose={() => open.set(false)} onKept={() => (open.set(false), props.onKept())} />
      </If>
    </View>
  );
}

const OTHER = "";

/** What a case holds, in a line. */
function caseSaid(a: ReviewPlan["about"]): string {
  const asked = a.shown === a.requests ? t("review.case.requests", { n: a.requests }) : t("review.case.some", { n: count(a.shown), of: count(a.requests) });
  if (a.redacted) return [bytes(a.bytes), asked, t("review.case.tokens")].join(" · ");
  const code = a.code.length ? (a.code.length <= 3 ? t("review.case.code", { files: a.code.join(", ") }) : t("review.case.files", { n: a.code.length })) : t("review.case.noCode");
  return [bytes(a.bytes), asked, code, a.output ? t("review.case.output", { n: a.output }) : t("review.case.noOutput"), ...(a.masked ? [t("review.case.masked", { n: a.masked })] : [])].join(" · ");
}

/** "Ask an agent…": who, what it is given (to be read before it goes), then the wait for its answer. */
function ReviewDialog(props: { path: string; onClose: () => void; /** a review was kept with the run */ onKept: () => void }) {
  const redact = signal(false);
  // where its code is, when the run does not say (a Go program names no line, a run may be from elsewhere)
  const folder = signal<string | null>(null);
  const plan = resource(() => ({ path: props.path, redact: redact(), folder: folder(), lang: lang() }), (x) => api.runs.reviewPlan(x.path, x.redact, x.folder, x.lang));
  const pickFolder = () => void api.runs.pickFolder().then((f) => !gone && f && folder.set(f), report);
  // which agent: one found here, or a command typed
  const chosen = signal<string | null>(null);
  const typed = signal(untracked(lastCommand) ?? "");
  const found = () => plan()?.agents ?? [];
  const pick = () => chosen() ?? (lastCommand() ? (found().find((a) => a.command === lastCommand())?.command ?? OTHER) : (found()[0]?.command ?? OTHER));
  const command = () => (pick() === OTHER ? typed().trim() : pick());
  const waiting = signal<string | null>(null);
  const failed = signal<string | null>(null);
  let gone = false;
  cleanup(() => {
    gone = true;
    if (waiting() !== null) api.runs.reviewStop();
    api.runs.reviewForget();
  });
  const ask = async () => {
    const p = plan();
    const with_ = command();
    if (!p || !with_ || waiting() !== null) return;
    lastCommand.set(with_);
    failed.set(null);
    waiting.set(t("review.waiting"));
    try {
      const r = await api.runs.review(p.id, with_, (e) => !gone && waiting.set(e.again === "facts" ? t("review.again.facts", { n: e.n ?? 1 }) : t("review.again.unread")));
      if ("review" in r) {
        reviewsKept.set(reviewsKept() + 1);
        announce(reviewSaid(r.review));
        if (!gone) props.onKept();
      } else if (!gone && r.failed !== "stopped") failed.set(t(`review.failed.${r.failed}`, { text: r.detail }));
    } catch (e) {
      if (!gone) report(e);
    } finally {
      if (!gone) waiting.set(null);
    }
  };
  return (
    <Modal open steady size="wide" onClose={props.onClose} testID="review-dialog" describe={t("review.dialogHint")}>
      <Title>{t("review.dialogTitle")}</Title>
      <ModalBody>
        <Muted>{t("review.dialogHint")}</Muted>
        <If when={plan.error()}>{(e) => <Notice tone="error" text={asError(e()).message} />}</If>
        <If when={!plan() && plan.loading()}>
          <Loading text={t("review.making")} />
        </If>
        <If when={plan()}>
          {(p) => (
            <>
              <If when={found().length}>
                <Choice testID="review-agent" label={t("review.who")} value={pick()} items={[...found().map((a) => ({ value: a.command, title: a.name })), { value: OTHER, title: t("review.other") }]} onChange={(v) => chosen.set(v)} />
              </If>
              <If when={pick() === OTHER}>
                <View class="gap-1">
                  <Field testID="review-command" mono label={t("review.command")} value={typed()} onChange={(v) => typed.set(v)} placeholder="claude -p" />
                  <Text class={TEXT.note}>{t("review.commandHint")}</Text>
                </View>
              </If>
              <Text class={TEXT.body} testID="review-about">
                {caseSaid(p().about)}
              </Text>
              <If when={!p().about.redacted}>
                <If when={p().about.missing.length || !p().about.code.length}>
                  <Notice tone="warn" testID="review-missing" text={p().about.missing.length ? t("review.missing", { files: p().about.missing.join(", ") }) : t("review.noCode")} />
                </If>
                <If when={p().about.left.length}>
                  <Text class={TEXT.note} testID="review-left">
                    {t("review.left", { files: p().about.left.join(", ") })}
                  </Text>
                </If>
                <View class="flex-row items-center gap-2">
                  <Button small icon="folder" label={t(folder() ? "review.otherFolder" : "review.folder")} disabled={waiting() !== null} onPress={pickFolder} testID="review-folder" />
                  <If when={p().folder}>{(f) => <Text class={`min-w-0 flex-1 ${TEXT.codeQuiet}`}>{f()}</Text>}</If>
                </View>
              </If>
              <If when={p().earlier}>{(e) => <Text class={TEXT.note}>{t("review.follows", { n: e().claims, run: e().path.split(/[\\/]/).pop()! })}</Text>}</If>
              <Check testID="review-redact" label={t("review.redact")} checked={redact()} onChange={(on) => redact.set(on)} />
              <Disclosure testID="review-case" title={t("review.case")}>
                <Card pad="none">
                  <Scroll style={{ maxHeight: SIZES.dialogScroll }} contentClass="p-3">
                    <Text class={`select-text ${TEXT.code}`} testID="review-text">
                      {shown(p().case)}
                    </Text>
                  </Scroll>
                </Card>
              </Disclosure>
              <If when={failed()}>{(f) => <Notice tone="error" testID="review-failed" text={f()} />}</If>
              <If when={waiting()}>{(w) => <Loading testID="review-waiting" text={w()} />}</If>
            </>
          )}
        </If>
      </ModalBody>
      <Actions>
        <If when={waiting() !== null} else={<Button variant="ghost" label={t("common.cancel")} onPress={props.onClose} testID="review-close" />}>
          <Button variant="ghost" icon="square" label={t("review.stop")} onPress={() => api.runs.reviewStop()} testID="review-stop" />
        </If>
        <Button variant="primary" icon="sparkles" label={t("review.send")} disabled={!plan() || plan.loading() || !command() || waiting() !== null} onPress={() => void ask()} testID="review-send" />
      </Actions>
    </Modal>
  );
}

/** The most of a case drawn as text: its beginning and its end. */
const DRAWN = 60_000;
const shown = (text: string) => (text.length <= DRAWN ? text : `${text.slice(0, DRAWN / 2)}\n\n${t("review.cut", { n: bytes(text.length - DRAWN) })}\n\n${text.slice(-DRAWN / 2)}`);
