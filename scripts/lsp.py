#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.14"
# dependencies = []
# ///
from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shlex
import socket
import socketserver
import subprocess
import sys
import tempfile
import threading
import time
from collections.abc import Callable, Iterator
from concurrent.futures import Future
from dataclasses import dataclass, field
from pathlib import Path
from urllib.parse import quote, unquote, urlparse

ROOT = Path(__file__).resolve().parent.parent
CACHE = Path(os.environ.get("XDG_CACHE_HOME", Path.home() / ".cache")) / "sqlty-lsp"
SOCKET = Path(tempfile.gettempdir()) / (
    f"sqlty-lsp-{hashlib.sha1(f'{ROOT}:{CACHE}'.encode()).hexdigest()[:10]}.sock"
)
IDLE_SECONDS = 4 * 3600
VERSION = Path(__file__).stat().st_mtime_ns
TIMEOUT = 300
MAX_LINES = 120
HOOK_SECONDS = 5
HOOK_LINES = 60
GOPLS = "v0.24.0"

KINDS = (
    "file",
    "module",
    "namespace",
    "package",
    "class",
    "method",
    "property",
    "field",
    "constructor",
    "enum",
    "interface",
    "function",
    "variable",
    "constant",
    "string",
    "number",
    "boolean",
    "array",
    "object",
    "key",
    "null",
    "enum-member",
    "struct",
    "event",
    "operator",
    "type-parameter",
)

RUST_SETTINGS = {
    "cargo": {"targetDir": True},
    "checkOnSave": False,
    "workspace": {"symbol": {"search": {"kind": "all_symbols", "limit": 256}}},
}


def _locked(name: str, lock: str) -> str:
    text = (ROOT / lock).read_text()
    if lock.endswith(".json"):
        return json.loads(text)["packages"][f"node_modules/{name}"]["version"]
    return re.search(rf'name = "{name}"\nversion = "([^"]+)"', text).group(1)


def _missing(command: list[str], cwd: Path) -> bool:
    try:
        return subprocess.run(command, cwd=cwd, capture_output=True).returncode != 0
    except FileNotFoundError:
        return True


def _rust() -> list[str]:
    if _missing(["rust-analyzer", "--version"], ROOT / "rust"):
        subprocess.run(
            ["rustup", "component", "add", "rust-analyzer"], cwd=ROOT / "rust", check=True
        )
    return ["rust-analyzer"]


def _python() -> list[str]:
    return [
        "uvx",
        "--from",
        f"pyright=={_locked('pyright', 'uv.lock')}",
        "pyright-langserver",
        "--stdio",
    ]


def _go() -> list[str]:
    gopls = CACHE / "bin" / "gopls"
    if not gopls.exists():
        env = os.environ | {"GOBIN": str(gopls.parent)}
        subprocess.run(
            ["go", "install", f"golang.org/x/tools/gopls@{GOPLS}"],
            cwd=ROOT / "go",
            env=env,
            check=True,
        )
    return [str(gopls)]


def _typescript() -> list[str]:
    version = _locked("typescript", "editors/vscode/package-lock.json")
    prefix = CACHE / f"typescript-{version}"
    tsc = prefix / "node_modules" / ".bin" / "tsc"
    if not tsc.exists():
        subprocess.run(
            ["npm", "install", "--prefix", str(prefix), "--no-save", f"typescript@{version}"],
            check=True,
        )
    return [str(tsc), "--lsp", "--stdio"]


@dataclass(frozen=True)
class Language:
    name: str
    root: str
    suffixes: tuple[str, ...]
    command: Callable[[], list[str]]
    settings: dict[str, object] = field(default_factory=dict)
    warm: tuple[str, ...] = ()
    ready: str = ""


LANGUAGES = (
    Language("rust", "rust", (".rs",), _rust, {"rust-analyzer": RUST_SETTINGS}, ready="quiescent"),
    Language("python", ".", (".py", ".pyi"), _python, ready="Found \\d+ source files"),
    Language("go", "go", (".go",), _go),
    Language(
        "typescript",
        "editors/vscode",
        (".ts",),
        _typescript,
        warm=("editors/vscode/src/extension.ts",),
    ),
)


