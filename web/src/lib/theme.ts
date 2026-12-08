export type Theme = "light" | "dark";
export type ThemeMode = "system" | Theme;

const THEME_KEY = "ferrite.theme";

export function initialThemeMode(): ThemeMode {
  let stored: string | null = null;
  try {
    stored = localStorage.getItem(THEME_KEY);
  } catch {
    /* storage unavailable */
  }
  if (stored === "system" || stored === "light" || stored === "dark") return stored;
  return "system";
}

export function resolveTheme(mode: ThemeMode): Theme {
  if (mode === "system") {
    return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
  }
  return mode;
}

export function applyDocumentTheme(mode: ThemeMode, persist: boolean): Theme {
  const theme = resolveTheme(mode);
  document.documentElement.classList.toggle("dark", theme === "dark");
  document
    .querySelector<HTMLMetaElement>('meta[name="theme-color"]')
    ?.setAttribute("content", theme === "dark" ? "#101514" : "#f1f3ef");
  if (persist) {
    try {
      localStorage.setItem(THEME_KEY, mode);
    } catch {
      /* storage unavailable */
    }
  }
  return theme;
}
