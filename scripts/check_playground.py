"""Load the docs playground in Chromium and check that it works: the engine answers, the
tour gets its diagnostics, a share link restores a session, steps move and reset, and
a docs example opens in it, the site works offline once its service worker has cached
it, and every other control does what it shows. Fails when a line or function of
``playground.js`` never ran (V8 block coverage).

    uvx --with playwright python scripts/check_playground.py https://sqlty.kuncar.dev/playground/
    uvx --with playwright python scripts/check_playground.py --site site

``--site`` serves a ``make docs`` build under ``/sqlty/``, so a path that only works at the
host root fails here, as it would under a version prefix such as ``/latest/``. Needs
``playwright install chromium``.
"""

from __future__ import annotations

import argparse
import base64
import contextlib
import functools
import hashlib
import http.server
import io
import json
import re
import tarfile
import tempfile
import threading
from collections import Counter
from collections.abc import Callable, Iterator
from pathlib import Path
from typing import Any

from playwright.sync_api import Browser, BrowserContext, CDPSession, Page, Route, sync_playwright

SOURCE = "monaco.editor.getEditors().find((e) => e.getContainerDomNode().matches('[data-source]'))"
MODEL = "monaco.editor.getModels().find((m) => m.getLanguageId() === '{}')"
GITHUB = json.dumps({"tag_name": "v0.0.0", "stargazers_count": 0, "forks_count": 0})


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    target = parser.add_mutually_exclusive_group(required=True)
    target.add_argument("url", nargs="?", help="The playground page")
    target.add_argument("--site", type=Path, help="A `make docs` build to serve under /sqlty/")
    args = parser.parse_args()
    with (
        served(args.site) if args.site else contextlib.nullcontext(args.url) as url,
        sync_playwright() as playwright,
    ):
        browser = playwright.chromium.launch()
        coverage = Coverage()
        if args.url:
            resolving = browser.new_page()
            resolving.goto(url)
            url = resolving.url
            resolving.context.close()
        page = browser.new_page()
        page.route("https://api.github.com/**", github)
        coverage.watch(page)
        errors: list[str] = []
        page.on("pageerror", lambda error: errors.append(str(error)))
        page.on(
            "console",
            lambda message: (
                message.type == "error"
                and errors.append(f"{message.text} {message.location['url']}")
            ),
        )
        check(page, url)
        assert not errors, errors
        exercise(browser, url, coverage.watch)
        releases(browser, url, coverage)
        coverage.take()
        script = page.request.get(f"{url}../assets/playground/playground.js").text()
        browser.close()
    lines, functions = coverage.missed(script)
    assert not lines and not functions, (
        f"playground.js never ran lines {lines} and functions {functions}"
    )
    print(f"{url}: the playground works, and every line of playground.js ran")


def github(route: Route) -> None:
    route.fulfill(body=GITHUB, content_type="application/json")


def check(page: Page, url: str) -> None:
    page.goto(url)
    page.wait_for_selector("[data-types] code", state="attached", timeout=60_000)
    problems = page.inner_text("[data-problems]")
    assert "unknown-column" in problems, problems

    page.evaluate(f"{SOURCE}.setValue('q = \"--sql\\\\nSELECT nme FROM users\"\\n')")
    page.wait_for_function("location.hash.length > 1")
    shared = page.url
    page.goto("about:blank")
    page.goto(shared)
    page.wait_for_selector("[data-types] code", state="attached", timeout=60_000)
    assert page.evaluate(f"{SOURCE}.getValue()") == 'q = "--sql\\nSELECT nme FROM users"\n'
    page.click("[data-fix]")
    fixed = page.evaluate(f"{SOURCE}.getValue()")
    assert "SELECT name FROM users" in fixed, fixed

    page.evaluate(f'{SOURCE}.setValue(\'q = """--sql\\nselect id,name from users"""\\n\')')
    page.click("[data-commands]")
    page.click("[data-format]")
    assert not page.is_visible("#sqlty-commands")
    formatted = page.evaluate(f"{SOURCE}.getValue()")
    assert formatted == 'q = """--sql\nselect\n    id,\n    name\nfrom users"""\n', formatted

    page.select_option("[data-example]", label="Tour in steps")
    page.wait_for_selector("[data-steps]:not([hidden])")
    first = page.evaluate(f"{SOURCE}.getValue()")
    page.keyboard.press("PageDown")
    page.wait_for_function("document.querySelector('[data-step-select]').value === '1'")
    page.click("[data-source] .view-lines")
    page.keyboard.press("PageDown")
    page.keyboard.type(".")
    assert page.input_value("[data-step-select]") == "1"
    assert page.url.split("#")[0].endswith("/playground/"), page.url
    page.evaluate(f"{SOURCE}.setValue('edited = 1\\n')")
    page.click("[data-step-reset]")
    assert page.evaluate(f"{SOURCE}.getValue()") not in (first, "edited = 1\n")
    page.wait_for_timeout(500)
    stepped = page.url
    page.goto("about:blank")
    page.goto(stepped)
    page.wait_for_selector("[data-steps]:not([hidden])", timeout=60_000)
    assert page.input_value("[data-step-select]") == "1"

    embedded(page, url)
    example(page, url)
    typing_game(page, url)
    offline(page, url)