def uri(path: Path) -> str:
    return "file://" + quote(str(path))


def path_of(value: str) -> Path:
    return Path(unquote(urlparse(value).path))


def show(path: Path) -> str:
    return str(path.relative_to(ROOT)) if path.is_relative_to(ROOT) else str(path)


def language_of(path: Path) -> Language | None:
    for lang in LANGUAGES:
        if path.suffix in lang.suffixes and path.is_relative_to(ROOT / lang.root):
            return lang
    return None


class Server:
    def __init__(self, lang: Language, log: object) -> None:
        self.lang = lang
        self.root = ROOT / lang.root
        self.proc = subprocess.Popen(
            lang.command(), cwd=self.root, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log
        )
        self.lock = threading.Lock()
        self.pending: dict[int, Future[object]] = {}
        self.counter = 0
        self.ready = threading.Event()
        self.versions: dict[Path, int] = {}
        threading.Thread(target=self._read, daemon=True).start()
        self.request("initialize", self._initialize())
        self.notify("initialized", {})
        if not lang.ready:
            self.ready.set()
        self.mtimes = self._scan()
        for name in lang.warm:
            self.open(ROOT / name)

    def _initialize(self) -> dict[str, object]:
        return {
            "processId": os.getpid(),
            "rootUri": uri(self.root),
            "workspaceFolders": [{"uri": uri(self.root), "name": self.lang.name}],
            "initializationOptions": self.lang.settings.get("rust-analyzer", {}),
            "capabilities": {
                "workspace": {"configuration": True, "workspaceFolders": True, "symbol": {}},
                "textDocument": {
                    "documentSymbol": {"hierarchicalDocumentSymbolSupport": True},
                    "hover": {"contentFormat": ["markdown", "plaintext"]},
                    "definition": {},
                    "references": {},
                    "callHierarchy": {},
                },
                "experimental": {"serverStatusNotification": True},
            },
        }

    def _read(self) -> None:
        stream = self.proc.stdout
        while True:
            length = 0
            while (line := stream.readline()) not in (b"\r\n", b""):
                if line.lower().startswith(b"content-length:"):
                    length = int(line.split(b":")[1])
            if not line:
                with self.lock:
                    pending, self.pending = list(self.pending.values()), {}
                for future in pending:
                    future.set_exception(RuntimeError(f"{self.lang.name} server exited"))
                return
            self._handle(json.loads(stream.read(length)))

    def _handle(self, message: dict[str, object]) -> None:
        if "method" in message and "id" in message:
            result: object = None
            if message["method"] == "workspace/configuration":
                result = [
                    self.lang.settings.get(i.get("section", "")) for i in message["params"]["items"]
                ]
            self._send({"jsonrpc": "2.0", "id": message["id"], "result": result})
        elif "id" in message:
            future = self.pending.pop(message["id"], None)
            if future is None:
                return
            if "error" in message:
                future.set_exception(RuntimeError(message["error"].get("message")))
            else:
                future.set_result(message.get("result"))
        elif message.get("method") == "experimental/serverStatus":
            (self.ready.set if message["params"].get("quiescent") else self.ready.clear)()
        elif message.get("method") == "window/logMessage" and self.lang.ready:
            if re.search(self.lang.ready, message["params"]["message"]):
                self.ready.set()

    def _send(self, message: dict[str, object]) -> None:
        body = json.dumps(message).encode()
        with self.lock:
            self.proc.stdin.write(b"Content-Length: %d\r\n\r\n%s" % (len(body), body))
            self.proc.stdin.flush()

    def request(self, method: str, params: object) -> object:
        future: Future[object] = Future()
        with self.lock:
            self.counter += 1
            ident = self.counter
            self.pending[ident] = future
        self._send({"jsonrpc": "2.0", "id": ident, "method": method, "params": params})
        return future.result(TIMEOUT)

    def notify(self, method: str, params: object) -> None:
        self._send({"jsonrpc": "2.0", "method": method, "params": params})

    def _scan(self) -> dict[Path, float]:
        listed = subprocess.run(
            ["git", "ls-files", "--cached", "--others", "--exclude-standard", "-z", "--", "."],
            cwd=self.root,
            capture_output=True,
            check=True,
        ).stdout.decode()
        paths = (self.root / p for p in listed.split("\0") if p.endswith(self.lang.suffixes))
        return {p: p.stat().st_mtime for p in paths if p.exists()}

    def sync(self) -> None:
        now = self._scan()
        changes = []
        for path in now.keys() | self.mtimes.keys():
            if now.get(path) == self.mtimes.get(path):
                continue
            if path in self.versions and path in now:
                self.versions[path] += 1
                self.notify(
                    "textDocument/didChange",
                    {
                        "textDocument": {"uri": uri(path), "version": self.versions[path]},
                        "contentChanges": [{"text": path.read_text()}],
                    },
                )
            else:
                changes.append(
                    {
                        "uri": uri(path),
                        "type": 3 if path not in now else 1 if path not in self.mtimes else 2,
                    }
                )
        if changes:
            self.notify("workspace/didChangeWatchedFiles", {"changes": changes})
        self.mtimes = now
        if not self.ready.wait(TIMEOUT):
            raise RuntimeError(f"{self.lang.name} server still indexing after {TIMEOUT}s")

    def open(self, path: Path) -> None:
        if path in self.versions:
            return
        self.versions[path] = 1
        self.notify(
            "textDocument/didOpen",
            {
                "textDocument": {
                    "uri": uri(path),
                    "languageId": self.lang.name,
                    "version": 1,
                    "text": path.read_text(),
                }
            },
        )


