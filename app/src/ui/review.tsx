// What an agent said of the run (`sonde review`), each claim beside what the recording says of it.

import { signal, Text, View } from "nsh";
import { t } from "../i18n";
import { say } from "../phrases";
import type { Review } from "../types";
import { Badge, Button, Card, ICON, Modal, ModalBody, PanelHeader, TEXT, TONE } from "./kit";
import { Icon } from "./icon";
import { EvidencePicture } from "./plots";

type Claim = Review["claims"][number];
const STANDS = { proven: "fail", evidence: "warn", unproven: "quiet" } as const;

const reviewSaid = (r: Review) => (r.claims.length ? t("review.line", { by: r.by ?? t("review.agent"), proven: r.proven, evidence: r.evidence, unproven: r.unproven }) : t("review.nothing", { by: r.by ?? t("review.agent") }));

/** Under the findings: how the agent's claims stand, and a press to them. */
export function ReviewLine(props: { review: Review | null | undefined }) {
  const open = signal(false);
  return (
    <If when={props.review}>
      {(r) => (
        <View class="flex-row">
          <Button small variant="ghost" icon="list-checks" label={reviewSaid(r())} disabled={!r().claims.length} onPress={() => open.set(true)} testID="review-line" />
          <Modal open={open()} onClose={() => open.set(false)} size="wide" testID="review">
            <PanelHeader title={reviewSaid(r())} icon="list-checks" onClose={() => open.set(false)} />
            <ModalBody>
              <View class="gap-3">
                <Text class={TEXT.note}>{t("review.hint")}</Text>
                <Each of={r().claims}>{(c, i) => <ClaimCard claim={c()} testID={`claim-${i()}`} />}</Each>
              </View>
            </ModalBody>
          </Modal>
        </View>
      )}
    </If>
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
      <If when={c().picture}>{(e) => <EvidencePicture evidence={e()} />}</If>
      <Each of={c().facts}>
        {(f) => (
          <View class="flex-row items-start gap-2">
            <Icon name={f().holds ? "check" : f().untold ? "minus" : "x"} size={ICON.small} tint={TONE[f().holds ? "ok" : f().untold ? "quiet" : "fail"].icon} />
            <Text class={`min-w-0 flex-1 ${TEXT.note}`}>{say([f().text], "")}</Text>
          </View>
        )}
      </Each>
      <If when={c().because?.length}>
        <Text class={TEXT.note}>{c().because!.map((b) => say([b], "")).join("; ")}</Text>
      </If>
      <If when={c().places.length}>
        <Text class={TEXT.codeQuiet}>{c().places.join(", ")}</Text>
      </If>
    </Card>
  );
}