def embedded(page: Page, url: str) -> None:
    page.goto(url)
    page.wait_for_selector("[data-types] code", state="attached", timeout=60_000)
    page.evaluate(f"{SOURCE}.setValue('q = \"--sql\\\\nSELECT nme FROM users\"\\n')")
    page.wait_for_function("location.hash.length > 1")
    shared = page.url.replace("#", "?embed#", 1)
    page.goto("about:blank")
    page.goto(shared)
    page.wait_for_selector("[data-types] code", state="attached", timeout=60_000)
    assert not page.is_visible(".md-header")
    assert not page.is_visible("[data-example]")
    assert page.is_visible("[data-fix]")
    assert not page.is_visible("[data-ask-open]")
    opened = page.get_attribute("[data-open]", "href")
    assert "embed" not in opened and opened.split("#")[1] == shared.split("#")[1], opened


def example(page: Page, url: str) -> None:
    page.goto(url.removesuffix("playground/") + "guide/name-diagnostics/")
    page.click(".sqlty-try >> nth=0")
    page.wait_for_selector("[data-types] code", state="attached", timeout=60_000)
    problems = page.inner_text("[data-problems]")
    assert "unknown-column" in problems, problems

    page.evaluate("window.sqltyLoaded = true")
    page.evaluate(
        "document.querySelector('.md-nav__link[href$=\"/guide/name-diagnostics/\"]').click()"
    )
    page.wait_for_selector(".sqlty-try")
    page.evaluate("document.querySelectorAll('.sqlty-try')[1].click()")
    page.wait_for_selector("[data-types] code", state="attached", timeout=60_000)
    assert page.evaluate("window.sqltyLoaded"), "the playground reloaded the page"
    assert page.evaluate("monaco.editor.getEditors().length") == 2
    shared = "import(new URL('../assets/playground/share.js', location.href)).then((m) => m.decode(location.hash.slice(1)))"
    assert page.evaluate(f"{shared}.then((s) => s.source)") == page.evaluate(f"{SOURCE}.getValue()")


def typing_game(page: Page, url: str) -> None:
    page.goto(url.removesuffix("playground/") + "typing-game/")
    page.evaluate("localStorage.clear()")
    page.reload()
    levels = page.evaluate(
        "import('./levels.js').then((m) => m.LEVELS.map(({ title, answers, wrong }) => ({ title, answers, wrong })))"
    )
    page.wait_for_selector("[data-code] .slot")
    assert not page.is_visible("[data-task]")
    page.click("[data-clue]")
    assert page.is_visible("[data-task]")
    for level in levels:
        page.wait_for_function(
            f"document.querySelector('[data-title]').textContent === {json.dumps(level['title'])}"
        )
        slots = page.locator("[data-code] .slot")
        for slot, value in enumerate(level["wrong"] or ["bytes"] * slots.count()):
            slots.nth(slot).fill(value)
        page.keyboard.press("Enter")
        page.wait_for_selector("[data-status][data-kind=error]", timeout=60_000)
        for slot, value in enumerate(level["answers"]):
            slots.nth(slot).fill(value)
        page.keyboard.press("Enter")
        page.wait_for_selector("[data-status][data-kind=success]", timeout=60_000)
        page.keyboard.press("Enter")
    page.wait_for_selector("[data-end]:not([hidden])")
    assert page.inner_text(".score").startswith(f"{len(levels)} "), page.inner_text(".score")


def offline(page: Page, url: str) -> None:
    page.goto(url)
    page.wait_for_function("navigator.serviceWorker.controller !== null", timeout=60_000)
    worker = page.request.get(f"{url}../sw.js").text()
    playground = json.loads(re.search(r"^const PLAYGROUND = (.*);$", worker, re.MULTILINE)[1])
    page.wait_for_function(
        "(paths) => Promise.all(paths.map((path) => caches.match(new URL(`../${path}`, location.href))))"
        ".then((hits) => hits.every(Boolean))",
        arg=playground,
        polling=500,
        timeout=60_000,
    )
    page.context.set_offline(True)
    try:
        page.goto(url + "?steps=../assets/playground/steps.json")
        page.wait_for_selector("[data-steps]:not([hidden])", timeout=60_000)
        problems = page.inner_text("[data-problems]")
        assert "stale-rewrite" in problems, problems
        page.goto(url.removesuffix("playground/") + "reference/rules/")
        assert page.title().startswith("Rules"), page.title()
    finally:
        page.context.set_offline(False)


INIT = """
const stringify = JSON.stringify;
JSON.stringify = (value, ...rest) => {
  if (globalThis.sqltyPanic && value?.op === "analyze") {
    globalThis.sqltyPanic = false;
    value = { ...value, panic: "boom" };
  }
  return stringify(value, ...rest);
};
const instantiate = WebAssembly.instantiate;
WebAssembly.instantiate = async (...args) => {
  await globalThis.sqltyHeld;
  const instance = await instantiate(...args);
  globalThis.sqltyStarted = (globalThis.sqltyStarted ?? 0) + 1;
  return instance;
};
window.opened = [];
window.open = (...args) => void window.opened.push(args);
if (new URLSearchParams(location.search).has("refuse")) {
  const { getItem, setItem } = Storage.prototype;
  Storage.prototype.getItem = function (key) { return key === "sqlty-playground" ? "{" : getItem.call(this, key); };
  Storage.prototype.setItem = function (key, value) {
    if (key === "sqlty-playground") throw new DOMException("denied", "SecurityError");
    setItem.call(this, key, value);
  };
  Element.prototype.requestFullscreen = () => Promise.reject(new DOMException("denied", "NotAllowedError"));
}
"""

WLLAMA = """
export class Wllama {
  setCompat() {}
  async loadModelFromUrl(url, { progressCallback }) { progressCallback({ loaded: 1 << 20, total: 2 << 20 }); }
  async createChatCompletion() { return { choices: [{ message: { content: window.replies.shift() } }] }; }
  async exit() { window.exited = (window.exited ?? 0) + 1; }
}
"""


