import type { ThemePreference } from "./bindings";

const media = window.matchMedia("(prefers-color-scheme: dark)");
let current: ThemePreference = "system";

function resolve(preference: ThemePreference): "light" | "dark" {
  if (preference === "system") return media.matches ? "dark" : "light";
  return preference;
}

function apply() {
  document.documentElement.dataset.theme = resolve(current);
}

media.addEventListener("change", () => {
  if (current === "system") apply();
});

/** Applies a preference to the web content. The native frame follows through `set_settings`. */
export function applyTheme(preference: ThemePreference) {
  current = preference;
  apply();
}
