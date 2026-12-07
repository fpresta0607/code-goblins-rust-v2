#!/usr/bin/env python3
"""Exercise the actual dependency-free phone UI against an isolated API fixture.

Requires Python Playwright and Chromium. This does not run the Rust gateway or
qualify HTTPS, device pairing cryptography, iOS installation, or live tasks.
"""
import json
import mimetypes
import os
from pathlib import Path
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from threading import Thread

from playwright.sync_api import sync_playwright, expect

ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / "crates/goblinsd/src/mobile_assets"
FIXTURE = {"paired": False, "revoked": False, "answer": None, "answers": 0}
QUESTION = {"project_id": "alpha", "id": "choice", "prompt": "Approve <script>not HTML</script>?",
            "choices": ["Proceed", "Wait"], "recommended": 0}


class FixtureHandler(BaseHTTPRequestHandler):
    def log_message(self, *_args):
        pass

    def reply(self, value, status=200):
        data = json.dumps(value).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        if self.path == "/api/status":
            if not FIXTURE["paired"] or FIXTURE["revoked"]:
                return self.reply({"error": "Unpaired"}, 401)
            return self.reply({"device": {"label": "Test phone"},
                               "projects": [{"id": "alpha", "name": "Alpha"}],
                               "tasks": [{"project_id": "alpha", "title": "Private task", "state": "planning"}],
                               "questions": [{**QUESTION, "answer": FIXTURE["answer"]}]})
        files = {"/": ASSETS / "index.html", **{f"/{name}": ASSETS / name for name in ("app.js", "app.css", "manifest.webmanifest", "sw.js")},
                 "/icon.png": ROOT / "apps/web/src/assets/goblin-app.png"}
        file = files.get(self.path)
        if file is None:
            return self.reply({"error": "Not found"}, 404)
        self.send_response(200)
        self.send_header("Content-Type", mimetypes.guess_type(file.name)[0] or "application/octet-stream")
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(file.read_bytes())

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))))
        if self.path == "/api/pair" and body.get("code") == "a" * 64 and not FIXTURE["paired"]:
            FIXTURE["paired"] = True
            return self.reply({"device": {"label": "Test phone"}})
        if self.path.endswith("/answer") and FIXTURE["paired"] and not FIXTURE["revoked"] and FIXTURE["answer"] is None:
            FIXTURE["answer"] = body
            FIXTURE["answers"] += 1
            return self.reply({"recorded": True})
        if self.path == "/api/logout":
            FIXTURE["revoked"] = True
            return self.reply(True)
        return self.reply({"error": "Rejected"}, 409)


def main():
    server = ThreadingHTTPServer(("127.0.0.1", 0), FixtureHandler)
    thread = Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        with sync_playwright() as p:
            options = {"headless": True, "args": ["--no-sandbox"]}
            if os.environ.get("CHROMIUM_EXECUTABLE"):
                options["executable_path"] = os.environ["CHROMIUM_EXECUTABLE"]
            browser = p.chromium.launch(**options)
            context = browser.new_context(viewport={"width": 390, "height": 844}, is_mobile=True, has_touch=True)
            page = context.new_page()
            page.on("dialog", lambda d: d.accept())
            page.goto(f"http://127.0.0.1:{server.server_address[1]}/")
            expect(page.get_by_text("Device is not paired")).to_be_visible()
            page.get_by_label("Pairing code").fill("a" * 64)
            page.get_by_role("button", name="Pair securely").click()
            expect(page.get_by_text("Private task")).to_be_visible()
            expect(page.get_by_text(QUESTION["prompt"], exact=True)).to_be_visible()
            page.get_by_role("button", name="Proceed (recommended)").click()
            expect(page.get_by_text("No pending owner questions", exact=False)).to_be_visible()
            assert FIXTURE["answers"] == 1 and FIXTURE["answer"] == {"kind": "choice", "index": 0}
            # Static shell only: no API cache entries or persistent credentials.
            page.evaluate("navigator.serviceWorker.ready")
            cached = page.evaluate("async () => (await Promise.all((await caches.keys()).map(async k => (await (await caches.open(k)).keys()).map(r=>r.url)))).flat()")
            assert cached and all("/api/" not in url for url in cached), cached
            assert page.evaluate("localStorage.length + sessionStorage.length") == 0
            # Revocation and offline state remove the previously displayed data.
            FIXTURE["revoked"] = True
            page.get_by_role("button", name="Refresh").click()
            expect(page.get_by_text("Device is not paired")).to_be_visible()
            expect(page.get_by_text("Private task")).to_have_count(0)
            FIXTURE["revoked"] = False
            page.reload()
            expect(page.get_by_text("Private task")).to_be_visible()
            context.set_offline(True)
            expect(page.get_by_text("Offline", exact=True)).to_be_visible()
            expect(page.get_by_text("Private task")).to_have_count(0)
            context.set_offline(False)
            expect(page.get_by_text("Private task")).to_be_visible()
            assert page.evaluate("document.documentElement.scrollWidth <= window.innerWidth")
            browser.close()
        print("Mobile browser fixture passed: pairing UI, decision, static-only cache, revocation, offline/online, narrow viewport")
    finally:
        server.shutdown()
        server.server_close()


if __name__ == "__main__":
    main()
