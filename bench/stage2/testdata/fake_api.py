#!/usr/bin/env python3
"""A stand-in for the Messages API on 127.0.0.1 (no model, no token), for checking that the
installed Claude Code still prints the stream-json events `sandbox.stream_event` reads.

Usage: fake_api.py PORTFILE. It answers the first POST to /v1/messages that offers tools with
529 (Claude Code retries: an `api_retry` event), the next with one `tool_use` of Bash running
`echo onuri-stand-in`, and every later one with a short text. Any other request gets a short
text too. It writes its port to PORTFILE and serves until killed."""
import json
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

STATE = {"tool_calls": 0}


def sse(events):
    out = []
    for e in events:
        out.append(f"event: {e['type']}\ndata: {json.dumps(e)}\n\n")
    return "".join(out).encode()


def message(blocks, stop):
    events = [{"type": "message_start", "message": {
        "id": "msg_stand_in", "type": "message", "role": "assistant", "model": "stand-in", "content": [],
        "stop_reason": None, "stop_sequence": None, "usage": {"input_tokens": 1, "output_tokens": 1}}}]
    for i, (start, delta) in enumerate(blocks):
        events.append({"type": "content_block_start", "index": i, "content_block": start})
        events.append({"type": "content_block_delta", "index": i, "delta": delta})
        events.append({"type": "content_block_stop", "index": i})
    events.append({"type": "message_delta", "delta": {"stop_reason": stop, "stop_sequence": None},
                   "usage": {"output_tokens": 1}})
    events.append({"type": "message_stop"})
    return sse(events)


TEXT = ({"type": "text", "text": ""}, {"type": "text_delta", "text": "done"})
TOOL = ({"type": "tool_use", "id": "toolu_stand_in", "name": "Bash", "input": {}},
        {"type": "input_json_delta", "partial_json": json.dumps({"command": "echo onuri-stand-in",
                                                                "description": "stand-in"})})


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("content-length") or 0))
        try:
            req = json.loads(body or b"{}")
        except ValueError:
            req = {}
        if not self.path.startswith("/v1/messages") or self.path.startswith("/v1/messages/count_tokens"):
            return self.reply(200, "application/json", json.dumps({"input_tokens": 1}).encode())
        main = bool(req.get("tools"))
        if main and STATE["tool_calls"] == 0:
            STATE["tool_calls"] = 1
            return self.reply(529, "application/json", json.dumps(
                {"type": "error", "error": {"type": "overloaded_error", "message": "stand-in overloaded"}}).encode())
        if main and STATE["tool_calls"] == 1:
            STATE["tool_calls"] = 2
            return self.reply(200, "text/event-stream", message([TOOL], "tool_use"))
        return self.reply(200, "text/event-stream", message([TEXT], "end_turn"))

    def do_GET(self):
        self.reply(200, "application/json", b"{}")

    def reply(self, code, ctype, data):
        self.send_response(code)
        self.send_header("content-type", ctype)
        self.send_header("content-length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


if __name__ == "__main__":
    srv = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    with open(sys.argv[1], "w") as f:
        f.write(str(srv.server_address[1]))
    srv.serve_forever()