@dataclass(frozen=True)
class Symbol:
    server: Server
    path: Path
    name: str
    kind: int
    line: int
    character: int
    start: int
    end: int
    container: str = ""

    def title(self) -> str:
        owner = f"{self.container}::" if self.container else ""
        kind = KINDS[self.kind - 1] if self.kind else "at"
        return f"{show(self.path)}:{self.line + 1}  {kind} {owner}{self.name}"

    def position(self) -> dict[str, object]:
        return {
            "textDocument": {"uri": uri(self.path)},
            "position": {"line": self.line, "character": self.character},
        }


class Workspace:
    def __init__(self, log: object) -> None:
        self.log = log
        self.servers: dict[str, Future[Server]] = {}
        self.lock = threading.Lock()

    def server(self, lang: Language) -> Server:
        with self.lock:
            future = self.servers.get(lang.name)
            if future is None or (
                future.done() and (future.exception() or future.result().proc.poll() is not None)
            ):
                future = self.servers[lang.name] = Future()
                threading.Thread(target=self._start, args=(lang, future), daemon=True).start()
        server = future.result(TIMEOUT)
        server.sync()
        return server

    def _start(self, lang: Language, future: Future[Server]) -> None:
        try:
            future.set_result(Server(lang, self.log))
        except Exception as error:
            future.set_exception(error)

    def each(
        self, langs: list[Language], run: Callable[[Server], list[Symbol]]
    ) -> tuple[list[Symbol], list[str]]:
        found: list[Symbol] = []
        errors: list[str] = []

        def one(lang: Language) -> None:
            try:
                found.extend(run(self.server(lang)))
            except Exception as error:
                errors.append(f"{lang.name}: {error}")

        threads = [threading.Thread(target=one, args=(lang,)) for lang in langs]
        for thread in threads:
            thread.start()
        for thread in threads:
            thread.join()
        return found, errors


def _outline(server: Server, path: Path) -> list[dict[str, object]]:
    server.open(path)
    return server.request("textDocument/documentSymbol", {"textDocument": {"uri": uri(path)}}) or []


def _walk(
    nodes: list[dict[str, object]], depth: int = 0, owner: str = ""
) -> Iterator[tuple[int, str, dict[str, object]]]:
    for node in nodes:
        yield depth, owner, node
        yield from _walk(node.get("children", []), depth + 1, node["name"])


def _at(server: Server, path: Path, line: int, name: str = "") -> Symbol | None:
    best = None
    for _, owner, node in _walk(_outline(server, path)):
        whole, focus = node["range"], node.get("selectionRange", node["range"])
        if whole["start"]["line"] <= line <= whole["end"]["line"] and (
            not name or node["name"] == name
        ):
            best = Symbol(
                server,
                path,
                node["name"],
                node["kind"],
                focus["start"]["line"],
                focus["start"]["character"],
                whole["start"]["line"],
                whole["end"]["line"],
                owner,
            )
    return best