def exercise(browser: Browser, url: str, watch: Callable[[Page], None]) -> None:
    context = browser.new_context(permissions=["clipboard-read", "clipboard-write"])
    context.add_init_script(INIT)
    context.route("https://api.github.com/**", github)
    context.route(
        "**/vendor/wllama/esm/index.min.js",
        lambda route: route.fulfill(body=WLLAMA, content_type="text/javascript"),
    )
    page = context.new_page()
    errors: list[str] = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    watch(page)

    page.goto(url + "?steps=missing.json")
    page.wait_for_selector("[data-types] code", state="attached", timeout=60_000)
    assert "Cannot load the steps of missing.json: 404." in page.inner_text("[data-link-status]")

    page.evaluate("document.body.dataset.mdColorScheme = 'slate'")
    page.wait_for_selector("[data-source] .monaco-editor.vs-dark")

    files_and_panels(page)
    schema_problems(page)
    breaking(page)
    editing(page)
    engine_errors(page)
    commands(page)
    presenting(page)
    stepping(page)
    opening(page)
    sharing(page)
    typescript(page)
    golang(page)
    unloaded(context, url, watch)
    resizing(page)
    zoomed(page, url)
    unsupported(context, url, watch)
    webmcp(context, url, watch)
    asking(page, url)
    assert not errors, errors


REGISTRY = "https://registry.npmjs.org/@sqlty/wasm"


def releases(browser: Browser, url: str, coverage: Coverage) -> None:
    context = browser.new_context(service_workers="block")
    context.route("https://api.github.com/**", github)
    page = context.new_page()
    errors: list[str] = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    coverage.watch(page)
    tarball = io.BytesIO()
    with tarfile.open(fileobj=tarball, mode="w:gz") as tar:
        for name in ("sqlty_wasm.wasm", "engine.js"):
            data = page.request.get(f"{url}../assets/playground/{name}").body()
            info = tarfile.TarInfo(f"package/{name}")
            info.size = len(data)
            tar.addfile(info, io.BytesIO(data))
    packed = tarball.getvalue()
    integrity = "sha512-" + base64.b64encode(hashlib.sha512(packed).digest()).decode()
    listing = {"down": True}

    def registry(route: Route) -> None:
        answers: dict[str, Any] = {
            REGISTRY: {
                "versions": {
                    "0.0.0": {"version": "0.0.0", "deprecated": "a placeholder"},
                    "1.2.3": {"version": "1.2.3"},
                }
            },
            f"{REGISTRY}/1.2.3": {
                "dist": {"tarball": f"{REGISTRY}/-/wasm-1.2.3.tgz", "integrity": integrity}
            },
        }
        found = route.request.url
        headers = {"access-control-allow-origin": "*"}
        if found == f"{REGISTRY}/-/wasm-1.2.3.tgz":
            route.fulfill(body=packed, headers=headers)
        elif found in answers and not (found == REGISTRY and listing["down"]):
            route.fulfill(json=answers[found], headers=headers)
        else:
            route.fulfill(status=404, body="", headers=headers)

    context.route(f"{REGISTRY}**", registry)
    options = "[...document.querySelectorAll('[data-version] option')].map((o) => o.value)"

    page.goto(url)
    page.wait_for_selector("[data-types] code", state="attached", timeout=60_000)
    page.dispatch_event("[data-version]", "pointerdown")
    page.wait_for_function(
        "document.querySelector('[data-link-status]').textContent.startsWith('No releases listed')"
    )
    listing["down"] = False
    page.dispatch_event("[data-version]", "pointerdown")
    page.wait_for_function(f"{options}.includes('1.2.3')")
    assert page.evaluate(options) == ["", "1.2.3"]

    def pick(version: str) -> str:
        asked: list[str] = []

        def reload(route: Route) -> None:
            if route.request.is_navigation_request():
                asked.append(route.request.url)
                route.fulfill(status=204)
            else:
                route.fallback()

        def here(found: str) -> bool:
            return found.startswith(url)

        page.route(here, reload)
        page.select_option("[data-version]", version)
        for _ in range(100):
            if asked:
                break
            page.wait_for_timeout(50)
        page.unroute(here, reload)
        return asked[0]

    page.goto(pick("1.2.3"))
    page.wait_for_selector("[data-types] code", state="attached", timeout=60_000)
    assert page.url == f"{url}?version=1.2.3"
    assert page.input_value("[data-version]") == "1.2.3"
    assert pick("") == url

    page.goto(url + "?version=9.9.9")
    page.wait_for_selector("[data-types] code", state="attached", timeout=60_000)
    assert "sqlty 9.9.9 did not load" in page.inner_text("[data-link-status]")
    assert "version" not in page.url
    assert page.input_value("[data-version]") == ""
    assert not errors, errors


def source(page: Page, text: str | None = None) -> str:
    if text is not None:
        page.evaluate(f"(text) => {SOURCE}.setValue(text)", text)
        page.wait_for_timeout(300)
    return page.evaluate(f"{SOURCE}.getValue()")


def files_and_panels(page: Page) -> None:
    for name, language in [
        ("schema", "sql"),
        ("before", "sql"),
        ("config", "ini"),
        ("python", "python"),
    ]:
        page.click(f'[data-file="{name}"]')
        assert page.evaluate(f"{SOURCE}.getModel().getLanguageId()") == language
    for name in ["types", "breaking", "json", "problems"]:
        page.click(f'[data-tab="{name}"]')
        assert page.is_visible(f'[data-panel="{name}"]')
    page.click('[data-file="schema"]')
    page.click("[data-problems] li button >> nth=0")
    assert page.evaluate(f"{SOURCE}.getModel().getLanguageId()") == "python"


