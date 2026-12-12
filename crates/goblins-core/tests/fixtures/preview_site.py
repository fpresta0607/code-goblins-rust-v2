#!/usr/bin/python3
import base64
import hashlib
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

title, initial, log = sys.argv[1:]
updates = threading.Event()


def marker():
    path = Path("notes.txt")
    return path.read_text().strip() if path.exists() else initial


class Site(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/live":
            key = self.headers["Sec-WebSocket-Key"] + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
            self.protocol_version = "HTTP/1.1"
            self.send_response(101)
            self.send_header("Upgrade", "websocket")
            self.send_header("Connection", "Upgrade")
            self.send_header("Sec-WebSocket-Accept", base64.b64encode(hashlib.sha1(key.encode()).digest()).decode())
            self.end_headers()
            if updates.wait(120):
                data = marker().encode()
                self.wfile.write(bytes([129, len(data)]) + data)
                self.connection.settimeout(120)
                self.rfile.read(1)
            self.close_connection = True
            return
        if self.path != "/":
            self.send_error(404)
            return
        with open(log, "a") as loads:
            loads.write(marker() + "\n")
        script = ""
        if initial == "blue":
            script = """
            <script>
              if (innerWidth > 640) {
                document.body.style.background = "white";
                const socket = new WebSocket("ws://" + location.host + "/live");
                socket.onopen = () => document.body.style.background = "blue";
                socket.onmessage = event => document.body.style.background = event.data;
              }
            </script>"""
        body = f"""<!doctype html><title>{title}</title><body style="background:{marker()}"><h1>{title}</h1>{script}""".encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *args):
        pass


server = ThreadingHTTPServer(("127.0.0.1", 0), Site)
threading.Thread(target=server.serve_forever, daemon=True).start()
print(server.server_port, flush=True)
for line in sys.stdin:
    updates.set()
