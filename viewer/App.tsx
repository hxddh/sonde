// The page `sonde share` writes: one HTML file holding this viewer and the run, which it is given as its
// parameters (`host.params`): nothing is fetched, so it opens from a disk as from a server.

import { Clipboard, host, mount } from "nsh";
import { Empty, setCopier } from "../app/src/ui/kit";
import { t } from "../app/src/i18n";
import { toast, Toaster } from "../app/src/ui/toast";
import { type SharedRun, RunViewer } from "./RunViewer";

// a copy is said, as the app says it: copied, or that the page could not (a browser may refuse a page's copy)
setCopier((text) =>
  void Clipboard.writeText(text).then(
    () => toast({ title: t("common.copied"), kind: "success" }),
    () => toast({ title: t("common.copyFailed"), kind: "error" }),
  ),
);

function App() {
  const data = host.params as unknown as SharedRun | undefined;
  return (
    <>
      <If when={data?.format === "sonde-share" ? data : null} else={<Empty icon="circle-exclamation-point" text={t("viewer.noRun")} />}>
        {(d) => <RunViewer data={d()} />}
      </If>
      <Toaster />
    </>
  );
}

mount(App);