def schema_problems(page: Page) -> None:
    page.click('[data-file="schema"]')
    schema = page.evaluate(f"{SOURCE}.getValue()")
    rls = "ALTER TABLE users ENABLE ROW LEVEL SECURITY;\nCREATE POLICY t ON users USING (id = current_setting('app.id')::int);\n"
    page.evaluate(f"(text) => {SOURCE}.setValue(text)", schema + rls)
    page.click('[data-file="python"]')
    page.wait_for_selector("[data-problems] li:has-text('tenant-policy')")
    assert "schema.sql:" in page.inner_text("[data-problems] li:has-text('tenant-policy')")
    page.click('[data-tab="json"]')
    json = "monaco.editor.getEditors().find((e) => e.getContainerDomNode().matches('[data-json]'))"
    assert '"schema.sql"' in page.evaluate(f"{json}.getValue()")
    page.click('[data-tab="problems"]')
    page.click("[data-problems] li:has-text('tenant-policy') button")
    assert page.evaluate(f"{SOURCE}.getModel().getLanguageId()") == "sql"
    page.evaluate(f"(text) => {SOURCE}.setValue(text)", schema)
    page.click('[data-file="python"]')


def breaking(page: Page) -> None:
    page.click('[data-file="schema"]')
    schema = page.evaluate(f"{SOURCE}.getValue()")
    page.evaluate(
        f"(text) => {SOURCE}.setValue(text)",
        schema.replace("    email TEXT\n", "").replace("NOT NULL,\n);", "NOT NULL\n);"),
    )
    page.click('[data-file="before"]')
    page.evaluate(f"(text) => {SOURCE}.setValue(text)", schema)
    page.wait_for_selector('[data-tab="breaking"]:text-matches("Breaking [(][1-9]")')
    assert "email" in page.inner_text("[data-breaking]")
    page.evaluate(f"{SOURCE}.setValue('')")
    page.click('[data-file="schema"]')
    page.evaluate(f"(text) => {SOURCE}.setValue(text)", schema)
    page.wait_for_selector('[data-tab="breaking"]:text-is("Breaking")')
    page.click('[data-file="python"]')


def at(page: Page, text: str, offset: int = 0) -> None:
    page.evaluate(
        f"""([text, offset]) => {{
            const editor = {SOURCE};
            const position = editor.getModel().getPositionAt(editor.getValue().indexOf(text) + offset);
            editor.setPosition(position);
            editor.focus();
        }}""",
        [text, offset],
    )


def editing(page: Page) -> None:
    at(page, "SELECT o.id, u.name FROM", len("SELECT o.id, u."))
    page.evaluate(f"{SOURCE}.trigger('test', 'editor.action.triggerSuggest', null)")
    page.wait_for_selector(".suggest-widget .monaco-list-row")
    assert "name" in page.inner_text(".suggest-widget")
    page.keyboard.press("Escape")

    at(page, "SELECT o.id, u.name FROM", len("SELECT o.id, u.na"))
    page.evaluate(f"{SOURCE}.trigger('test', 'editor.action.showHover', null)")
    page.wait_for_selector(".monaco-hover-content code")
    page.keyboard.press("Escape")

    for call in ("SUM(", "MAX("):
        at(page, f"{call}o.", len(call))
        page.evaluate(f"{SOURCE}.trigger('test', 'editor.action.triggerParameterHints', null)")
        page.wait_for_function(
            "(name) => document.querySelector('.parameter-hints-widget .signature')"
            "?.textContent.startsWith(name)",
            arg=call.lower(),
        )
        assert page.query_selector(".parameter-hints-widget .signature .parameter.active")
    page.keyboard.press("Escape")

    at(page, "FROM users AS u", len("FROM u"))
    page.evaluate(f"{SOURCE}.trigger('test', 'editor.action.revealDefinition', null)")
    page.wait_for_selector('[data-file="schema"][aria-selected="true"]')
    assert (
        page.evaluate(f"{SOURCE}.getModel().getWordAtPosition({SOURCE}.getPosition())?.word")
        == "users"
    )
    page.click('[data-file="python"]')

    at(page, "SELECT nme", len("SELECT "))
    page.evaluate(f"{SOURCE}.trigger('test', 'editor.action.quickFix', null)")
    page.wait_for_selector("text=Fix unknown-column")
    page.keyboard.press("Enter")
    page.wait_for_timeout(300)
    assert "SELECT name FROM users" in source(page)

    at(page, "# A typo")
    page.evaluate(f"{SOURCE}.getAction('sqlty.explainRule').run()")
    at(page, "stale = SQL", len("stale = SQL["))
    page.evaluate(f"{SOURCE}.getAction('sqlty.explainRule').run()")
    opened = page.evaluate("window.opened.map(([url]) => new URL(url).pathname)")
    assert opened[0].endswith("/reference/rules/"), opened
    assert re.search(r"/reference/rules/[a-z-]+/$", opened[1]), opened

    at(page, "SELECT")
    page.keyboard.press("Control+Shift+P")
    page.wait_for_selector(".quick-input-widget input")
    page.keyboard.press("Escape")


