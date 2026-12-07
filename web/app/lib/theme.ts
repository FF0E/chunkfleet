import { useEffect, useSyncExternalStore } from "react";

// The theme follows the system's light or dark setting, also when it changes,
// unless the admin picks Light or Dark, which this browser remembers. It is
// shadcn's dark class on <html>, with color-scheme for the browser's own
// controls and scrollbars, and theme-color for a phone's browser bar, in the
// page's background colour.

export type Theme = "system" | "light" | "dark";

const key = "chunkfleet-theme";
const systemDark = "(prefers-color-scheme: dark)";

// themeScript sets the theme before the first paint, from index.html, by the
// same rule as applyTheme. It is a plain string, so the build that writes
// index.html and the app's own build hold the same text.
export const themeScript = `try{var t=localStorage.getItem("${key}")}catch(e){}var d=t==="dark"||(t!=="light"&&matchMedia("${systemDark}").matches);document.documentElement.classList.toggle("dark",d);document.documentElement.style.colorScheme=d?"dark":"light";document.querySelector('meta[name="theme-color"]').content=d?"#0a0a0a":"#ffffff"`;

function stored(): Theme {
  try {
    const theme = localStorage.getItem(key);
    return theme === "light" || theme === "dark" ? theme : "system";
  } catch {
    return "system"; // site data is blocked
  }
}

const listeners = new Set<() => void>();

function applyTheme() {
  const theme = stored();
  const dark = theme === "dark" || (theme === "system" && matchMedia(systemDark).matches);
  document.documentElement.classList.toggle("dark", dark);
  document.documentElement.style.colorScheme = dark ? "dark" : "light";
  document.querySelector<HTMLMetaElement>('meta[name="theme-color"]')!.content = dark ? "#0a0a0a" : "#ffffff";
  for (const listener of listeners) listener();
}

export function setTheme(theme: Theme) {
  try {
    if (theme === "system") localStorage.removeItem(key);
    else localStorage.setItem(key, theme);
  } catch {
    // Not remembered, but shown all the same.
  }
  applyTheme();
}

export function useTheme() {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    stored,
    (): Theme => "system",
  );
}

// useFollowTheme follows changes of the system setting, and of the choice in
// other tabs. The root component runs it once.
export function useFollowTheme() {
  useEffect(() => {
    const system = matchMedia(systemDark);
    system.addEventListener("change", applyTheme);
    window.addEventListener("storage", applyTheme);
    return () => {
      system.removeEventListener("change", applyTheme);
      window.removeEventListener("storage", applyTheme);
    };
  }, []);
}
