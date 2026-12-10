// Apply My Style (Documents\Tools\ApplyMyStyle), shared by the My Style panel and the right-click menu: one run at a
// time, its report kept for the panel's log, its summary in the status bar.
import { create } from "zustand";
import { openFiles } from "./actions";
import { api } from "./api";
import { plural } from "./format";
import { useApp } from "./store";

export const useStyle = create(() => ({
  /** Photos learned from; null: the tool isn't installed; undefined: not asked yet. */
  learned: undefined as number | null | undefined,
  busy: false,
  /** What the last run printed. */
  report: "",
}));

export function loadLearned() {
  api.styleInfo().then(
    (learned) => useStyle.setState({ learned }),
    () => useStyle.setState({ learned: null }),
  );
}

async function run(cmd: "learn" | "apply" | "clean" | "reset", paths: string[], doing: string) {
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
async function openAiMasks(raws: string[]) {
  const s = useApp.getState();
  try {
    const found = await api.aiMaskPhotos(raws);
    const text = found.length
      ? `Opened ${plural(found.length, "photo")} in Camera Raw: click Update on each AI mask, then Done.`
      : `None of these ${plural(raws.length, "photo")} have AI masks to update.`;
    if (!found.length || (await openFiles(found))) (s.notify(text), useStyle.setState({ report: text }));
  } catch (e) {
    s.notify(String(e), true);
  }
}

/** What the panel and the menu can do, with the same wording and status messages in both. */
export const style = {
  apply: (raws: string[]) => run("apply", raws, `Applying your style to ${plural(raws.length, "photo")}…`),
  learn: (raws: string[]) => run("learn", raws, `Learning from ${plural(raws.length, "photo")}…`),
  learnFolders: (folders: string[]) => run("learn", folders, "Learning from the edited raw files in the folder…"),
  clean: (raws: string[]) => run("clean", raws, "Removing style keywords…"),
  reset: () => run("reset", [], "Forgetting what was learned…"),
  openAiMasks,
};

export const TIP = {
  apply: "Writes the predicted settings into unedited raw files' sidecars",
  unlearned: "Learn from edited photos first",
  learnFolder: "Remembers every edited raw file in the folder and its subfolders",
  clean: "Removes the keywords Apply My Style adds to mark its work",
};
