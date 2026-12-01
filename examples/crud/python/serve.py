import datetime
import json
import os
import sys
from collections.abc import Callable, Mapping
from http.server import BaseHTTPRequestHandler, HTTPServer
from typing import Any

DSN = os.environ.get("DATABASE_URL", "postgresql://postgres@127.0.0.1:54331/crud")

type Row = Mapping[str, Any]


def as_json(value: datetime.datetime) -> str:
    return value.isoformat()


def serve(
    get_user: Callable[[int], Row | None], add_user: Callable[[str, str | None], Row | None]
) -> None:
    class Users(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"
        disable_nagle_algorithm = True

        def do_GET(self) -> None:
            user = get_user(int(self.path.removeprefix("/users/")))
            self.reply(200 if user else 404, user)

        def do_POST(self) -> None:
            body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            self.reply(201, add_user(body["email"], body.get("name")))

        def reply(self, status: int, body: Row | None) -> None:
            data = json.dumps(body, default=as_json).encode()
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def log_message(self, format: str, *args: Any) -> None:
            pass

    HTTPServer(("127.0.0.1", int(sys.argv[1])), Users).serve_forever()
