#!/usr/bin/env python3
"""A stand-in for the core in the thin path test: it hands the agent a list written by hand and serves the
store files from a folder, as the core does. Usage: fake-core.py LIST.json STORE_DIR PORT"""
import http.server, json, os, sys

LIST, STORE, PORT = sys.argv[1], sys.argv[2], int(sys.argv[3])


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, fmt, *args):
        if not self.path.startswith("/api/agent/sync"):
            sys.stderr.write("fake-core: " + fmt % args + "\n")

    def reply(self, code, body, ctype="application/json"):
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        if self.path != "/api/agent/sync":
            return self.reply(404, b'{"error": "no such route"}')
        report = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        with open("/root/test/last-report.json", "w") as f:
            json.dump(report, f, indent=1)
        lst = json.load(open(LIST))
        answer = {"requests": []}
        if report["list"] < lst["version"]:
            answer["list"] = lst
        self.reply(200, json.dumps(answer).encode())

    def do_GET(self):
        sha = self.path.rsplit("/", 1)[-1]
        path = os.path.join(STORE, sha)
        if not self.path.startswith("/api/agent/store/") or not os.path.isfile(path):
            return self.reply(404, b'{"error": "no such file"}')
        data = open(path, "rb").read()
        self.reply(200, data, "application/octet-stream")


http.server.ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