def engine_errors(page: Page) -> None:
    config = MODEL.format("ini")
    page.evaluate(f"{config}.setValue('[')")
    page.wait_for_function("document.querySelector('[data-problems]').textContent.includes('TOML')")
    page.evaluate(f"{config}.setValue('')")
    page.evaluate(
        "() => { globalThis.sqltyHeld = new Promise((release) => (globalThis.sqltyRelease = release)); }"
    )
    page.evaluate("globalThis.sqltyPanic = true")
    source(page, "x = 1\n")
    assert "sqlty crashed checking this file: boom; please report it at https://github.com/" in (
        page.inner_text("[data-problems]")
    )
    assert page.inner_text("[data-breaking]") == "sqlty crashed: see Problems."
    page.evaluate("globalThis.sqltyPanic = true")
    source(page, "x = 2\n")
    assert page.inner_text("[data-problems]") == "Error: sqlty crashed and is starting again"
    started = page.evaluate("globalThis.sqltyStarted")
    page.evaluate("globalThis.sqltyRelease()")
    page.wait_for_function(f"globalThis.sqltyStarted > {started}")
    source(page, "y = 1\n")
    assert page.inner_text("[data-problems]") == "No problems."


def commands(page: Page) -> None:
    source(page, 'q = "--sql\\nSELECT id FROM users"\n')
    page.click("[data-commands]")
    page.wait_for_function("document.activeElement.matches('[data-rewrite]')")
    page.keyboard.press("ArrowDown")
    page.keyboard.press("ArrowUp")
    page.keyboard.press("x")
    assert page.evaluate("document.activeElement.matches('[data-rewrite]')")
    page.click("[data-rewrite]")
    assert not page.is_visible("#sqlty-commands")
    assert source(page).startswith("from sqlty import SQL"), source(page)
    page.click("[data-commands]")
    page.evaluate("dispatchEvent(new Event('scroll'))")
    page.click("[data-strip]")
    assert "SQL[" not in source(page), source(page)
    page.click("[data-fix]")
    page.click("[data-fix]")
    assert 'q = SQL[tuple[int]]("--sql' in source(page), source(page)

    page.click("[data-copy-link]")
    page.wait_for_function(
        "document.querySelector('[data-link-status]').textContent === 'Link copied.'"
    )
    assert page.evaluate("navigator.clipboard.readText()") == page.url
    page.evaluate(f"{SOURCE}.getAction('sqlty.copyLink').run()")


def presenting(page: Page) -> None:
    settles = (
        "void (window.settled = new Promise((done) => {"
        " for (const name of ['fullscreenchange', 'fullscreenerror'])"
        " document.addEventListener(name, done, { once: true });"
        " setTimeout(done, 2000); }))"
    )
    page.evaluate(settles)
    page.click("[data-present]")
    assert page.get_attribute("[data-present]", "aria-pressed") == "true"
    page.evaluate("window.settled")
    page.evaluate(settles)
    page.keyboard.press("Escape")
    assert page.get_attribute("[data-present]", "aria-pressed") == "false"
    page.evaluate("window.settled")
    page.focus("[data-zoom='1']")
    page.keyboard.press("Control+Shift+F")
    assert page.get_attribute("[data-present]", "aria-pressed") == "true"
    page.wait_for_function("document.fullscreenElement")
    page.evaluate("document.exitFullscreen()")
    page.wait_for_function(
        "!document.querySelector('#sqlty-playground').classList.contains('sqlty-present')"
    )
    page.click("[data-present]")
    page.click("[data-present]")
    assert page.get_attribute("[data-present]", "aria-pressed") == "false"


def stepping(page: Page) -> None:
    page.select_option("[data-example]", label="Tour in steps")
    page.wait_for_selector("[data-steps]:not([hidden])")
    page.click('[data-tab="notes"]')
    page.click('[data-step="1"]')
    page.click('[data-step="-1"]')
    page.select_option("[data-step-select]", "5")
    assert page.evaluate(f"{SOURCE}.getModel().getLanguageId()") == "sql"
    page.focus('[data-step="-1"]')
    page.keyboard.press("PageUp")
    assert page.input_value("[data-step-select]") == "4"
    page.click('[data-tab="notes"]')
    page.select_option("[data-example]", label="Tour")
    assert page.is_hidden("[data-steps]") and page.is_visible("[data-problems]")


DECK = {"steps": [{"source": "a = 1\n", "file": "config"}, {"title": "Two", "panel": "json"}]}


def opening(page: Page) -> None:
    for body, expected in [
        (json.dumps(DECK), "a = 1\n"),
        (json.dumps({"source": "b = 1\n", "dialect": "sqlite"}), "b = 1\n"),
    ]:
        with page.expect_file_chooser() as chosen:
            page.select_option("[data-example]", label="Open a file...")
        chosen.value.set_files(
            {"name": "deck.json", "mimeType": "application/json", "buffer": body.encode()}
        )
        page.wait_for_function(f"{MODEL.format('python')}.getValue() === {json.dumps(expected)}")
    assert page.input_value("[data-dialect]") == "sqlite"
    with page.expect_file_chooser() as chosen:
        page.select_option("[data-example]", label="Open a file...")
    chosen.value.set_files({"name": "bad.json", "mimeType": "application/json", "buffer": b"{"})
    page.wait_for_function(
        "document.querySelector('[data-link-status]').textContent.includes('JSON')"
    )
    with page.expect_file_chooser() as chosen:
        page.select_option("[data-example]", label="Open a file...")
    chosen.value.element.dispatch_event("cancel")
    page.wait_for_function("document.querySelector('[data-example]').value === '0'")

    for name, body in [("notes.txt", "x"), ("deck.json", json.dumps(DECK)), ("bad.json", "{")]:
        page.evaluate(
            """([name, body]) => {
                const data = new DataTransfer();
                data.items.add(new File([body], name));
                const root = document.getElementById("sqlty-playground");
                root.dispatchEvent(new DragEvent("dragover", { dataTransfer: data, bubbles: true, cancelable: true }));
                root.dispatchEvent(new DragEvent("drop", { dataTransfer: data, bubbles: true, cancelable: true }));
            }""",
            [name, body],
        )
    page.wait_for_function(
        "document.querySelector('[data-link-status]').textContent.startsWith('bad.json: ')"
    )
    assert page.input_value("[data-example]") == "-1"


