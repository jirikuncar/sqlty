import argparse
import http.client
import json
import os
import random
import socket
import statistics
import subprocess
import time
from pathlib import Path

HERE = Path(__file__).parent
DSN = os.environ.get("DATABASE_URL", "postgresql://postgres@127.0.0.1:54331/crud")
PORT = 8090
SEEDED = 1000
TICK = os.sysconf("SC_CLK_TCK")

APPS = {
    "python": {
        "sqlty + psycopg": ["uv", "run", "-q", "--python", "3.14", "app_sqlty.py"],
        "SQLAlchemy": ["uv", "run", "-q", "--python", "3.14", "app_sqlalchemy.py"],
        "SQLModel": ["uv", "run", "-q", "--python", "3.14", "app_sqlmodel.py"],
    },
    "typescript": {
        "sqlty + postgres.js": ["node", "app_sqlty.ts"],
        "Prisma": ["node", "app_prisma.ts"],
        "TypeORM": ["node", "app_typeorm.ts"],
        "Drizzle": ["node", "app_drizzle.ts"],
    },
    "go": {
        "sqlty + pgx": ["bin/sqlty"],
        "GORM": ["bin/gorm"],
        "ent": ["bin/ent"],
    },
}


def cpu_seconds(pids: list[int]) -> float:
    ticks = 0
    for pid in pids:
        try:
            fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
        except FileNotFoundError:
            continue
        ticks += int(fields[11]) + int(fields[12])
    return ticks / TICK


def leaf(pid: int) -> int:
    while children := [
        child
        for task in Path(f"/proc/{pid}/task").iterdir()
        for child in (task / "children").read_text().split()
    ]:
        pid = int(children[0])
    return pid


def rss_mib(pid: int) -> float:
    status = Path(f"/proc/{pid}/status").read_text()
    kib = next(line.split()[1] for line in status.splitlines() if line.startswith("VmRSS:"))
    return int(kib) / 1024


def postgres_pids() -> list[int]:
    return [int(pid) for pid in subprocess.check_output(["pgrep", "-x", "postgres"]).split()]


def reset() -> None:
    subprocess.run(
        [
            "psql",
            "-q",
            DSN,
            "-c",
            "TRUNCATE users RESTART IDENTITY",
            "-c",
            f"INSERT INTO users (email, name) SELECT 'seed' || i || '@example.com', 'Seed ' || i "
            f"FROM generate_series(1, {SEEDED}) i",
        ],
        check=True,
    )


def wait_for_port() -> None:
    for _ in range(1200):
        try:
            socket.create_connection(("127.0.0.1", PORT), timeout=0.1).close()
            return
        except OSError:
            time.sleep(0.05)
    raise TimeoutError(PORT)


def load(requests: int, rng: random.Random, latencies: list[float]) -> None:
    conn = http.client.HTTPConnection("127.0.0.1", PORT)
    for i in range(requests):
        start = time.perf_counter()
        if i % 2:
            conn.request("GET", f"/users/{rng.randint(1, SEEDED)}")
            expected = 200
        else:
            body = json.dumps({"email": f"{rng.getrandbits(64):x}@example.com", "name": "Ada"})
            conn.request("POST", "/users", body, {"Content-Type": "application/json"})
            expected = 201
        response = conn.getresponse()
        response.read()
        latencies.append(time.perf_counter() - start)
        if response.status != expected:
            raise RuntimeError(f"{response.status} from request {i}")
    conn.close()


def run(language: str, command: list[str], warmup: int, requests: int) -> dict[str, float]:
    reset()
    env = {**os.environ, "DATABASE_URL": DSN}
    server = subprocess.Popen([*command, str(PORT)], cwd=HERE / language, env=env)
    try:
        wait_for_port()
        pid = leaf(server.pid)
        rng = random.Random(0)
        load(warmup, rng, [])
        db = postgres_pids()
        app_before, db_before = cpu_seconds([pid]), cpu_seconds(db)
        latencies: list[float] = []
        start = time.perf_counter()
        load(requests, rng, latencies)
        wall = time.perf_counter() - start
        app_cpu, db_cpu = cpu_seconds([pid]) - app_before, cpu_seconds(db) - db_before
        return {
            "app_cpu_us": app_cpu / requests * 1e6,
            "db_cpu_us": db_cpu / requests * 1e6,
            "rss_mib": rss_mib(pid),
            "p50_us": statistics.median(latencies) * 1e6,
            "rps": requests / wall,
        }
    finally:
        server.terminate()
        server.wait()


def main() -> None:
    parser = argparse.ArgumentParser(description="Median CPU, memory and latency per CRUD app")
    parser.add_argument("languages", nargs="*", default=list(APPS))
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--warmup", type=int, default=2000)
    parser.add_argument("--requests", type=int, default=10000)
    args = parser.parse_args()
    path = HERE / "results.json"
    results = json.loads(path.read_text()) if path.exists() else {}
    for language in args.languages:
        for name, command in APPS[language].items():
            runs = [run(language, command, args.warmup, args.requests) for _ in range(args.runs)]
            median = {key: round(statistics.median(r[key] for r in runs), 1) for key in runs[0]}
            results[f"{language}: {name}"] = median
            print(f"{language:6} {name:22}", "  ".join(f"{k} {v:8.1f}" for k, v in median.items()))
    path.write_text(json.dumps(results, indent=2) + "\n")


if __name__ == "__main__":
    main()
