// A finding's setting fix made in the program's own file: the one line, shown as a diff first, written only on a yes
// (nothing of the file copied; the change undone with a press while the line stands, by the number Rust gave the edit);
// then the program run again, its new run saying, finding by finding, what changed since this one. Only an exact edit
// is offered (Rust's `fixedit`): the one line of the folder's settings files that sets the key, its value made the fix's.

import { signal } from "nsh";
import { TextView } from "nsh/base";
import { t } from "../i18n";
import { api } from "../native";
import { report } from "../store";
import type { FixEdit } from "../types";
import { Actions, Button, Modal, Muted, Notice, Title } from "./kit";

/** A one-line edit as a unified diff, numbered as in its file: exactly what is written. */
export function patchOf(e: FixEdit): string {
  const file = e.place.replace(/:\d+$/, "");
  return `--- ${file}\n+++ ${file}\n@@ -${e.line} +${e.line} @@\n-${e.before}\n+${e.after}`;
}

/** The edit asked of a finding's Apply: shown, then made (or not), then undone or the program run again. */
export function FixEditDialog(props: { edit: FixEdit | null; path: string; identity: string; onClose: () => void; onRunAgain: () => void }) {
  const made = signal<FixEdit | null>(null);
  const undone = signal(false);
  const busy = signal(false);
  const place = () => props.edit?.place ?? "";
  const close = () => {
    made.set(null);
    undone.set(false);
    props.onClose();
  };
  const make = async () => {
    const e = props.edit;
    if (!e) return;
    busy.set(true);
    try {
      made.set(await api.runs.fixApply(props.path, props.identity, e));
    } catch (x) {
      report(x);
    } finally {
      busy.set(false);
    }
  };
  const undo = () => {
    const e = made();
    if (e?.id === undefined) return;
    try {
      api.runs.fixUndo(e.id);
      undone.set(true);
    } catch (x) {
      report(x);
    }
  };
  return (
    <Modal open={!!props.edit} onClose={() => !busy() && close()} testID="fix-edit-dialog" describe={t("fixEdit.hint")}>
      <Title>{t("fixEdit.title", { place: place() })}</Title>
      <Muted class="text-body">{t("fixEdit.hint")}</Muted>
      <TextView
        testID="fix-edit-diff"
        markdown={`\`\`\`diff\n${props.edit ? patchOf(props.edit) : ""}\n\`\`\``}
        classes={{ codeBlock: "rounded-(--radius) border-0 bg-muted/60 font-mono text-small", codeBlockCode: "px-3 py-2" }}
      />
      <If when={made()}>
        {() => <Notice testID="fix-edit-made" tone="info" icon={undone() ? "undo-2" : "check"} text={undone() ? t("fixEdit.undone", { place: place() }) : t("fixEdit.made", { place: place() })} />}
      </If>
      <If
        when={made()}
        else={
          <Actions>
            <Button variant="ghost" label={t("common.cancel")} onPress={close} disabled={busy()} testID="fix-edit-cancel" />
            <Button variant="primary" label={t("fixEdit.make")} onPress={() => void make()} loading={busy()} testID="fix-edit-make" />
          </Actions>
        }
      >
        <If
          when={!undone()}
          else={
            <Actions>
              <Button variant="primary" label={t("common.close")} onPress={close} testID="fix-edit-close" />
            </Actions>
          }
        >
          <Actions>
            <Button variant="ghost" icon="undo-2" label={t("fixEdit.undo")} onPress={undo} testID="fix-edit-undo" />
            <Button variant="outline" label={t("common.close")} onPress={close} testID="fix-edit-close" />
            <Button
              variant="primary"
              icon="play"
              label={t("runs.runAgain")}
              onPress={() => {
                close();
                props.onRunAgain();
              }}
              testID="fix-edit-again"
            />
          </Actions>
        </If>
      </If>
    </Modal>
  );
}
