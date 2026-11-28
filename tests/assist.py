"""Check range isolation and checkpoint recovery using a local chat-completions server."""
import json
import subprocess
import sys
import tempfile
from collections import deque
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from threading import Thread


def main(mdxl):
    replies = deque([
        {"action": "write_range", "cells": [{"cell": "A2", "value": "東京"}], "memo": "checked"},
        {"action": "write_range", "cells": [{"cell": "C2", "value": "forbidden"}]},
        {"action": "write_range", "cells": [{"cell": "B2", "value": "overwrite"}]},
        {"action": "read_range", "range": "A2", "memo": "checked"},
        {"action": "finish", "memo": "完了"},
    ])
    requests = []

    class Chat(BaseHTTPRequestHandler):
        def do_POST(self):
            assert self.path == "/v1/chat/completions"
            request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            assert request["model"] == "local-test"
            requests.append(json.loads(request["messages"][-1]["content"]))
            content = json.dumps(replies.popleft(), ensure_ascii=False)
            data = json.dumps({"choices": [{"message": {"content": content}}]}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def log_message(self, *args):
            pass

    with HTTPServer(("127.0.0.1", 0), Chat) as server, tempfile.TemporaryDirectory() as directory:
        worker = Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            src = Path(directory, "source.md")
            out = Path(directory, "converted.md")
            src.write_text("| Place | Count | Confidential |\n|---|---|---|\n| ? | `=1+1` | PRIVATE-SENTINEL |\n")
            args = [mdxl, "assist", src, out, "--range", "A2:B2", "--model", "local-test",
                    "--endpoint", f"http://127.0.0.1:{server.server_port}/v1"]
            first = subprocess.run(args, capture_output=True, text=True, timeout=20)
            assert first.returncode != 0 and "unselected" in first.stderr, first
            assert "checked" in out.read_text() and "forbidden" not in out.read_text()
            src.rename(src.with_suffix(".moved"))
            rejected = subprocess.run(args, capture_output=True, text=True, timeout=20)
            assert rejected.returncode != 0 and "formula" in rejected.stderr, rejected
            subprocess.run(args, check=True, timeout=20)
            subprocess.run(args, check=True, timeout=20)
            assert len(requests) == 5 and not replies
            assert requests[2]["memo"] == "checked"
            assert requests[4]["cells"] == [["A2", "東京"]]
            assert "PRIVATE-SENTINEL" not in json.dumps(requests)
            result = subprocess.check_output([mdxl, "get", out, "A2", "B2", "C2"], text=True)
            assert result.splitlines() == ["東京", "2", "PRIVATE-SENTINEL"], result
        finally:
            server.shutdown()
            worker.join()
    print("Local assist passed: bounded requests, rejected write, persisted progress, offline resume")


if __name__ == "__main__":
    main(sys.argv[1])