def _matches(name: str, qualifier: str, symbol: dict[str, object]) -> bool:
    parts = re.split(r"::|\.", symbol["name"])
    owner = f"{symbol.get('containerName') or ''} {symbol['location']['uri']} {symbol['name']}"
    return parts[-1] == name and all(
        re.search(rf"\b{re.escape(q)}\b", owner) for q in re.split(r"::|\.", qualifier) if q
    )


def _lookup(server: Server, name: str, qualifier: str) -> list[Symbol]:
    found = []
    for item in server.request("workspace/symbol", {"query": name}) or []:
        if not _matches(name, qualifier, item):
            continue
        path = path_of(item["location"]["uri"])
        if not path.is_relative_to(ROOT) or "/.venv/" in str(path) or "/node_modules/" in str(path):
            continue
        line = item["location"]["range"]["start"]["line"]
        symbol = _at(server, path, line, re.split(r"::|\.", item["name"])[-1])
        if symbol and symbol not in found:
            found.append(symbol)
    return found


LOCATION = re.compile(r"^(?P<path>.+?):(?P<line>\d+)(?::(?P<col>\d+|\w+))?$")
IN_FILE = re.compile(r"^(?P<path>[^:]+\.\w+):(?P<name>[A-Za-z_]\w*)$")


def resolve(
    workspace: Workspace, target: str, lang: str | None, cwd: Path
) -> tuple[list[Symbol], list[str]]:
    if match := IN_FILE.match(target):
        path = (cwd / match["path"]).resolve()
        language = language_of(path)
        if language is None:
            return [], [f"no language server for {target}"]
        server = workspace.server(language)
        found = [
            Symbol(
                server,
                path,
                node["name"],
                node["kind"],
                focus["start"]["line"],
                focus["start"]["character"],
                node["range"]["start"]["line"],
                node["range"]["end"]["line"],
                owner,
            )
            for _, owner, node in _walk(_outline(server, path))
            if node["name"] == match["name"]
            and (focus := node.get("selectionRange", node["range"]))
        ]
        return found, [] if found else [f"no {match['name']} in {show(path)}"]
    if match := LOCATION.match(target):
        path = (cwd / match["path"]).resolve()
        language = language_of(path)
        if language is None:
            return [], [f"no language server for {target}"]
        server = workspace.server(language)
        line = int(match["line"]) - 1
        col = match["col"]
        text = path.read_text().splitlines()[line]
        if col and col.isdigit():
            character = int(col) - 1
        elif col:
            found = re.search(rf"\b{re.escape(col)}\b", text)
            if not found:
                return [], [f"{col} not on line {line + 1} of {show(path)}"]
            character = found.start()
        else:
            symbol = _at(server, path, line)
            return ([symbol] if symbol else []), ([] if symbol else [f"no symbol around {target}"])
        return [Symbol(server, path, col, 0, line, character, line, line)], []
    qualifier, _, name = target.rpartition("::") if "::" in target else target.rpartition(".")
    langs = [lang_ for lang_ in LANGUAGES if lang in (None, lang_.name)]
    return workspace.each(langs, lambda server: _lookup(server, name, qualifier))


def _source(symbol: Symbol) -> list[str]:
    lines = symbol.path.read_text().splitlines()
    first = symbol.start
    shown = lines[first : min(symbol.end + 1, first + MAX_LINES)]
    out = [f"{n:>6}  {text}" for n, text in enumerate(shown, first + 1)]
    if symbol.end + 1 > first + MAX_LINES:
        out.append(f"   ... {symbol.end + 1 - first - MAX_LINES} more lines (Read with offset)")
    return out


def _body(symbol: Symbol) -> list[str]:
    return [symbol.title(), *_source(symbol)]


def _locations(server: Server, result: object) -> Iterator[tuple[Path, int, int]]:
    items = result if isinstance(result, list) else [result] if result else []
    for item in items:
        place = item.get("targetSelectionRange") or item.get("range")
        yield (
            path_of(item.get("targetUri") or item["uri"]),
            place["start"]["line"],
            place["start"]["character"],
        )


