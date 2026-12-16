// Persistent user-saved custom style URLs backed by localStorage.
// Pure helpers accept a StorageLike interface so logic is unit-testable in Node.

export interface SavedStyle {
  /** Normalized absolute http(s) URL of the style document. */
  url: string;
  /** Display name (auto-filled from the loaded style's `name`). */
  name: string;
  /** Whether the user prefers the dark UI chrome for this style. */
  dark: boolean;
}

export interface StorageLike {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

export const SAVED_STYLES_KEY = "mln-saved-styles-v1";
const MAX_SAVED_STYLES = 50;

/**
 * Resolves and validates an `http:` / `https:` style URL (resolving relative
 * paths against `baseHref` when provided). Returns `null` when empty, invalid,
 * or using another scheme.
 */
export function normalizeStyleUrl(
  input: string,
  baseHref?: string,
): string | null {
  const trimmed = input.trim();
  if (!trimmed) return null;
  try {
    const parsed = baseHref ? new URL(trimmed, baseHref) : new URL(trimmed);
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
      return null;
    }
    return parsed.href;
  } catch {
    return null;
  }
}

/** Readable fallback label derived from a URL before the style's `name` loads. */
export function fallbackStyleName(urlHref: string): string {
  try {
    const url = new URL(urlHref);
    const segments = url.pathname
      .split("/")
      .filter((s) => s.length > 0)
      .map((s) => decodeURIComponent(s));
    const last = segments.at(-1);
    const stem = last?.replace(/\.json$/i, "");
    if (stem && !/^(style|index|map)$/i.test(stem)) {
      return stem;
    }
    const parent = segments.at(-2);
    if (parent && !/^(styles?|v\d+)$/i.test(parent)) {
      return parent;
    }
    return url.host || "Custom style";
  } catch {
    return "Custom style";
  }
}

export function loadSavedStyles(storage: StorageLike | null): SavedStyle[] {
  if (!storage) return [];
  try {
    const raw = storage.getItem(SAVED_STYLES_KEY);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    const seen = new Set<string>();
    const result: SavedStyle[] = [];
    for (const item of parsed) {
      if (typeof item !== "object" || item === null) continue;
      const rec = item as Record<string, unknown>;
      if (typeof rec.url !== "string") continue;
      const normalized = normalizeStyleUrl(rec.url);
      if (!normalized || seen.has(normalized)) continue;
      seen.add(normalized);
      const name =
        typeof rec.name === "string" && rec.name.trim() !== ""
          ? rec.name.trim()
          : fallbackStyleName(normalized);
      result.push({
        url: normalized,
        name,
        dark: Boolean(rec.dark),
      });
      if (result.length >= MAX_SAVED_STYLES) break;
    }
    return result;
  } catch {
    return [];
  }
}

export function persistSavedStyles(
  storage: StorageLike | null,
  styles: readonly SavedStyle[],
): void {
  if (!storage) return;
  try {
    storage.setItem(
      SAVED_STYLES_KEY,
      JSON.stringify(styles.slice(0, MAX_SAVED_STYLES)),
    );
  } catch {
    // Ignore storage quota or private-mode restrictions.
  }
}

export function findSavedStyle(
  styles: readonly SavedStyle[],
  url: string,
): SavedStyle | undefined {
  return styles.find((item) => item.url === url);
}

/** Inserts a new saved style at the front or updates an existing entry in place. */
export function upsertSavedStyle(
  styles: readonly SavedStyle[],
  entry: SavedStyle,
): SavedStyle[] {
  const idx = styles.findIndex((item) => item.url === entry.url);
  if (idx >= 0) {
    return styles.map((item, i) => (i === idx ? { ...item, ...entry } : item));
  }
  return [entry, ...styles].slice(0, MAX_SAVED_STYLES);
}

export function removeSavedStyle(
  styles: readonly SavedStyle[],
  url: string,
): SavedStyle[] {
  return styles.filter((item) => item.url !== url);
}

/**
 * Updates a saved style's auto-detected name once the map loads its style
 * document, leaving existing entries untouched if already named identically.
 */
export function updateLoadedStyleName(
  styles: readonly SavedStyle[],
  url: string,
  loadedName: string,
): SavedStyle[] | null {
  const clean = loadedName.trim();
  if (!clean) return null;
  const idx = styles.findIndex((item) => item.url === url);
  if (idx < 0) return null;
  if (styles[idx]!.name === clean) return null;
  return styles.map((item, i) => (i === idx ? { ...item, name: clean } : item));
}

export function setSavedStyleDark(
  styles: readonly SavedStyle[],
  url: string,
  dark: boolean,
): SavedStyle[] | null {
  const idx = styles.findIndex((item) => item.url === url);
  if (idx < 0) return null;
  if (styles[idx]!.dark === dark) return null;
  return styles.map((item, i) => (i === idx ? { ...item, dark } : item));
}
