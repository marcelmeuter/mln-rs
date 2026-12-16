import assert from "node:assert/strict";
import { test } from "node:test";

import {
  SAVED_STYLES_KEY,
  fallbackStyleName,
  loadSavedStyles,
  normalizeStyleUrl,
  persistSavedStyles,
  removeSavedStyle,
  setSavedStyleDark,
  updateLoadedStyleName,
  upsertSavedStyle,
} from "./saved-styles.ts";

function memoryStorage() {
  const data = new Map();
  return {
    getItem: (key) => data.get(key) ?? null,
    setItem: (key, value) => {
      data.set(key, value);
    },
  };
}

test("normalizeStyleUrl validates http(s) URLs and rejects unsafe or empty inputs", () => {
  assert.equal(
    normalizeStyleUrl("  https://example.org/style.json  "),
    "https://example.org/style.json",
  );
  assert.equal(
    normalizeStyleUrl("/local/style.json", "https://demo.example/app/"),
    "https://demo.example/local/style.json",
  );
  assert.equal(normalizeStyleUrl(""), null);
  assert.equal(normalizeStyleUrl("javascript:alert(1)"), null);
  assert.equal(normalizeStyleUrl("not a url"), null);
  assert.equal(
    normalizeStyleUrl("fixtures/style.json", "https://demo.example/app/"),
    "https://demo.example/app/fixtures/style.json",
  );
});

test("fallbackStyleName picks meaningful segment or host", () => {
  assert.equal(
    fallbackStyleName("https://example.org/styles/outdoor/style.json"),
    "outdoor",
  );
  assert.equal(
    fallbackStyleName("https://example.org/styles/winter.json"),
    "winter",
  );
  assert.equal(
    fallbackStyleName("https://example.org/style.json"),
    "example.org",
  );
});

test("loadSavedStyles and persistSavedStyles round-trip and deduplicate safely", () => {
  const storage = memoryStorage();
  let list = upsertSavedStyle([], {
    url: "https://a.example/style.json",
    name: "Alpha",
    dark: false,
  });
  list = upsertSavedStyle(list, {
    url: "https://b.example/dark.json",
    name: "Beta",
    dark: true,
  });
  persistSavedStyles(storage, list);

  assert.deepEqual(loadSavedStyles(storage), [
    {
      url: "https://b.example/dark.json",
      name: "Beta",
      dark: true,
    },
    {
      url: "https://a.example/style.json",
      name: "Alpha",
      dark: false,
    },
  ]);

  // Corrupted entries are ignored without throwing.
  storage.setItem(SAVED_STYLES_KEY, "{not json");
  assert.deepEqual(loadSavedStyles(storage), []);
});

test("updateLoadedStyleName, setSavedStyleDark, and removeSavedStyle update entries cleanly", () => {
  const initial = [
    {
      url: "https://a.example/style.json",
      name: "a.example",
      dark: false,
    },
  ];
  const renamed = updateLoadedStyleName(
    initial,
    "https://a.example/style.json",
    "Alpine Summer",
  );
  assert.deepEqual(renamed, [
    {
      url: "https://a.example/style.json",
      name: "Alpine Summer",
      dark: false,
    },
  ]);
  assert.equal(
    updateLoadedStyleName(
      renamed,
      "https://a.example/style.json",
      "Alpine Summer",
    ),
    null,
  );

  const darkened = setSavedStyleDark(
    renamed,
    "https://a.example/style.json",
    true,
  );
  assert.equal(darkened?.[0]?.dark, true);

  assert.deepEqual(
    removeSavedStyle(darkened, "https://a.example/style.json"),
    [],
  );
});