def _line(path: Path, line: int) -> str:
    try:
        return path.read_text().splitlines()[line].strip()
    except OSError, IndexError:
        return ""


def command_def(symbols: list[Symbol]) -> list[str]:
    out: list[str] = []
    for symbol in symbols:
        if not symbol.kind:
            for path, line, _ in _locations(
                symbol.server, symbol.server.request("textDocument/definition", symbol.position())
            ):
                target = (
                    _at(symbol.server, path, line)
                    if path.suffix in symbol.server.lang.suffixes
                    else None
                )
                out += (
                    _body(target) if target else [f"{show(path)}:{line + 1}  {_line(path, line)}"]
                )
        else:
            out += _body(symbol)
        out.append("")
    return out


def command_refs(symbols: list[Symbol]) -> list[str]:
    out: list[str] = []
    for symbol in symbols:
        params = symbol.position() | {"context": {"includeDeclaration": False}}
        refs = sorted(
            _locations(symbol.server, symbol.server.request("textDocument/references", params))
        )
        out.append(f"{symbol.title()}  ({len(refs)} references)")
        out += [f"{show(path)}:{line + 1}: {_line(path, line)}" for path, line, _ in refs]
        out.append("")
    return out


def _calls(symbols: list[Symbol], direction: str) -> list[str]:
    out: list[str] = []
    key = "from" if direction == "incoming" else "to"
    for symbol in symbols:
        out.append(symbol.title())
        items = symbol.server.request("textDocument/prepareCallHierarchy", symbol.position()) or []
        for item in items:
            calls = symbol.server.request(f"callHierarchy/{direction}Calls", {"item": item}) or []
            for call in sorted(
                calls, key=lambda c: (c[key]["uri"], c[key]["range"]["start"]["line"])
            ):
                other = call[key]
                path = path_of(other["uri"])
                place = (
                    call["fromRanges"][0]["start"]["line"]
                    if call.get("fromRanges")
                    else other["range"]["start"]["line"]
                )
                where = path if direction == "incoming" else symbol.path
                out.append(
                    f"  {show(path)}:{other['selectionRange']['start']['line'] + 1}  "
                    f"{KINDS[other['kind'] - 1]} {other['name']}  (line {place + 1}: {_line(where, place)})"
                )
        out.append("")
    return out


def command_hover(symbols: list[Symbol]) -> list[str]:
    out: list[str] = []
    for symbol in symbols:
        hover = symbol.server.request("textDocument/hover", symbol.position()) or {}
        contents = hover.get("contents", "")
        if isinstance(contents, dict):
            contents = contents.get("value", "")
        elif isinstance(contents, list):
            contents = "\n".join(c if isinstance(c, str) else c.get("value", "") for c in contents)
        out += [symbol.title(), contents.strip(), ""]
    return out


def command_outline(workspace: Workspace, file: str, cwd: Path) -> list[str]:
    path = (cwd / file).resolve()
    language = language_of(path)
    if language is None:
        return [f"no language server for {file}"]
    nodes = _outline(workspace.server(language), path)
    return [
        f"{node['range']['start']['line'] + 1:>6}-{node['range']['end']['line'] + 1:<6}{'  ' * depth}"
        f"{KINDS[node['kind'] - 1]} {node['name']}"
        for depth, _, node in _walk(nodes)
    ]


def command_find(workspace: Workspace, query: str, lang: str | None) -> tuple[list[str], list[str]]:
    langs = [lang_ for lang_ in LANGUAGES if lang in (None, lang_.name)]
    rows: list[tuple[bool, str]] = []

    def run(server: Server) -> list[Symbol]:
        for item in server.request("workspace/symbol", {"query": query}) or []:
            path = path_of(item["location"]["uri"])
            if (
                path.is_relative_to(ROOT)
                and "/.venv/" not in str(path)
                and "/node_modules/" not in str(path)
            ):
                owner = f"{item['containerName']}::" if item.get("containerName") else ""
                rows.append(
                    (
                        item["name"] != query,
                        f"{show(path)}:{item['location']['range']['start']['line'] + 1}  "
                        f"{KINDS[item['kind'] - 1]} {owner}{item['name']}",
                    )
                )
        return []

    _, errors = workspace.each(langs, run)
    return [row for _, row in sorted(rows)[:50]], errors


