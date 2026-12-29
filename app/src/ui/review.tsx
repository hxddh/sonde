// What an agent said of the run (`sonde review`), each claim beside what the recording says of it, and what became of an
// earlier run's claims. (Asking one: askagent.tsx, the app's alone; this is the shared page's too.)

import { type Signal, signal, Text, View } from "nsh";
import { t } from "../i18n";
import { bytes, count, duration } from "../format";
import { say } from "../phrases";
import type { Review } from "../types";
import { Badge, Button, Card, Heading, ICON, Modal, ModalBody, PanelHeader, TEXT, TONE } from "./kit";
import { Icon } from "./icon";
import { EvidencePicture, evidenceLegend, Legend } from "./plots";
import type { Evidence } from "../types";

type Claim = Review["claims"][number];
type Followed = NonNullable<Review["since"]>["claims"][number];
const STANDS = { proven: "fail", evidence: "warn", unproven: "quiet" } as const;
const NOW = { gone: "ok", still: "fail", unknown: "quiet" } as const;

const by = (r: Review) => r.by ?? t("review.agent");
const claimsSaid = (r: Review) => (r.claims.length ? t("review.line", { by: by(r), proven: r.proven, evidence: r.evidence, unproven: r.unproven }) : t("review.nothing", { by: by(r) }));
const sinceSaid = (r: Review) => (r.since ? t("review.since", { gone: r.since.gone, still: r.since.still, unknown: r.since.unknown }) : "");
/** (a run held to the recording alone was asked about by nobody: only what became of the earlier claims) */
export const reviewSaid = (r: Review) => (r.since ? (r.claims.length || r.by ? `${claimsSaid(r)} · ${sinceSaid(r)}` : sinceSaid(r)) : claimsSaid(r));

/** The dialog's title: its claims alone, where there are any (both would not fit; what is gone heads its own part). */
const headSaid = (r: Review) => (r.since && !r.claims.length && !r.by ? sinceSaid(r) : claimsSaid(r));

/** Under the findings: how the agent's claims stand, and a press to them. `open`: opened from beside it too. */
export function ReviewLine(props: { review: Review | null | undefined; open?: Signal<boolean> }) {
  const own = signal(false);
  const open = () => props.open ?? own;
  return (
    <If when={props.review}>
      {(r) => (
        <View class="flex-row">
          <Button small variant="ghost" icon="list-checks" label={reviewSaid(r())} disabled={!r().claims.length && !r().since?.claims.length} onPress={() => open().set(true)} testID="review-line" />
          <Modal open={open()()} onClose={() => open().set(false)} size="wide" testID="review">
            <PanelHeader title={headSaid(r())} icon="list-checks" onClose={() => open().set(false)} />
            <ModalBody>
              <ReviewClaims review={r()} />
            </ModalBody>
          </Modal>
        </View>
      )}
    </If>
  );
}

function ReviewClaims(props: { review: Review }) {
  const since = () => props.review.since;
  return (
    <View class="gap-3">
      <If when={since()}>
        {(s) => (
          <>
            <Heading>{t("review.sinceRun", { run: s().run })}</Heading>
            <If when={headSaid(props.review) !== sinceSaid(props.review)}>
              <Text class={TEXT.body}>{sinceSaid(props.review)}</Text>
            </If>
            <If when={s().measured}>
              {(m) => (
                <Text class={TEXT.body} testID="review-measured">
                  {t("review.measured", { requestsWas: count(m().before.requests), requests: count(m().now.requests), bytesWas: bytes(m().before.bytes), bytes: bytes(m().now.bytes), timeWas: duration(m().before.ms), time: duration(m().now.ms) })}
                </Text>
              )}
            </If>
            <Text class={TEXT.note}>{t("review.sinceHint")}</Text>
            <Each of={s().claims}>{(c, i) => <FollowedCard claim={c()} testID={`followed-${i()}`} />}</Each>
            <If when={props.review.claims.length}>
              <Heading>{t("review.new")}</Heading>
            </If>
          </>
        )}
      </If>
      <If when={props.review.claims.length}>
        <Text class={TEXT.note}>{t("review.hint")}</Text>
      </If>
      <Each of={props.review.claims}>{(c, i) => <ClaimCard claim={c()} testID={`claim-${i()}`} />}</Each>
    </View>
  );
}

