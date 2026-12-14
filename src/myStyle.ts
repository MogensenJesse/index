// My Style (style.rs), shared by the My Style panel and the right-click menu: one run at a time, its progress and
// report kept for the panel's log, its summary in the status bar.
import { create } from "zustand";
import { openFiles } from "./actions";
import { api, type FileEntry, type StyleProgress } from "./api";
import { plural } from "./format";
import { fail, useApp } from "./store";

export const useStyle = create(() => ({
  /** Photos learned from; undefined: not asked yet. */
  learned: undefined as number | undefined,
  /** The image model is on this PC; otherwise the first Learn or Apply downloads it. */
  model: true,
  busy: false,
  /** How far the running run is, for the progress bar; null when none runs. */
  progress: null as StyleProgress | null,
  /** What the last run printed. */
  report: "",
}));

/** Asks how many photos My Style learned from: once (the panel and right-click menu), or `again` after a run. */
export function loadLearned(again = false) {
  if (!again && useStyle.getState().learned !== undefined) return;
  api.styleInfo().then(
    (info) => useStyle.setState(info),
    (e) => useStyle.setState({ learned: 0, report: String(e) }),
  );
}

/** The photos My Style works on: DNGs and raw files. */
export const styleable = (f: FileEntry) => f.raw || !!f.dng;

// While a run works it reports its stage (downloading the model, how far along); the panel's progress bar and the
// status bar show it.
api.onStyleProgress((step) => {
  if (!useStyle.getState().busy) return;
  useStyle.setState({ progress: step });
  useApp.getState().notify(step.text);
});

async function run(cmd: "learn" | "apply" | "clean" | "reset", paths: string[], doing: string) {
  const s = useApp.getState();
  useStyle.setState({ busy: true, report: doing, progress: { text: doing, done: 0, total: 0 } });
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
    fail(e);
  }
  useStyle.setState({ busy: false, progress: null });
  loadLearned(true);
  s.refresh();
}

/** Opens the photos that My Style marked for an AI mask update in Camera Raw. */
async function openAiMasks(raws: string[]) {
  const s = useApp.getState();
  try {
    const found = await api.aiMaskPhotos(raws);
    const text = found.length
      ? `Opened ${plural(found.length, "photo")} in Camera Raw: select them all in the filmstrip, right-click, Update AI Settings (or click Update on each mask), then Done.`
      : `None of these ${plural(raws.length, "photo")} have AI masks to update.`;
    if (!found.length || (await openFiles(found))) (s.notify(text), useStyle.setState({ report: text }));
  } catch (e) {
    fail(e);
  }
}

/** What the panel and the menu can do, with the same wording and status messages in both. */
export const style = {
  apply: (raws: string[]) => run("apply", raws, `Applying your style to ${plural(raws.length, "photo")}…`),
  learn: (raws: string[]) => run("learn", raws, `Learning from ${plural(raws.length, "photo")}…`),
  learnFolders: (folders: string[]) => run("learn", folders, "Learning from the edited photos in the folder…"),
  clean: (raws: string[]) => run("clean", raws, "Removing style keywords…"),
  reset: () => run("reset", [], "Forgetting what was learned…"),
  openAiMasks,
};

export const TIP = {
  apply: "Edits unedited photos the way you would: your look, with exposure, white balance and tone set per photo",
  unlearned: "Learn from edited photos first",
  learnFolder: "Remembers every edited photo in the folder and its subfolders",
  clean: "Removes the keywords My Style adds to mark its work",
};