def sharing(page: Page) -> None:
    encode = "(session) => import(new URL('../assets/playground/share.js', location.href)).then((m) => m.encode(session))"
    page.evaluate("location.hash = 'not-a-session'")
    good = page.evaluate(
        encode, {"source": "c = 1\n", "steps": [{"source": "c = 1\n"}, {}], "step": 1}
    )
    page.evaluate("(hash) => (location.hash = hash)", good)
    page.wait_for_function(f"{MODEL.format('python')}.getValue() === 'c = 1\\n'")
    assert page.input_value("[data-step-select]") == "1"
    bad = page.evaluate(encode, {"steps": [42]})
    page.evaluate("(hash) => (location.hash = hash)", bad)
    page.wait_for_function(
        "document.querySelector('[data-link-status]').textContent === 'Step 1 is not an object.'"
    )

    page.select_option("[data-example]", label="Tour")
    source(page, "".join(f"name_{i} = {i**7}\n" for i in range(4000)))
    page.wait_for_function(
        "document.querySelector('[data-link-status]').textContent.startsWith('Too large')"
    )
    page.click("[data-copy-link]")
    page.wait_for_timeout(300)
    assert "#" not in page.url


def typescript(page: Page) -> None:
    page.select_option("[data-example]", label="TypeScript (ESLint plugin)")
    page.wait_for_selector("[data-problems] li:has-text('unknown-column')")
    assert page.inner_text('[data-file="python"]') == "queries.ts"
    assert not page.is_visible('[data-tab="breaking"]')
    assert page.is_visible("[data-fix]")
    assert not page.is_visible("[data-ask-open]")
    assert "Query is missing its row type" in page.inner_text("[data-problems]")
    assert page.inner_text('[data-file="config"]') == "eslint.config.js"
    diagnostics = page.evaluate(
        f"""async () => {{
          const model = {MODEL.format("typescript")};
          const worker = await (await monaco.typescript.getTypeScriptWorker())(model.uri);
          const uri = model.uri.toString();
          const found = [
            ...(await worker.getSyntacticDiagnostics(uri)),
            ...(await worker.getSemanticDiagnostics(uri)),
          ];
          return found.map((d) => d.messageText);
        }}"""
    )
    assert diagnostics == [], diagnostics
    typed = page.evaluate(
        f"""async () => {{
          const model = {MODEL.format("typescript")};
          const worker = await (await monaco.typescript.getTypeScriptWorker())(model.uri);
          const source = model.getValue();
          model.setValue(source + "\\nexport const ended: number = sql.end();\\n");
          const found = await worker.getSemanticDiagnostics(model.uri.toString());
          model.setValue(source);
          return found.map((d) => d.messageText);
        }}"""
    )
    assert typed == ["Type 'Promise<void>' is not assignable to type 'number'."], typed
    page.click('[data-file="python"]')
    at(page, "SELECT nme", len("SELECT nme"))
    page.evaluate(f"{SOURCE}.trigger('test', 'editor.action.triggerSuggest', null)")
    page.wait_for_selector(".suggest-widget .monaco-list-row")
    assert "name" in page.inner_text(".suggest-widget")
    page.keyboard.press("Escape")
    at(page, "nme FROM users`", len("nme FROM u"))
    page.evaluate(f"{SOURCE}.trigger('test', 'editor.action.showHover', null)")
    page.wait_for_selector(".monaco-hover-content:has-text('public.users')")
    page.keyboard.press("Escape")
    eslint = MODEL.format("javascript")
    edit = f"(text) => {eslint}.setValue(text)"
    config = page.evaluate(f"{eslint}.getValue()")
    page.evaluate(edit, config.replace("check-sql", "check-sql-typo"))
    page.wait_for_selector("[data-problems]:has-text('does not configure sqlty/check-sql')")
    page.evaluate(edit, config.replace('driver: "postgres"', "driver: pg"))
    page.wait_for_selector("[data-problems]:has-text('only literal values are read, not pg')")
    page.evaluate(edit, config.replace('["error", {', '["off", {'))
    page.wait_for_selector("[data-problems]:has-text('No problems.')")
    page.evaluate(edit, config.replace('driver: "postgres"', 'driver: "pg"'))
    page.wait_for_selector("[data-problems] li:has-text('unknown-column')")
    page.wait_for_timeout(500)
    shared = page.url
    page.goto("about:blank")
    page.goto(shared)
    page.wait_for_selector("[data-problems] li:has-text('unknown-column')", timeout=60_000)
    assert 'driver: "pg"' in page.evaluate(f"{eslint}.getValue()")
    page.click('[data-tab="types"]')
    assert "Email | null" in page.inner_text("[data-types]")
    page.click('[data-tab="problems"]')
    page.click("[data-fix]")
    page.wait_for_function(f"{SOURCE}.getValue().includes('SELECT name FROM users')")
    fixed = source(page)
    assert "sql<{ id: number; name: string; email: Email | null }[]>`SELECT id" in fixed, fixed
    assert "SELECT name FROM users" in fixed, fixed
    assert (
        "sql<{ id: number; status: 'packed' | 'shipped' | 'delivered'; order_info: { total: number; placed_at: string } }[]>`"
        in fixed
    ), fixed
    encode = "(session) => import(new URL('../assets/playground/share.js', location.href)).then((m) => m.encode(session))"
    old = page.evaluate(
        encode, {"language": "typescript", "driver": "pg", "config": "", "source": fixed}
    )
    page.evaluate("(hash) => (location.hash = hash)", old)
    page.wait_for_function(f"{eslint}.getValue().includes('driver: \"pg\"')")
    assert "transform" not in page.evaluate(f"{eslint}.getValue()")
    page.select_option("[data-example]", label="TypeScript (ESLint plugin)")
    page.select_option("[data-example]", label="Tour")
    page.wait_for_selector("[data-problems] li:has-text('unknown-column')")
    assert page.inner_text('[data-file="python"]') == "queries.py"
    assert page.is_visible('[data-tab="breaking"]')


