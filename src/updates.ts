// Updates: Index looks for a newer release on GitHub shortly after it starts (not a dev build) and when asked (the ⋯
// menu). Installing is the user's call: the update dialog shows what changed in every version since this one, then
// runs the installer, which closes Index and starts the new version.
import { getVersion } from "@tauri-apps/api/app";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { create } from "zustand";
import { api } from "./api";
import { useApp } from "./store";

const RELEASES_API = "https://api.github.com/repos/MogensenJesse/index/releases?per_page=30";

/** One version's notes: its CHANGELOG.md section, as the GitHub release has it. */
export type Release = { version: string; body: string };
type GithubRelease = { tag_name: string; body: string | null; draft: boolean; prerelease: boolean };

export const useUpdates = create(() => ({
  /** This copy's version. */
  version: "",
  /** The newer release, once found. */
  update: null as Update | null,
  /** What changed in each version since this one, newest first. */
  notes: [] as Release[],
  checking: false,
  /** How far the download is (0 to 1) while installing; null otherwise. */
  progress: null as number | null,
  error: "",
}));

getVersion().then((version) => useUpdates.setState({ version }), () => {});

/** Below, at or above zero as version `a` is older than, the same as or newer than `b` ("1.2.0" or "v1.2.0"). */
export function compareVersions(a: string, b: string) {
  const parts = (v: string) => v.replace(/^v/i, "").split(".").map((n) => parseInt(n, 10) || 0);
  const [x, y] = [parts(a), parts(b)];
  for (let i = 0; i < Math.max(x.length, y.length); i++) {
    const d = (x[i] ?? 0) - (y[i] ?? 0);
    if (d) return Math.sign(d);
  }
  return 0;
}

/** The published releases after `current` up to and including `latest`, newest first. */
export function releasesBetween(releases: GithubRelease[], current: string, latest: string): Release[] {
  return releases
    .filter((r) => !r.draft && !r.prerelease && compareVersions(r.tag_name, current) > 0 && compareVersions(r.tag_name, latest) <= 0)
    .sort((a, b) => compareVersions(b.tag_name, a.tag_name))
    .map((r) => ({ version: r.tag_name.replace(/^v/i, ""), body: r.body ?? "" }));
}

/** Notes for every version since this one, so a copy several versions behind shows them all; offline or past
 * GitHub's hourly limit, the update's own. */
async function notesFor(update: Update): Promise<Release[]> {
  const own = [{ version: update.version, body: update.body ?? "" }];
  try {
    const res = await fetch(RELEASES_API, { headers: { Accept: "application/vnd.github+json" } });
    const found = res.ok ? releasesBetween(await res.json(), update.currentVersion, update.version) : [];
    return found.length ? found : own;
  } catch {
    return own;
  }
}

/** Looks for a newer release and opens the update dialog when there is one; `quiet` (the check at start) only lights
 * the toolbar's Update button, and says nothing when there's none or the check fails (offline). */
export async function checkForUpdate(quiet: boolean) {
  if (useUpdates.getState().checking) return;
  useUpdates.setState({ checking: true });
  const { notify, setDialog } = useApp.getState();
  try {
    const update = await check();
    if (update) {
      useUpdates.setState({ update, notes: await notesFor(update) });
      if (!quiet) setDialog("update");
    } else if (!quiet) notify(`Index ${useUpdates.getState().version} is the newest version.`);
  } catch (e) {
    if (!quiet) notify(`Couldn't look for updates: ${e}`, true);
  } finally {
    useUpdates.setState({ checking: false });
  }
}

/** Downloads the update and runs its installer, which closes Index and starts the new version. */
export async function installUpdate() {
  const { update } = useUpdates.getState();
  if (!update) return;
  // The installer closes Index without asking.
  const running = await api.runningJobs().catch(() => []);
  if (running.length) return useUpdates.setState({ error: `Index is still ${running.join(" and ")}. Install when that's done.` });
  useUpdates.setState({ progress: 0, error: "" });
  let [total, done] = [0, 0];
  try {
    await update.downloadAndInstall((e) => {
      if (e.event === "Started") total = e.data.contentLength ?? 0;
      else if (e.event === "Progress") {
        done += e.data.chunkLength;
        if (total) useUpdates.setState({ progress: Math.min(1, done / total) });
      } else useUpdates.setState({ progress: 1 });
    });
  } catch (e) {
    useUpdates.setState({ progress: null, error: `The update didn't install: ${e}` });
  }
}
