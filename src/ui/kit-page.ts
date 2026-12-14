// The kit page (kit.html): every snippet in kit/, grouped by the @dsCard line it starts with (the same files become
// the Design System page's component previews).
import "./tokens.css";
import "./kit.css";

const snippets = import.meta.glob<string>("./kit/*.html", { query: "?raw", import: "default", eager: true });
const ORDER = ["Foundations", "Actions", "Inputs", "Navigation", "Display", "Containers", "Photos"];

const cards = Object.entries(snippets).map(([path, html]) => ({
  name: path.slice(path.lastIndexOf("/") + 1, -".html".length),
  group: /@dsCard group="([^"]+)"/.exec(html)?.[1] ?? "Other",
  html,
}));
const main = document.getElementById("kit")!;
for (const group of ORDER) {
  const mine = cards.filter((c) => c.group === group);
  if (!mine.length) continue;
  main.insertAdjacentHTML("beforeend", `<h2 class="t-title kit-section">${group}</h2>`);
  for (const c of mine) main.insertAdjacentHTML("beforeend", `<section class="kit-card"><div class="t-strong">${c.name}</div><div>${c.html}</div></section>`);
}
// HTML can't say a checkbox is partly ticked.
main.querySelectorAll<HTMLInputElement>("[data-indeterminate]").forEach((c) => (c.indeterminate = true));

// Theme switch, as the app's layout menu sets it (data-theme and data-accent on <html>).
const root = document.documentElement;
document.querySelector(".kit-theme")!.addEventListener("click", (e) => {
  const b = (e.target as Element).closest<HTMLButtonElement>("button");
  if (!b) return;
  if (b.dataset.theme) {
    root.dataset.theme = b.dataset.theme;
    document.querySelectorAll<HTMLElement>(".kit-theme [data-theme]").forEach((t) => t.setAttribute("aria-pressed", String(t === b)));
  } else {
    const grey = b.getAttribute("aria-pressed") !== "true";
    b.setAttribute("aria-pressed", String(grey));
    if (grey) root.dataset.accent = "grey";
    else delete root.dataset.accent;
  }
});