def golang(page: Page) -> None:
    page.select_option("[data-example]", label="Go (go vet)")
    page.wait_for_selector("[data-problems] li:has-text('nullable-mismatch')", timeout=60_000)
    assert page.inner_text('[data-file="python"]') == "queries.go"
    assert not page.is_visible('[data-tab="breaking"]')
    assert not page.is_visible("[data-ask-open]")
    problems = page.inner_text("[data-problems]")
    assert "unknown-column" in problems, problems
    assert "contact.Email is string: use *string" in problems, problems
    page.click('[data-tab="types"]')
    types = page.inner_text("[data-types]")
    assert "sqlty.SQL[User, func(name string)]" in types, types
    assert "*string" in types, types
    page.click('[data-tab="problems"]')
    at(page, "SELECT nme", len("SELECT nme"))
    page.evaluate(f"{SOURCE}.trigger('test', 'editor.action.triggerSuggest', null)")
    page.wait_for_selector(".suggest-widget .monaco-list-row")
    assert "name" in page.inner_text(".suggest-widget")
    page.keyboard.press("Escape")
    at(page, "nme FROM users`", len("nme FROM u"))
    page.evaluate(f"{SOURCE}.trigger('test', 'editor.action.showHover', null)")
    page.wait_for_selector(".monaco-hover-content:has-text('public.users')")
    page.keyboard.press("Escape")
    at(page, "`SELECT name, email")
    page.evaluate(f"{SOURCE}.trigger('test', 'editor.action.quickFix', null)")
    page.wait_for_selector("text=Fix nullable-mismatch")
    page.keyboard.press("Enter")
    page.wait_for_selector("[data-problems]:not(:has-text('contact.Email'))")
    assert "\tEmail *string\n}\n\nvar contacts" in source(page)
    page.click("[data-fix]")
    assert "`SELECT name FROM users`" in source(page)
    page.wait_for_selector("[data-problems]:not(:has-text('unknown-column'))")
    page.select_option("[data-example]", label="TypeScript (ESLint plugin)")
    page.wait_for_selector("[data-problems] li:has-text('unknown-column')")
    page.select_option("[data-example]", label="Tour")
    page.wait_for_selector("[data-problems] li:has-text('unknown-column')")
    assert page.inner_text('[data-file="python"]') == "queries.py"
    assert page.inner_text('[data-file="config"]') == "sqlty.toml"
    assert page.is_visible("[data-fix]")


def unloaded(context: BrowserContext, url: str, watch: Callable[[Page], None]) -> None:
    other = context.browser.new_context(service_workers="block").new_page()
    watch(other)
    other.route("https://api.github.com/**", github)
    other.route("**/sqlty_go.wasm", lambda route: route.fulfill(status=404))
    other.goto(url)
    other.wait_for_selector("[data-types] code", state="attached", timeout=60_000)
    other.select_option("[data-example]", label="Go (go vet)")
    other.wait_for_selector("[data-problems]:has-text('The Go checker did not load')")


def resizing(page: Page) -> None:
    box = page.locator("[data-splitter]").bounding_box()
    page.mouse.move(box["x"] + 50, box["y"] + 2)
    page.mouse.down()
    page.mouse.move(box["x"] + 50, box["y"] - 60)
    page.mouse.up()
    page.focus("[data-splitter]")
    for key in ["ArrowUp", "ArrowDown", "Home"]:
        page.keyboard.press(key)
    height = page.evaluate(
        "getComputedStyle(document.getElementById('sqlty-playground')).getPropertyValue('--sqlty-console')"
    )
    assert height.endswith("px"), height


def zoomed(page: Page, url: str) -> None:
    page.click("[data-zoom='1']")
    page.focus("[data-zoom='1']")
    page.keyboard.press("Control+Equal")
    page.keyboard.press("Control+Minus")
    page.click(".md-header")
    page.keyboard.press("Control+Equal")
    page.goto(url)
    page.wait_for_selector("[data-types] code", state="attached", timeout=60_000)
    assert (
        page.evaluate(
            "document.getElementById('sqlty-playground').style.getPropertyValue('--sqlty-font')"
        )
        == "14px"
    )
    page.goto(url + "?refuse")
    page.wait_for_selector("[data-types] code", state="attached", timeout=60_000)
    page.click("[data-zoom='-1']")
    page.click("[data-present]")
    assert page.get_attribute("[data-present]", "aria-pressed") == "true"
    page.click("[data-present]")


