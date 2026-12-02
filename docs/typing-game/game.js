import { load } from "../assets/playground/engine.js";
import { check as checkTemplate } from "../assets/playground/core.js";
import { load as loadGo } from "../assets/playground/go.js";
import { LEVELS, SCHEMA } from "./levels.js";

const SLOT = "▢";
const STORE = "sqlty-typing-game";
const LANGUAGES = { python: "Python", typescript: "TypeScript", go: "Go" };
const KEYWORDS = {
  python: /\b(?:from|import|def|return|None|class|as)\b/g,
  typescript: /\b(?:import|from|const|export|return|as)\b/g,
  go: /\b(?:package|import|type|struct|var|func|return)\b/g,
};
const SQL_KEYWORDS = /\b(?:SELECT|FROM|WHERE|AND|LEFT|JOIN|ON|AS|COUNT|SUM|AVG|COALESCE)\b/g;

const $ = (selector) => document.querySelector(selector);
const view = {
  progress: $("[data-progress]"),
  level: $("[data-level]"),
  language: $("[data-language]"),
  title: $("[data-title]"),
  task: $("[data-task]"),
  code: $("[data-code]"),
  status: $("[data-status]"),
  hint: $("[data-hint]"),
  lesson: $("[data-lesson]"),
  check: $("[data-check]"),
  hintButton: $("[data-hint-button]"),
  reveal: $("[data-reveal]"),
  next: $("[data-next]"),
  play: $("[data-play]"),
  end: $("[data-end]"),
  summary: $("[data-summary]"),
  again: $("[data-again]"),
  schema: $("[data-schema]"),
};

const engine = fetch(new URL("../assets/playground/sqlty_wasm.wasm", import.meta.url))
  .then((response) => response.arrayBuffer())
  .then(load);
let goChecker;

const state = restore();
let current = Math.min(state.results.findIndex((result) => !result), LEVELS.length - 1);
if (current < 0) current = LEVELS.length;
let solved = false;
let round = {};
let started = performance.now();

function restore() {
  const fresh = { results: LEVELS.map(() => null), elapsed: 0 };
  try {
    const saved = JSON.parse(localStorage.getItem(STORE));
    if (saved?.results?.length === LEVELS.length) return { ...fresh, ...saved };
  } catch {}
  return fresh;
}

function save() {
  try {
    localStorage.setItem(STORE, JSON.stringify(state));
  } catch {}
}

function render() {
  renderProgress();
  if (current >= LEVELS.length) return finish();
  view.play.hidden = false;
  view.end.hidden = true;
  const level = LEVELS[current];
  solved = false;
  started = performance.now();
  round = { hinted: false, revealed: false, tries: 0 };
  view.level.textContent = `${current + 1} / ${LEVELS.length}`;
  view.language.textContent = LANGUAGES[level.language];
  view.language.dataset.language = level.language;
  view.title.textContent = level.title;
  view.task.innerHTML = inline(level.task);
  view.code.replaceChildren(...code(level));
  view.lesson.hidden = true;
  view.hint.hidden = true;
  view.next.hidden = true;
  view.check.hidden = false;
  view.hintButton.disabled = true;
  view.reveal.hidden = true;
  say("");
  slots()[0]?.focus();
}

function renderProgress() {
  view.progress.replaceChildren(
    ...LEVELS.map((level, index) => {
      const step = document.createElement("button");
      step.type = "button";
      step.className = "step";
      step.dataset.result = state.results[index] ?? "open";
      if (index === current) step.setAttribute("aria-current", "step");
      step.title = `${index + 1}. ${level.title}`;
      step.setAttribute("aria-label", `Level ${index + 1}: ${level.title}, ${step.dataset.result}`);
      step.onclick = () => {
        current = index;
        render();
      };
      return step;
    }),
  );
}

function code(level) {
  const parts = level.code.split(SLOT);
  const nodes = [];
  parts.forEach((part, index) => {
    const span = document.createElement("span");
    span.innerHTML = highlight(part, level.language);
    nodes.push(span);
    if (index === parts.length - 1) return;
    const input = document.createElement("input");
    input.className = "slot";
    input.spellcheck = false;
    input.autocomplete = "off";
    input.setAttribute("autocapitalize", "off");
    input.setAttribute("aria-label", `Answer ${index + 1}`);
    input.dataset.slot = index;
    fit(input);
    input.addEventListener("input", () => {
      fit(input);
      input.removeAttribute("aria-invalid");
      if (solved) return;
      say("");
    });
    nodes.push(input);
  });
  return nodes;
}

function fit(input) {
  input.style.width = `${Math.max(input.value.length, 3) + 1}ch`;
}

function slots() {
  return [...view.code.querySelectorAll(".slot")];
}

function source(level) {
  const values = slots().map((input) => input.value.trim());
  let index = 0;
  return { text: level.code.replaceAll(SLOT, () => values[index++]), values };
}

async function judge() {
  if (solved || current >= LEVELS.length) return;
  const level = LEVELS[current];
  const { text, values } = source(level);
  if (values.some((value) => !value)) {
    say("Type something into every box first.", "info");
    slots().find((input) => !input.value.trim())?.focus();
    return;
  }
  say("sqlty is checking...", "info");
  const found = await diagnostics(level, text);
  if (found.error) return say(found.error, "error");
  round.tries++;
  if (!found.length) return win(level);
  slots().forEach((input) => input.setAttribute("aria-invalid", "true"));
  const rules = [...new Set(found.map((diagnostic) => diagnostic.rule))];
  say(`Not quite: sqlty reports ${rules.map((rule) => `<code>${escape(rule)}</code>`).join(", ")}.`, "error", true);
  view.hint.innerHTML = found.map((diagnostic) => `<p>${inline(escape(diagnostic.message))}</p>`).join("");
  view.hintButton.disabled = false;
  view.reveal.hidden = round.tries < 2;
}