def handle(workspace: Workspace, argv: list[str], cwd: str) -> tuple[int, str]:
    args = parser().parse_args(argv)
    if args.command == "warm":
        for lang in LANGUAGES:
            threading.Thread(target=workspace.server, args=(lang,), daemon=True).start()
        return 0, ""
    if args.command == "outline":
        out = command_outline(workspace, args.target, Path(cwd))
        return 0, "\n".join(out)
    if args.command == "find":
        out, errors = command_find(workspace, args.target, args.lang)
    else:
        symbols, errors = resolve(workspace, args.target, args.lang, Path(cwd))
        run = {
            "def": command_def,
            "refs": command_refs,
            "callers": lambda s: _calls(s, "incoming"),
            "callees": lambda s: _calls(s, "outgoing"),
            "hover": command_hover,
        }[args.command]
        if not symbols:
            return 1, "\n".join([f"no symbol {args.target}", *(f"error: {e}" for e in errors)])
        out = run(symbols)
    return (0 if out else 1), "\n".join([*out, *(f"error: {e}" for e in errors)]).strip()


def parser() -> argparse.ArgumentParser:
    usage = argparse.ArgumentParser(
        prog="scripts/lsp.py",
        description="Look up code through rust-analyzer, pyright, gopls and tsgo. "
        "TARGET is NAME, Owner::NAME, Owner.NAME, path:NAME, path:line, path:line:col or path:line:NAME.",
    )
    commands = usage.add_subparsers(dest="command", required=True)
    for name, text in (
        ("find", "symbols whose name matches a query"),
        ("def", "definition with its source"),
        ("refs", "references"),
        ("callers", "functions that call it"),
        ("callees", "functions it calls"),
        ("hover", "signature, type and docs"),
        ("outline", "symbols of one file with line ranges"),
    ):
        sub = commands.add_parser(name, help=text)
        sub.add_argument("target")
        sub.add_argument("--lang", choices=[lang.name for lang in LANGUAGES])
    commands.add_parser("warm", help="install and start every server in the background")
    commands.add_parser("stop", help="stop the servers")
    commands.add_parser("hook", help="Claude Code PreToolUse hook: send symbol greps to this tool")
    return usage


class Handler(socketserver.StreamRequestHandler):
    def handle(self) -> None:
        self.server.last = time.monotonic()
        request = json.loads(self.rfile.readline())
        if request["argv"] == ["stop"] or request["version"] != VERSION:
            self.wfile.write(json.dumps({"code": 0, "out": "stopped", "stopped": True}).encode())
            self.wfile.flush()
            os._exit(0)
        try:
            code, out = handle(self.server.workspace, request["argv"], request["cwd"])
        except Exception as error:
            code, out = 1, f"error: {error}"
        self.wfile.write(json.dumps({"code": code, "out": out}).encode())
        self.server.last = time.monotonic()


def serve() -> None:
    CACHE.mkdir(parents=True, exist_ok=True)
    SOCKET.unlink(missing_ok=True)
    log = (CACHE / "servers.log").open("ab")
    with socketserver.ThreadingUnixStreamServer(str(SOCKET), Handler) as server:
        server.workspace = Workspace(log)
        server.last = time.monotonic()
        threading.Thread(target=server.serve_forever, daemon=True).start()
        while time.monotonic() - server.last < IDLE_SECONDS:
            time.sleep(60)
        os._exit(0)