def unsupported(context: BrowserContext, url: str, watch: Callable[[Page], None]) -> None:
    other = context.new_page()
    watch(other)
    other.add_init_script("delete StorageManager.prototype.getDirectory")
    other.goto(url)
    other.wait_for_selector("[data-types] code", state="attached", timeout=60_000)
    other.wait_for_function(
        "performance.getEntriesByType('resource').some((r) => r.name.endsWith('/ask.js'))"
    )
    assert not other.is_visible("[data-ask-open]")


def webmcp(context: BrowserContext, url: str, watch: Callable[[Page], None]) -> None:
    other = context.new_page()
    watch(other)
    other.add_init_script(
        "Object.defineProperty(document, 'modelContext', { value: {"
        " registerTool: async (tool) => { globalThis.tool = tool; } } })"
    )
    other.goto(url)
    other.wait_for_function("globalThis.tool", timeout=60_000)
    edited = other.evaluate(f"{SOURCE}.getValue()")

    def call(arguments: dict[str, str]) -> Any:
        return json.loads(other.evaluate("(given) => globalThis.tool.execute(given)", arguments))

    assert "unknown-column" in {found["rule"] for found in call({})["diagnostics"]}
    given = {
        "source": 'q = """--sql\nSELECT nope FROM t"""\n',
        "schema": "CREATE TABLE t (id int);",
        "dialect": "sqlite",
    }
    assert "unknown-column" in {found["rule"] for found in call(given)["diagnostics"]}
    assert other.evaluate(f"{SOURCE}.getValue()") == edited
    other.evaluate(f"{MODEL.format('ini')}.setValue('[')")
    assert "TOML" in call({})["error"]


def asking(page: Page, url: str) -> None:
    page.goto(url)
    page.wait_for_selector("[data-ask-open]:not([hidden])", timeout=60_000)
    page.click("[data-ask-open]")
    page.wait_for_function("document.activeElement.matches('[data-ask-question]')")
    page.select_option("[data-ask-model]", index=1)
    status = "document.querySelector('[data-ask-status]').textContent"

    source(page, "from sqlty import SQL\nanswer = 1\n")
    page.click("[data-ask] button")
    page.wait_for_function(f"{status}.startsWith('Type a question')")

    page.evaluate("window.replies = ['SELECT nme FROM users', 'SELECT name FROM users']")
    page.fill("[data-ask-question]", "Who?")
    page.click("[data-ask] button")
    page.wait_for_function(f"{status}.endsWith('feedback.')")
    assert "answer_2 = SQL[" in source(page), source(page)

    source(page, "x = 1\n# Every user\n")
    page.click("[data-source] .view-lines")
    at(page, "# Every")
    page.click("[data-ask-open]")
    page.select_option("[data-ask-model]", index=0)
    page.fill("[data-ask-question]", "")
    page.evaluate(
        "window.replies = ['SELECT nope FROM users', 'SELECT nope FROM users', 'SELECT nope FROM users']"
    )
    page.click("[data-ask] button")
    page.wait_for_function(f"{status}.endsWith('problem(s) left.')")
    assert page.evaluate("window.exited") == 1
    assert source(page) == 'x = 1\n# Every user\nanswer = """--sql\nSELECT nope FROM users"""\n', (
        source(page)
    )


class Coverage:
    def __init__(self) -> None:
        self.sessions: list[CDPSession] = []
        self.taken: list[list[dict[str, Any]]] = []

    def watch(self, page: Page) -> None:
        session = page.context.new_cdp_session(page)
        session.send("Profiler.enable")
        session.send("Profiler.startPreciseCoverage", {"callCount": True, "detailed": True})
        self.sessions.append(session)
        goto = page.goto
        page.goto = lambda *args, **kwargs: (self.take(), goto(*args, **kwargs))[1]  # type: ignore[method-assign]

    def take(self) -> None:
        for session in self.sessions:
            for script in session.send("Profiler.takePreciseCoverage")["result"]:
                if script["url"].endswith("/playground/playground.js"):
                    self.taken.append(script["functions"])

    def missed(self, source: str) -> tuple[list[int], list[str]]:
        lines = {}
        offset = 0
        for number, line in enumerate(source.splitlines(keepends=True), 1):
            code = line.lstrip()
            if code and not code.startswith("//"):
                lines[number] = offset + len(line) - len(code)
            offset += len(line)
        ran: set[int] = set()
        calls: Counter[tuple[str, int]] = Counter()
        for functions in self.taken:
            ranges = [r for function in functions for r in function["ranges"]]
            ran.update(number for number, at in lines.items() if count(ranges, at))
            for function in functions:
                name = function["functionName"] or "(anonymous)"
                first = function["ranges"][0]
                calls[name, first["startOffset"]] += first["count"]
        never = [
            f"{name} at line {source.count(chr(10), 0, start) + 1}"
            for (name, start), times in sorted(calls.items(), key=lambda call: call[0][1])
            if not times
        ]
        return sorted(set(lines) - ran), never


def count(ranges: list[dict[str, int]], at: int) -> int:
    holding = [r for r in ranges if r["startOffset"] <= at < r["endOffset"]]
    if not holding:
        return 0
    return min(holding, key=lambda r: r["endOffset"] - r["startOffset"])["count"]


@contextlib.contextmanager
def served(site: Path) -> Iterator[str]:
    with tempfile.TemporaryDirectory() as root:
        (Path(root) / "sqlty").symlink_to(site.resolve(), target_is_directory=True)
        handler = functools.partial(Quiet, directory=root)
        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            yield f"http://127.0.0.1:{server.server_port}/sqlty/playground/"
        finally:
            server.shutdown()


class Quiet(http.server.SimpleHTTPRequestHandler):
    def log_message(self, format: str, *args: object) -> None:
        pass


if __name__ == "__main__":
    main()
