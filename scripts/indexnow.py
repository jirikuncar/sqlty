from __future__ import annotations

import html
import json
import re
import sys
import urllib.parse
import urllib.request
from pathlib import Path

KEY = "bba173389a94a66b93836389b2a0d9b0"
ENDPOINT = "https://api.indexnow.org/indexnow"


def entries(xml: str) -> dict[str, str]:
    pairs = re.findall(r"<loc>([^<]*)</loc>\s*(?:<lastmod>([^<]*)</lastmod>)?", xml)
    return {html.unescape(url): date for url, date in pairs}


def changed(old: str, new: str) -> list[str]:
    before, after = entries(old), entries(new)
    return [url for url, date in after.items() if before.get(url) != date] + [
        url for url in before if url not in after
    ]


def submit(urls: list[str]) -> int:
    host = urllib.parse.urlsplit(urls[0]).netloc
    body = json.dumps({"host": host, "key": KEY, "urlList": urls}).encode()
    request = urllib.request.Request(
        ENDPOINT, body, {"Content-Type": "application/json; charset=utf-8"}
    )
    with urllib.request.urlopen(request, timeout=30) as response:
        return response.status


def main() -> None:
    match sys.argv[1:]:
        case ["changed", live, built]:
            with urllib.request.urlopen(live, timeout=30) as response:
                old = response.read().decode()
            print("\n".join(changed(old, Path(built).read_text())))
        case ["submit"]:
            if urls := sys.stdin.read().split():
                print(f"IndexNow: {submit(urls)} for {len(urls)} URLs")
        case _:
            sys.exit("usage: indexnow.py changed LIVE_SITEMAP_URL BUILT_SITEMAP | submit < URLS")


if __name__ == "__main__":
    main()
