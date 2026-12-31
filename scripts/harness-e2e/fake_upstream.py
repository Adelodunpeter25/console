#!/usr/bin/env python3
"""Fake OpenCode upstream for server-only harness runs.

Serves /models and /chat/completions, records every chat request body to
FAKE_LOG (one JSON object per line) and answers with a fixed reply. Token usage
is derived from the request size, so prompt growth and cache behaviour are
deterministic and cost nothing. POST /__ctl {"delay": seconds} slows replies so a
run can be kept active, and {"code": "..."} makes the next reply to a request that
offers the code tool run that script.
"""
import gzip
import json
import os
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

LOG = os.environ.get("FAKE_LOG", "fake_requests.jsonl")
state = {"delay": 0.0, "seen": 0, "code": None}


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def _json(self, code, obj):
        raw = json.dumps(obj).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)

    def do_GET(self):
        if self.path.endswith("/models"):
            return self._json(200, {"data": [{"id": "fake-model"}, {"id": "minimax-m4"}]})
        self._json(404, {})

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        if self.headers.get("Content-Encoding") == "gzip":
            body = gzip.decompress(body)
        if self.path == "/__ctl":
            state.update(json.loads(body))
            return self._json(200, state)
        if not self.path.endswith("/chat/completions"):
            return self._json(404, {})
        req = json.loads(body)
        with open(LOG, "a") as f:
            f.write(json.dumps({"t": time.time(), "body": req}) + "\n")
        time.sleep(state["delay"])
        prompt = max(1, len(body) // 4)
        # Everything but the newest message counts as cached, like a warm prefix.
        cached = int(prompt * 0.95)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        delta = {"content": "ok"}
        if state["code"] and any(t.get("function", {}).get("name") == "code" for t in req.get("tools") or []):
            script, state["code"] = state["code"], None
            delta = {"tool_calls": [{"index": 0, "id": f"call_{time.time_ns()}", "type": "function", "function": {
                "name": "code", "arguments": json.dumps({"code": script})}}]}
        chunks = [
            {"choices": [{"delta": delta}]},
            {"choices": [], "usage": {
                "prompt_tokens": prompt, "completion_tokens": 2, "total_tokens": prompt + 2,
                "prompt_tokens_details": {"cached_tokens": cached}}},
        ]
        for c in chunks:
            self.wfile.write(("data: " + json.dumps(c) + "\n\n").encode())
        self.wfile.write(b"data: [DONE]\n\n")


if __name__ == "__main__":
    ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), Handler).serve_forever()
