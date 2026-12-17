"""JSON-lines sidecar entry point."""

from __future__ import annotations

import argparse
import json
import os
import sys
import traceback

from .server import ScraperServer


def main() -> int:
    parser = argparse.ArgumentParser(prog="hungry_scraper")
    parser.add_argument("--headless", default=os.environ.get("HUNGRY_HEADLESS", "1"))
    args = parser.parse_args()
    headless = str(args.headless).strip().lower() not in ("0", "false", "no", "off")

    server = ScraperServer(headless=headless)
    try:
        for raw_line in sys.stdin:
            line = raw_line.strip()
            if not line:
                continue
            request_id = None
            try:
                request = json.loads(line)
                request_id = request.get("id")
                action = request.get("action")
                params = request.get("params") or {}
                if action == "shutdown":
                    print(json.dumps({"id": request_id, "ok": True, "data": {"bye": True}}), flush=True)
                    break
                data = server.handle(action, params)
                response = {"id": request_id, "ok": True, "data": data}
            except Exception as exc:
                traceback.print_exc(file=sys.stderr)
                response = {
                    "id": request_id,
                    "ok": False,
                    "error": f"{type(exc).__name__}: {exc}",
                }
            print(json.dumps(response, ensure_ascii=False), flush=True)
    finally:
        server.close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