def ask(argv: list[str], timeout: float | None = None, spawn: bool = True) -> tuple[int, str]:
    spawned = restart = False
    for _ in range(300):
        try:
            with socket.socket(socket.AF_UNIX) as client:
                client.settimeout(timeout)
                client.connect(str(SOCKET))
                client.sendall(
                    json.dumps({"argv": argv, "cwd": os.getcwd(), "version": VERSION}).encode()
                    + b"\n"
                )
                reply = json.loads(b"".join(iter(lambda: client.recv(65536), b"")))
            if reply.get("stopped") and argv != ["stop"]:
                SOCKET.unlink(missing_ok=True)
                spawned, restart = False, True
                continue
            return reply["code"], reply["out"]
        except FileNotFoundError, ConnectionRefusedError:
            if argv == ["stop"]:
                return 0, ""
            if not (spawn or restart):
                return 1, ""
            if not spawned:
                spawned = True
                CACHE.mkdir(parents=True, exist_ok=True)
                subprocess.Popen(
                    [sys.executable, __file__, "serve"],
                    cwd=ROOT,
                    start_new_session=True,
                    stdin=subprocess.DEVNULL,
                    stdout=subprocess.DEVNULL,
                    stderr=(CACHE / "daemon.log").open("ab"),
                )
            time.sleep(0.1)
    return 1, "error: language server daemon did not start, see ~/.cache/sqlty-lsp/daemon.log"


def call(argv: list[str]) -> int:
    code, out = ask(argv)
    if out:
        print(out, file=sys.stderr if code else sys.stdout)
    return code


SYMBOL = re.compile(
    r"^(?:\\b|\^)?\s*(?:(?:pub(?:\([^)]*\))?|async|export|unsafe)\s+)*"
    r"(?P<keyword>fn|def|class|struct|enum|trait|impl|type|func|interface|const|static|mod|function)?\s*"
    r"(?:\\s\+|\\s\*)?(?P<name>[A-Za-z_][A-Za-z0-9_]{2,})(?:\\b)?\s*(?:\\\(|\()?$"
)
SOURCE_SUFFIXES = {".rs", ".py", ".pyi", ".go", ".ts", ".js", ".mjs"}
SOURCE_FILTER = re.compile(r"[.{,](rs|py|pyi|go|ts|js|mjs|rust|python)\b")
NOT_SOURCE = {"docs", "adr", "plans", "target", "node_modules", ".venv", ".git"}
KEYWORDS = {"fn", "def", "class", "struct", "enum", "trait", "impl", "type", "func", "interface"}
KEYWORDS |= {
    "const",
    "static",
    "mod",
    "function",
    "pub",
    "async",
    "export",
    "import",
    "from",
    "use",
}
GREPS = {"grep", "egrep", "rg", "ag"}
FILE_OPTIONS = {"-g", "--glob", "-t", "--type", "--include", "--iglob"}
VALUE_OPTIONS = {
    "-A",
    "-B",
    "-C",
    "-m",
    "--max-count",
    "-f",
    "--file",
    "--exclude",
    "--exclude-dir",
    "-T",
    "--type-not",
}


def _source(raw: str, cwd: Path) -> bool:
    if Path(raw).suffix:
        return Path(raw).suffix in SOURCE_SUFFIXES and _source(str(Path(raw).parent), cwd)
    path = (cwd / Path(re.split(r"[*?\[{]", raw, maxsplit=1)[0]).expanduser()).resolve()
    if (
        not path.is_dir()
        or not path.is_relative_to(ROOT)
        or NOT_SOURCE & set(path.relative_to(ROOT).parts)
    ):
        return False
    listed = subprocess.run(
        ["git", "ls-files", "-z", "--", str(path)], cwd=ROOT, capture_output=True
    )
    return any(Path(f).suffix in SOURCE_SUFFIXES for f in listed.stdout.decode().split("\0"))


def _symbol_search(
    pattern: str, paths: list[str], filters: list[str], cwd: Path
) -> tuple[str, str] | None:
    match = SYMBOL.match(pattern.strip())
    if not match or match["name"] in KEYWORDS:
        return None
    if filters and not any(SOURCE_FILTER.search(f) for f in filters):
        return None
    if not any(_source(p, cwd) for p in paths or ["."]):
        return None
    return ("def" if match["keyword"] else "refs"), match["name"]


