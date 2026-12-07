from __future__ import annotations

import queue
import statistics
import subprocess
import tempfile
import threading
import time
from pathlib import Path

EDITS = 10
DEADLINE_S = 300


class Watch:
    def __init__(self, exe: str, root: Path) -> None:
        self.stderr = tempfile.TemporaryFile()  # noqa: SIM115 (closed in stop)
        self.process = subprocess.Popen(
            [exe, "check", "--watch", "--exit-zero", "--output-format", "json", "."],
            cwd=root,
            stdout=subprocess.PIPE,
            stderr=self.stderr,
            text=True,
        )
        self.documents: queue.Queue[float] = queue.Queue()
        threading.Thread(target=self.read, daemon=True).start()

    def read(self) -> None:
        assert self.process.stdout is not None
        for line in self.process.stdout:
            if line.rstrip() in ("]", "[]"):
                self.documents.put(time.perf_counter())

    def document(self) -> float:
        try:
            return self.documents.get(timeout=DEADLINE_S)
        except queue.Empty:
            self.stderr.seek(0)
            log = self.stderr.read().decode()[-2000:]
            raise RuntimeError(f"sqlty check --watch printed no result:\n{log}") from None

    def stop(self) -> None:
        self.process.kill()
        self.process.wait()
        self.stderr.close()


def measure(exe: str, root: Path, module: Path, schema: Path) -> dict[str, dict[str, float]]:
    watch = Watch(exe, root)
    texts = {path: path.read_text() for path in (module, schema)}
    try:
        watch.document()
        times: dict[str, list[float]] = {"watch_py_edit": [], "watch_schema_edit": []}
        for name, path, comment in (
            ("watch_py_edit", module, "#"),
            ("watch_schema_edit", schema, "--"),
        ):
            for n in range(EDITS):
                time.sleep(0.1)
                start = time.perf_counter()
                path.write_text(f"{texts[path]}\n{comment} edit {n}\n")
                times[name].append(watch.document() - start)
        return {name: {"wall_s": round(statistics.median(run), 4)} for name, run in times.items()}
    finally:
        watch.stop()
        for path, text in texts.items():
            path.write_text(text)
