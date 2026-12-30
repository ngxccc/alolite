"""
Lightweight mitmproxy addon for full-app AloLite protocol capture.

Usage:
    CAPTURE_OUT=temp/protocol-capture.jsonl \
    mitmdump -q -s scripts/protocol-harness/mitm_capture.py

Optional environment variables:
    CAPTURE_OUT     Output JSONL path (default: temp/protocol-capture.jsonl)
    CAPTURE_FILTER  Case-insensitive path regex (default: /api/)

Strips Cookie, Authorization, and Set-Cookie headers in memory by omitting all
request/response headers from the JSONL output. Feed the output into
`bun run harness:decode` for offline decryption, redaction, and schema export.
"""

import base64
import datetime
import json
import os
import re

from mitmproxy import http

HOST_RE = re.compile(r"(?:^|\.)(?:zalo\.me|zaloapp\.com)$", re.IGNORECASE)
PATH_FILTER_RE = re.compile(
    os.environ.get("CAPTURE_FILTER", r"/api/"),
    re.IGNORECASE,
)
OUT_PATH = os.environ.get(
    "CAPTURE_OUT",
    "temp/protocol-capture.jsonl",
)


def _now_iso() -> str:
    return datetime.datetime.now(datetime.timezone.utc).isoformat()


def _write_record(record: dict) -> None:
    os.makedirs(os.path.dirname(OUT_PATH) or ".", exist_ok=True)
    with open(OUT_PATH, "a", encoding="utf-8") as fh:
        fh.write(json.dumps(record, ensure_ascii=False) + "\n")


class ProtocolCaptureAddon:
    def response(self, flow: http.HTTPFlow) -> None:
        host = flow.request.pretty_host
        if not HOST_RE.search(host):
            return
        path = flow.request.path.split("?", 1)[0]
        if not PATH_FILTER_RE.search(path):
            return

        query = flow.request.path.split("?", 1)[1] if "?" in flow.request.path else ""
        req_body = flow.request.get_text(strict=False) or ""
        resp_body = flow.response.get_text(strict=False) if flow.response else ""

        _write_record(
            {
                "ts": _now_iso(),
                "kind": "http",
                "method": flow.request.method,
                "url": f"{flow.request.scheme}://{host}{path}",
                "query": query,
                "body": req_body,
                "status": flow.response.status_code if flow.response else None,
                "response_body": resp_body,
            }
        )

    def websocket_message(self, flow: http.HTTPFlow) -> None:
        host = flow.request.pretty_host
        if not HOST_RE.search(host) or not flow.websocket or not flow.websocket.messages:
            return

        msg = flow.websocket.messages[-1]
        is_binary = not msg.is_text
        data = (
            base64.b64encode(msg.content).decode("ascii")
            if is_binary
            else msg.content.decode("utf-8", errors="replace")
        )
        _write_record(
            {
                "ts": _now_iso(),
                "kind": "ws",
                "url": f"wss://{host}{flow.request.path.split('?', 1)[0]}",
                "direction": "send" if msg.from_client else "receive",
                "is_binary": is_binary,
                "data": data,
            }
        )


addons = [ProtocolCaptureAddon()]
