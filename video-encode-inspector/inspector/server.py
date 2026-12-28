"""The web server that the window shows. It answers only to this computer, and only to its own page."""

import json
import re
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlsplit

from . import frames
from .log import log
from .tools import ROOT, Cancelled, Problem

QUIET = {"job", "encoders_stamp", "save_settings", "log"}         # asked all the time, or logged elsewhere
TYPES = {".html": "text/html; charset=utf-8", ".css": "text/css", ".js": "text/javascript", ".svg": "image/svg+xml", ".woff2": "font/woff2"}


def serve(session, port=0):
    """Starts the server in a thread and gives its address."""
    pages = ROOT / "ui"

    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def ours(self):
            """Other web pages can reach a local server too, so requests must come from our own page."""
            host = f"127.0.0.1:{self.server.server_port}"
            return self.headers.get("Host") == host and self.headers.get("Origin", f"http://{host}") == f"http://{host}"

        def answer(self, body, kind="application/json", code=200, keep=False):
            self.send_response(code)
            self.send_header("Content-Type", kind)
            self.send_header("Content-Length", str(memoryview(body).nbytes))
            self.send_header("Cache-Control", "max-age=86400" if keep else "no-store")
            self.send_header("X-Content-Type-Options", "nosniff")
            self.end_headers()
            self.wfile.write(body)

        def do_POST(self):
            body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
            if not self.ours() or self.path != "/call":
                return self.answer(b"{}", code=403)
            name, start = "?", time.perf_counter()
            try:
                request = json.loads(body)
                name = str(request["name"])
                if name not in QUIET:
                    log.info("%s %s", name, json.dumps(request["args"], ensure_ascii=False)[:400])
                call = getattr(session, "do_" + request["name"], None)
                if not call:
                    raise Problem(f"Unknown request {request['name']}")
                value = call(*request["args"])
            except Cancelled:
                value = {"cancelled": True}
            except Problem as e:
                log.info("%s: problem: %s", name, e)
                value = {"error": str(e)}
            except Exception as e:
                log.exception("%s failed", name)
                value = {"error": f"{type(e).__name__}: {e}"}
            if (seconds := time.perf_counter() - start) > 1:
                log.info("%s took %.1f s", name, seconds)
            self.answer(json.dumps(value).encode())

        def do_GET(self):
            url = urlsplit(self.path)
            if not self.ours():
                return self.answer(b"", code=403)
            try:
                asked = {k: v[0] for k, v in parse_qs(url.query, keep_blank_values=True).items()}
                if found := re.fullmatch(r"/pixels/(\w+)-(\d+)", url.path):
                    if "quick" not in asked:                 # playing asks for every frame
                        log.info("picture %s frame %s", found[1], found[2])
                    return self.answer(session.picture(found[1], int(found[2]), quick="quick" in asked).data, "application/octet-stream")
                if found := re.fullmatch(r"/thumb/(\w+)-(\d+)", url.path):
                    return self.answer(frames.bmp(session.picture(found[1], int(found[2]), 108)), "image/bmp", keep=True)
                if url.path == "/film":
                    return self.answer(frames.bmp(session.film(float(asked["t"]), 160, False)), "image/bmp", keep=True)
                if url.path.startswith("/pixels/video@"):
                    return self.answer(session.film(float(url.path[14:]), None, True).tobytes(), "application/octet-stream")
            except (Problem, IndexError, ValueError, KeyError, OSError) as e:
                log.info("%s: %s: %s", self.path, type(e).__name__, e)
                return self.answer(str(e).encode(), "text/plain; charset=utf-8", 404)
            except Exception as e:
                log.exception("%s failed", self.path)
                return self.answer(str(e).encode(), "text/plain; charset=utf-8", 500)
            path = (pages / (url.path.lstrip("/") or "index.html")).resolve()
            if path.is_relative_to(pages.resolve()) and path.is_file() and path.suffix in TYPES:
                return self.answer(path.read_bytes(), TYPES[path.suffix])
            self.answer(b"", code=404)

        def log_message(self, *_):
            pass

        def handle(self):
            try:
                super().handle()
            except ConnectionError:              # the page was closed or loaded again
                pass

    server = ThreadingHTTPServer(("127.0.0.1", port), Handler)
    server.daemon_threads = True
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server
