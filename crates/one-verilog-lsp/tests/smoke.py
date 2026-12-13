#!/usr/bin/env python3
"""JSON-RPC smoke test for bsv-lsp. Run: python3 tests/smoke.py."""
import json
import os
import subprocess
import sys
import time

BIN = os.environ.get("BSV_LSP", os.path.join(os.path.dirname(__file__), "..", "..", "..", "target", "debug", "bsv-lsp"))

class Client:
    def __init__(self, binary=BIN):
        self.proc = subprocess.Popen([binary], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        self.next_id = 0

    def send(self, method, params=None, request=True):
        msg = {"jsonrpc": "2.0", "method": method}
        if params is not None:
            msg["params"] = params
        if request:
            self.next_id += 1
            msg["id"] = self.next_id
        self.write(msg)
        return self.next_id if request else None

    def write(self, msg):
        data = json.dumps(msg).encode()
        self.proc.stdin.write(b"Content-Length: %d\r\n\r\n" % len(data) + data)
        self.proc.stdin.flush()

    def read(self):
        headers = {}
        while True:
            line = self.proc.stdout.readline()
            if not line:
                raise RuntimeError("server closed stdout")
            line = line.strip()
            if not line:
                break
            key, value = line.decode().split(":", 1)
            headers[key.lower()] = value.strip()
        return json.loads(self.proc.stdout.read(int(headers["content-length"])))

    def wait(self, request_id):
        while True:
            msg = self.read()
            if msg.get("id") == request_id:
                return msg

    def close(self):
        try:
            self.send("shutdown")
            self.wait(self.next_id)
            self.send("exit", request=False)
        finally:
            self.proc.kill()

def main():
    text = """package Counter;

interface CounterIfc;
  method Action incr();
  method UInt#(8) value();
endinterface

module mkCounter(CounterIfc);
  Reg#(UInt#(8)) count <- mkReg(0);
  method Action incr() if (count < 255);
    count <= count + 1;
  endmethod
endmodule

endpackage
"""
    uri = "file:///tmp/zen-verilog-smoke.bsv"
    c = Client()
    try:
        rid = c.send("initialize", {"processId": None, "rootUri": "file:///tmp", "capabilities": {}})
        caps = c.wait(rid).get("result", {}).get("capabilities", {})
        assert "documentSymbolProvider" in caps
        assert "completionProvider" in caps
        c.send("initialized", {}, request=False)
        c.send("textDocument/didOpen", {"textDocument": {"uri": uri, "languageId": "bsv", "version": 1, "text": text}}, request=False)

        rid = c.send("textDocument/documentSymbol", {"textDocument": {"uri": uri}})
        names = {s["name"] for s in c.wait(rid).get("result", [])}
        assert {"Counter", "CounterIfc", "mkCounter"} <= names, names

        rid = c.send("textDocument/completion", {"textDocument": {"uri": uri}, "position": {"line": 0, "character": 0}})
        labels = [x["label"] for x in c.wait(rid).get("result", [])]
        assert len(labels) >= 50, len(labels)

        rid = c.send("textDocument/hover", {"textDocument": {"uri": uri}, "position": {"line": 0, "character": 9}})
        hover = c.wait(rid).get("result", {}).get("contents", {}).get("value", "")
        assert "Counter" in hover, hover

        rid = c.send("textDocument/definition", {"textDocument": {"uri": uri}, "position": {"line": 7, "character": 20}})
        loc = c.wait(rid).get("result")
        assert loc and loc["range"]["start"]["line"] == 2, loc

        assert caps["textDocumentSync"] == 2
        c.send("textDocument/didChange", {"textDocument": {"uri": uri, "version": 2},
            "contentChanges": [{"range": {"start": {"line": 0, "character": 8},
                                           "end": {"line": 0, "character": 15}},
                                "text": "Renamed"}]}, request=False)
        rid = c.send("textDocument/documentSymbol", {"textDocument": {"uri": uri}})
        names = {s["name"] for s in c.wait(rid)["result"]}
        assert "Renamed" in names and "Counter" not in names
        bad = "package Bad;\nmodule bad();\n  if (\nendpackage\n"
        c.send("textDocument/didChange", {"textDocument": {"uri": uri, "version": 3}, "contentChanges": [{"text": bad}]}, request=False)
        deadline = time.time() + 5
        diagnostics = None
        while time.time() < deadline:
            msg = c.read()
            if msg.get("method") == "textDocument/publishDiagnostics" and msg["params"].get("version") == 3:
                diagnostics = msg["params"]["diagnostics"]
                if diagnostics:
                    break
        assert diagnostics, "expected syntax diagnostics"
        print("bsv-lsp smoke: ok")
    finally:
        c.close()

if __name__ == "__main__":
    main()
