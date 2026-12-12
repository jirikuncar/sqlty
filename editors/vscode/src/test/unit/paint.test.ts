import assert from "node:assert/strict";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { setImmediate } from "node:timers/promises";

import { decode, Painter, parse, styleOf } from "../../paint";
import { editor, extensions, fire, Range, settings, Uri, window } from "./vscode";

const legend = {
  tokenTypes: ["keyword", "function", "property"],
  tokenModifiers: ["declaration", "defaultLibrary"],
};

test("tokens decode to ranges with their most specific keys first", () => {
  const found = decode([2, 4, 6, 0, 0, 0, 7, 5, 1, 2, 1, 2, 3, 2, 1], legend);
  assert.deepEqual(
    found.map(([range, keys]) => [
      range.start.line,
      range.start.character,
      range.end.character,
      keys,
    ]),
    [
      [2, 4, 10, ["keyword"]],
      [2, 11, 16, ["function.defaultLibrary", "function"]],
      [3, 2, 5, ["property.declaration", "property"]],
    ],
  );
});

test("a style comes from semantic colors, else the longest matching scope", () => {
  const theme = {
    semantic: {
      "function.defaultLibrary": "#111111",
      property: { foreground: "#222222", fontStyle: "italic" },
    },
    rules: [
      { scope: "keyword", settings: { foreground: "#333333" } },
      { scope: "keyword.control, keyword.other", settings: { foreground: "#444444" } },
      { scope: ["keyword.controlx"], settings: { foreground: "#555555" } },
      { scope: "support.function", settings: { fontStyle: "bold" } },
      { settings: { foreground: "#666666" } },
    ],
  };
  assert.deepEqual(styleOf(theme, ["function.defaultLibrary", "function"]), {
    foreground: "#111111",
  });
  assert.deepEqual(styleOf(theme, ["property"]), { foreground: "#222222", fontStyle: "italic" });
  assert.deepEqual(styleOf(theme, ["keyword"]), { foreground: "#444444" });
  assert.deepEqual(styleOf(theme, ["enumMember"]), {});
  assert.deepEqual(styleOf(theme, ["unknown"]), {});
});

test("theme files may hold comments and trailing commas", () => {
  assert.deepEqual(parse('{\n  // a\n  "include": "./b.json", /* c */\n  "x": "//y",\n}'), {
    include: "./b.json",
    x: "//y",
  });
});

test("the painter colors with the active theme and skips stale answers", async () => {
  const root = mkdtempSync(join(tmpdir(), "theme-"));
  writeFileSync(
    join(root, "base.json"),
    JSON.stringify({
      tokenColors: [{ scope: "keyword.control", settings: { foreground: "#aaaaaa" } }],
    }),
  );
  writeFileSync(
    join(root, "dark.json"),
    '{"include": "./base.json", "semanticTokenColors": {"property": {"foreground": "#bbbbbb", "fontStyle": "bold italic strikethrough"}}}',
  );
  extensions.all = [
    { extensionUri: Uri.file(root), packageJSON: {} },
    {
      extensionUri: Uri.file(root),
      packageJSON: { contributes: { themes: [{ label: "Dark", path: "dark.json" }] } },
    },
  ];
  settings.set("workbench.colorTheme", "Dark");
  settings.set("editor.semanticTokenColorCustomizations", { rules: { function: "#cccccc" } });
  settings.set("editor.tokenColorCustomizations", { textMateRules: [] });
  const painter = new Painter();
  const shown = editor({ uri: Uri.file(join(root, "q.py")), version: 3 });
  await painter.paint(shown as never, { version: 2, data: [0, 0, 6, 0, 0] }, legend);
  assert.equal(shown.decorations.size, 0);
  await painter.paint(
    shown as never,
    { version: 3, data: [0, 0, 6, 0, 0, 0, 7, 2, 1, 0, 0, 3, 1, 2, 0] },
    legend,
  );
  const painted = [...shown.decorations].map(([kind, ranges]) => [
    (kind as { options: object }).options,
    ranges.map((range: Range) => range.start.character),
  ]);
  assert.deepEqual(painted, [
    [
      { color: "#aaaaaa", fontStyle: undefined, fontWeight: undefined, textDecoration: undefined },
      [0],
    ],
    [
      { color: "#cccccc", fontStyle: undefined, fontWeight: undefined, textDecoration: undefined },
      [7],
    ],
    [
      { color: "#bbbbbb", fontStyle: "italic", fontWeight: "bold", textDecoration: "line-through" },
      [10],
    ],
  ]);
  await painter.paint(shown as never, null, legend);
  assert.deepEqual([...shown.decorations.values()], [[], [], []]);
  painter.dispose();
  settings.clear();
  extensions.all = [];
  const plain = new Painter();
  await plain.paint(shown as never, { version: 3, data: [0, 0, 6, 0, 0] }, legend);
  assert.deepEqual(([...shown.decorations.keys()].at(-1) as { options: object }).options, {
    color: undefined,
    fontStyle: undefined,
    fontWeight: undefined,
    textDecoration: undefined,
  });
  plain.dispose();
});

test("a theme change, a setting or a theme that does not load repaints the last answer", async () => {
  const root = mkdtempSync(join(tmpdir(), "theme-"));
  writeFileSync(join(root, "broken.json"), "<plist/>");
  extensions.all = [
    {
      extensionUri: Uri.file(root),
      packageJSON: { contributes: { themes: [{ id: "Broken", path: "broken.json" }] } },
    },
  ];
  settings.set("workbench.colorTheme", "Broken");
  settings.set("editor.semanticTokenColorCustomizations", {
    "[Broken]": { rules: { keyword: "#dddddd" } },
  });
  const painter = new Painter();
  const shown = editor({ uri: Uri.file(join(root, "q.py")), version: 1 });
  window.visibleTextEditors = [
    shown,
    editor({ uri: Uri.file(join(root, "other.py")), version: 1 }),
  ];
  const colors = () =>
    [...shown.decorations]
      .filter(([kind, ranges]) => !(kind as { disposed: boolean }).disposed && ranges.length > 0)
      .map(([kind]) => (kind as { options: { color?: string } }).options.color);
  await painter.paint(shown as never, { version: 1, data: [0, 0, 6, 0, 0] }, legend);
  assert.deepEqual(colors(), ["#dddddd"]);

  settings.set("editor.semanticTokenColorCustomizations", {
    "[Broken]": { rules: { keyword: "#eeeeee" } },
  });
  await fire("configuration", {
    affectsConfiguration: (section: string) => section.startsWith("editor.semantic"),
  });
  await fire("configuration", { affectsConfiguration: () => false });
  await setImmediate();
  assert.deepEqual(colors(), ["#eeeeee"]);

  settings.set("sqlty.highlighting.enable", false);
  await fire("theme");
  await setImmediate();
  assert.deepEqual(colors(), []);
  painter.dispose();
  settings.clear();
  extensions.all = [];
  window.visibleTextEditors = [];
});
