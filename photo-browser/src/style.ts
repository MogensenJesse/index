// Apply My Style (Documents\Tools\ApplyMyStyle), shared by the My Style panel and the right-click menu: one run at a
// time, its report kept for the panel's log, its summary in the status bar.
import { create } from "zustand";
import { api } from "./api";
import { openFiles, useApp } from "./store";

export const useStyle = create(() => ({
  /** Photos learned from; null: the tool isn't installed; undefined: not asked yet. */
  learned: undefined as number | null | undefined,
  busy: false,
  /** What the last run printed. */
  report: "",
}));

export const photos = (k: number) => `${k} photo${k === 1 ? "" : "s"}`;

export function loadLearned() {
  api.styleInfo().then(
    (learned) => useStyle.setState({ learned }),
    () => useStyle.setState({ learned: null }),
  );
}

export async function runStyle(cmd: "learn" | "apply" | "clean" | "reset", paths: string[], doing: string) {
  const s = useApp.getState();
  useStyle.setState({ busy: true, report: doing });
  s.notify(doing);
  try {
    const report = await api.runStyle(cmd, paths);
    useStyle.setState({ report });
    const lines = report.split("\n").map((l) => l.trim()).filter((l) => l && !l.startsWith("skip "));
    const summary = lines.find((l) => /^(Applied|Learned|Removed|Forgot)/.test(l)) ?? lines.pop() ?? "Done";
    const ai = lines.find((l) => l.includes("AI masks to update"))?.split(":")[0];
    s.notify(ai ? `${summary} ${ai}: use Open AI-mask updates in Camera Raw.` : summary);
  } catch (e) {
    useStyle.setState({ report: String(e) });
    s.notify(String(e), true);
  }
  useStyle.setState({ busy: false });
  loadLearned();
  s.refresh();
}

/** Opens the raw files that Apply My Style marked for an AI mask update in Camera Raw. */
export async function openAiMasks(raws: string[]) {
  const s = useApp.getState();
  try {
    const found = await api.aiMaskPhotos(raws);
    const text = found.length
      ? `Opened ${photos(found.length)} in Camera Raw: click Update on each AI mask, then Done.`
      : `None of these ${photos(raws.length)} have AI masks to update.`;
    if (!found.length || (await openFiles(found))) (s.notify(text), useStyle.setState({ report: text }));
  } catch (e) {
    s.notify(String(e), true);
  }
}