def _shell_greps(command: str, cwd: Path) -> Iterator[tuple[str, list[str], list[str], Path]]:
    lexer = shlex.shlex(command, posix=True, punctuation_chars=True)
    lexer.whitespace_split = True
    try:
        words = [*lexer, ";"]
    except ValueError:
        return
    segment: list[str] = []
    redirect = piped = False
    for word in words:
        if redirect:
            redirect = False
        elif set(word) <= set(";|&()\n"):
            if segment[:1] == ["cd"] and len(segment) == 2:
                cwd = cwd / Path(segment[1]).expanduser()
            yield from ((*found, cwd) for found in _one_grep(segment, piped))
            segment, piped = [], word == "|"
        elif set(word) <= set("<>&"):
            redirect = True
            if segment and segment[-1].isdigit():
                segment.pop()
        else:
            segment.append(word)


def _one_grep(words: list[str], piped: bool) -> Iterator[tuple[str, list[str], list[str]]]:
    if words[:2] == ["git", "grep"]:
        words, recursive = words[1:], True
    elif words and Path(words[0]).name in GREPS:
        recursive = Path(words[0]).name != "grep" and Path(words[0]).name != "egrep"
    else:
        return
    pattern, paths, filters, takes = None, [], [], ""
    for word in words[1:]:
        if takes:
            if takes == "pattern":
                pattern = word
            elif takes in ("-t", "--type"):
                filters.append(f".{word}")
            elif takes != "skip":
                filters.append(word)
            takes = ""
        elif word in ("-e", "--regexp"):
            takes = "pattern"
        elif word in FILE_OPTIONS:
            takes = word
        elif word in VALUE_OPTIONS:
            takes = "skip"
        elif word.startswith("--") and "=" in word:
            option, value = word.split("=", 1)
            if option in FILE_OPTIONS:
                filters.append(f".{value}" if option == "--type" else value)
        elif word.startswith("-"):
            recursive = (
                recursive or bool(re.match(r"^-[a-zA-Z]*[rR]", word)) or word == "--recursive"
            )
        elif pattern is None:
            pattern = word
        else:
            paths.append(word)
    if pattern and (paths or (recursive and not piped)):
        yield pattern, paths, filters


def hook() -> int:
    event = json.load(sys.stdin)
    tool, given = event.get("tool_name"), event.get("tool_input", {})
    cwd = Path(event.get("cwd") or os.getcwd())
    if tool == "Grep":
        path = given.get("path") or ""
        filters = [f for f in (given.get("glob"), given.get("type") and f".{given['type']}") if f]
        searches = [(given.get("pattern", ""), [path] if path else [], filters, cwd)]
    elif tool == "Bash":
        searches = list(_shell_greps(given.get("command", ""), cwd))
    else:
        return 0
    lookups = [found for search in searches if (found := _symbol_search(*search))]
    seen = CACHE / "hook" / f"{event.get('session_id', 'none')}.json"
    asked = set(json.loads(seen.read_text())) if seen.exists() else set()
    fresh = [(command, name) for command, name in lookups if name not in asked]
    if not fresh:
        return 0
    seen.parent.mkdir(parents=True, exist_ok=True)
    seen.write_text(json.dumps(sorted(asked | {name for _, name in fresh})))
    command, name = fresh[0]
    try:
        code, out = ask([command, name], timeout=HOOK_SECONDS, spawn=False)
    except OSError:
        code, out = 1, ""
    lines = out.splitlines()
    if out.startswith("no symbol"):
        return 0
    if code == 0 and lines:
        shown = "\n".join(lines[:HOOK_LINES])
        more = f"\n... {len(lines) - HOOK_LINES} more lines" if len(lines) > HOOK_LINES else ""
        reason = f"`scripts/lsp.py {command} {name}` answered this symbol search instead of grep:\n{shown}{more}"
    else:
        reason = (
            f"Look up `{name}` with `scripts/lsp.py def|refs|callers {name}` instead of grep"
            " (AGENTS.md#code-lookup)."
        )
    reason += "\nRun the same search again if you need text matches (strings, comments, docs)."
    json.dump(
        {
            "hookSpecificOutput": {
                "hookEventName": "PreToolUse",
                "permissionDecision": "deny",
                "permissionDecisionReason": reason,
            }
        },
        sys.stdout,
    )
    return 0


def main() -> int:
    argv = sys.argv[1:]
    if argv == ["serve"]:
        serve()
    if argv == ["hook"]:
        return hook()
    parser().parse_args(argv)
    return call(argv)


if __name__ == "__main__":
    sys.exit(main())