async function diagnostics(level, text) {
  const sqlty = await engine;
  if (level.language === "python") {
    const answer = sqlty({ op: "analyze", source: text, schema: SCHEMA, dialect: "postgres" });
    return answer.error ? answer : answer.diagnostics;
  }
  if (level.language === "typescript") return typescript(sqlty, text);
  goChecker ??= loadGo();
  say("Loading the Go checker...", "info");
  const vet = await goChecker;
  const answer = vet(text, (asked) => sqlty({ op: "query", schema: SCHEMA, dialect: "postgres", source: "", ...asked }));
  return answer.error ? answer : answer.diagnostics;
}

function typescript(sqlty, text) {
  const tag = /sql<([\s\S]*?)\[\]>`([\s\S]*?)`/.exec(text);
  const result = checkTemplate(
    { quasis: [{ raw: tag[2], start: 0 }], expressions: [], typeArguments: { inner: `${tag[1]}[]`, start: 0, end: 0 }, tag: { start: 0, end: 0 } },
    { engine: sqlty, schema: { key: "typing-game", text: () => SCHEMA }, driver: "postgres", target: { tag: "sql", transform: "{type}[]" } },
  );
  return result.error ? result : result.problems;
}

function win(level) {
  solved = true;
  const result = round.revealed ? "revealed" : round.hinted ? "hinted" : "clean";
  state.results[current] = state.results[current] === "clean" ? "clean" : result;
  state.elapsed += performance.now() - started;
  save();
  renderProgress();
  slots().forEach((input) => {
    input.removeAttribute("aria-invalid");
    input.readOnly = true;
  });
  say(
    { clean: "Solved. sqlty agrees.", hinted: "Solved, with a hint.", revealed: "Solved, with the answer shown." }[result],
    "success",
  );
  view.lesson.innerHTML = inline(level.lesson);
  view.lesson.hidden = false;
  view.hint.hidden = true;
  view.check.hidden = true;
  view.hintButton.disabled = true;
  view.reveal.hidden = true;
  view.next.hidden = false;
  view.next.textContent = current === LEVELS.length - 1 ? "See your score" : "Next level";
  view.next.focus();
}

function finish() {
  view.play.hidden = true;
  view.end.hidden = false;
  const count = (kind) => state.results.filter((result) => result === kind).length;
  const minutes = Math.max(1, Math.round(state.elapsed / 60_000));
  view.summary.innerHTML = `
    <p class="score">${count("clean")} <span>of ${LEVELS.length} without help</span></p>
    <p>${count("hinted")} with a hint, ${count("revealed")} with the answer shown, in about ${minutes} minute${minutes === 1 ? "" : "s"}.</p>`;
  view.again.focus();
}

function say(html, kind = "", markup = false) {
  view.status.innerHTML = markup ? html : escape(html);
  view.status.dataset.kind = kind;
}

function escape(text) {
  return text.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
}

function inline(text) {
  return text.replace(/`([^`]+)`/g, (_, inner) => `<code>${inner}</code>`);
}

function highlight(text, language) {
  const tokens = [];
  const keep = (html) => `\u0000${tokens.push(html) - 1}\u0001`;
  const strings = language === "sql" ? /'[^']*'/g : /"""[\s\S]*?"""|"[^"\n]*"|`[^`]*`/g;
  let html = text
    .replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c])
    .replace(language === "go" || language === "typescript" ? /\/\/.*$/gm : /#.*$/gm, (comment) => keep(`<span class="t-comment">${comment}</span>`))
    .replace(strings, (string) => keep(`<span class="t-string">${string.replace(SQL_KEYWORDS, '<span class="t-sql">$&</span>')}</span>`));
  html = html.replace(language === "sql" ? /\b(?:CREATE|TABLE|PRIMARY|KEY|NOT|NULL|REFERENCES|DEFAULT)\b/g : KEYWORDS[language], (word) => `<span class="t-keyword">${word}</span>`);
  if (language === "sql") html = html.replace(/\b(?:bigint|text|numeric|timestamptz)\b/g, (word) => `<span class="t-type">${word}</span>`);
  return html.replace(/\u0000(\d+)\u0001/g, (_, index) => tokens[index]);
}

view.check.addEventListener("click", judge);
view.hintButton.addEventListener("click", () => {
  round.hinted = true;
  view.hint.hidden = false;
});
view.reveal.addEventListener("click", () => {
  round.revealed = true;
  slots().forEach((input, index) => {
    input.value = LEVELS[current].answers[index];
    fit(input);
  });
  judge();
});
view.next.addEventListener("click", () => {
  current++;
  render();
});
view.again.addEventListener("click", () => {
  state.results = LEVELS.map(() => null);
  state.elapsed = 0;
  save();
  current = 0;
  render();
});
document.addEventListener("keydown", (event) => {
  if (event.key !== "Enter" || event.target.closest?.("button")) return;
  event.preventDefault();
  if (solved) view.next.click();
  else judge();
});

view.schema.innerHTML = highlight(SCHEMA, "sql");
render();