function Facts(props: { facts: Claim["facts"] }) {
  return (
    <Each of={props.facts}>
      {(f) => (
        <View class="flex-row items-start gap-2">
          <Icon name={f().holds ? "check" : f().untold ? "minus" : "x"} size={ICON.small} tint={TONE[f().holds ? "ok" : f().untold ? "quiet" : "fail"].icon} />
          <Text class={`min-w-0 flex-1 ${TEXT.note}`}>{say([f().text], "")}</Text>
        </View>
      )}
    </Each>
  );
}

/** A claim's requests, drawn as a finding's are, and what each colour is. */
function Pictured(props: { evidence: Evidence }) {
  return (
    <View class="gap-1">
      <EvidencePicture evidence={props.evidence} />
      <Legend items={evidenceLegend(props.evidence)} />
    </View>
  );
}

function ClaimCard(props: { claim: Claim; testID: string }) {
  const c = () => props.claim;
  return (
    <Card pad="tile" testID={props.testID} class="gap-2">
      <View class="flex-row items-start gap-2">
        <Badge label={t(`review.${c().standing}`)} tone={STANDS[c().standing]} />
        <Text class={`min-w-0 flex-1 ${TEXT.body}`}>{c().title}</Text>
      </View>
      <If when={c().why}>{(w) => <Text class={TEXT.small}>{w()}</Text>}</If>
      <If when={c().change}>{(w) => <Text class={TEXT.small}>{t("review.change", { text: w() })}</Text>}</If>
      <If when={c().picture}>{(e) => <Pictured evidence={e()} />}</If>
      <Facts facts={c().facts} />
      <If when={c().because?.length}>
        <Text class={TEXT.note}>{c().because!.map((b) => say([b], "")).join("; ")}</Text>
      </If>
      <If when={c().standing === "evidence" && !c().shown}>
        <Text class={TEXT.note}>{t("review.itsWord")}</Text>
      </If>
      <If when={c().places.length}>
        <Text class={TEXT.codeQuiet}>{c().places.join(", ")}</Text>
      </If>
    </Card>
  );
}

/** A claim of the earlier run: gone, still there or not known, and its requests then and now, one over the other. */
function FollowedCard(props: { claim: Followed; testID: string }) {
  const c = () => props.claim;
  return (
    <Card pad="tile" testID={props.testID} class="gap-2">
      <View class="flex-row items-start gap-2">
        <Badge label={t(`review.now.${c().now}`)} tone={NOW[c().now]} />
        <Text class={`min-w-0 flex-1 ${TEXT.body}`}>{c().title}</Text>
      </View>
      <If when={c().because?.length}>
        <Text class={TEXT.small}>{c().because!.map((b) => say([b], "")).join("; ")}</Text>
      </If>
      <If when={c().why}>{(w) => <Text class={TEXT.small}>{c().by === "agent" ? t("review.agentSays", { text: w() }) : w()}</Text>}</If>
      <If when={c().before}>
        {(e) => (
          <View class="gap-1" testID="picture-before">
            <Text class={TEXT.note}>{t("review.then")}</Text>
            <Pictured evidence={e()} />
          </View>
        )}
      </If>
      <If when={c().after}>
        {(e) => (
          <View class="gap-1" testID="picture-after">
            <Text class={TEXT.note}>{t("review.thisRun")}</Text>
            <Pictured evidence={e()} />
          </View>
        )}
      </If>
      <Facts facts={c().facts ?? []} />
      <If when={c().places.length}>
        <Text class={TEXT.codeQuiet}>{c().places.join(", ")}</Text>
      </If>
    </Card>
  );
}
