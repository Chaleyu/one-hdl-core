"""CLI and stdio tool integration, independent of installed HDL programs by default."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import time
from unittest.mock import patch

from graph_smoke import BIN, Client

IDS = {"slang", "iverilog", "verilator", "verible-lint", "verible-format", "verible-syntax"}


def cli(root, env, *args, code=0):
    run = subprocess.run([BIN, *args], capture_output=True, cwd=root, env=env, timeout=40)
    assert run.returncode == code, (args, run.returncode, run.stdout[:400], run.stderr[:400])
    return json.loads(run.stdout) if run.stdout else None


def server(root, other, env, enabled):
    with patch.dict(os.environ, env, clear=True):
        c = Client(BIN)

    def rpc(method, params=None):
        return c.wait(c.send(method, params))

    def reject(params):
        assert rpc("OneHDL/tool", params)["error"]["code"] == -32602

    try:
        init = rpc("initialize", dict(capabilities={}, initializationOptions={"tools": ["slang"]},
                   workspaceFolders=[dict(uri=d.as_uri(), name=d.name) for d in (root, other)]))
        assert init["result"]["capabilities"]["experimental"]["OneHDLTools"] == 1
        c.send("initialized", {}, False)
        tools = rpc("OneHDL/tools")["result"]["tools"]
        doc = dict(uri=(root / "top.sv").as_uri(), version=1)
        query = dict(tool="verible-format", documents=[doc])
        if not enabled:
            assert tools == []
            reject(query)
            reject(dict(query, tool="slang"))
            return
        assert {t["tool"]: t["available"] for t in tools} == {"verible-format": True, "slang": False}
        dirty = "module unsaved; endmodule"
        c.send("textDocument/didOpen", dict(textDocument=dict(
            doc, languageId="systemverilog", text=dirty)), False)
        report = rpc("OneHDL/tool", query)["result"]
        assert report["status"] == "success" and report["documents"] == [doc], report
        assert report["inputs"][0]["sha256"] == hashlib.sha256(dirty.encode()).hexdigest()
        assert report["formattedText"] == "top.sv=" + dirty + "\n"
        assert rpc("OneHDL/tool", dict(query, tool="slang"))["result"]["status"] == "unavailable"
        reject(dict(query, tool="verible-syntax"))
        reject(dict(query, args=["--inplace"]))
        reject(dict(query, documents=[dict(doc, version=0)]))
        reject(dict(query, documents=[dict(doc, uri=(root / "unknown.sv").as_uri())]))
        reject(dict(query, tool="slang", documents=[doc, dict(doc, uri=(other / "top.sv").as_uri())]))

        def edit(version, text):
            c.send("textDocument/didChange", dict(textDocument=dict(doc, version=version),
                                                 contentChanges=[dict(text=text)]), False)
            rpc("textDocument/documentSymbol", dict(textDocument={"uri": doc["uri"]}))

        edit(2, "module wait_for_edit; endmodule")
        pending = c.send("OneHDL/tool", dict(query, documents=[dict(doc, version=2)]))
        marker = Path(env["TEST_TOOL_STARTED"])
        deadline = time.monotonic() + 4
        while not marker.exists():
            assert time.monotonic() < deadline, "tool did not start"
            time.sleep(0.01)
        edit(3, dirty)
        marker.unlink()
        assert "changed" in c.wait(pending)["error"]["message"]
    finally:
        c.close()


def native(root):
    good = "module top(input logic a,output logic b); assign b=a;endmodule\n"
    (root / "top.sv").write_bytes(good.encode())
    (root / "broken.sv").write_bytes(b"module broken;\n  assign bad = ;\nendmodule\n")
    for tool in sorted(IDS):
        ok = cli(root, None, "--tool", tool, "top.sv")
        assert ok["status"] == "success", ok
        if tool == "verible-format":
            assert "module top" in ok["formattedText"] and ok["formattedText"] != good
        error = cli(root, None, "--tool", tool, "broken.sv", code=1)
        assert error["status"] == "failed" and error["formattedText"] is None, error
        assert any(d["line"] == 2 and d["path"] == "broken.sv" and d["severity"] == "error"
                   for d in error["diagnostics"]), error
    assert (root / "top.sv").read_bytes() == good.encode()
    (root / "missing.sv").write_text("module missing; unknown u(); endmodule\n")
    assert cli(root, None, "--tool", "slang", "missing.sv", code=1)["diagnostics"]
    print("Six native tool adapters passed")


def main(base):
    root, other = base / "project", base / "other"
    for d in (root, other):
        d.mkdir()
        (d / "top.sv").write_text("module top; endmodule")
    (root / "-名字 file.v").write_text("sample")
    (root / "script.tcl").write_text("")
    fake = base / ("test tool.exe" if os.name == "nt" else "test tool")
    subprocess.run(["rustc", "--edition=2021", Path(__file__).parent / "fixtures/tool.rs",
                    "-o", fake], check=True)
    env = dict(os.environ, ONE_HDL_VERIBLE_SYNTAX=str(fake), ONE_HDL_VERIBLE_FORMAT=str(fake),
               ONE_HDL_LSP_TOOLS="", ONE_HDL_SLANG=str(base / "missing"), TEST_TOOL_STARTED=str(base / "started"))
    tools = cli(root, env, "--tools")["tools"]
    assert {t["tool"] for t in tools} == IDS | {"ghdl","bsc"}
    assert cli(root, env, "--tool", "slang", "top.sv", code=2)["status"] == "unavailable"
    for args in [("unknown", "top.sv"), ("slang",), ("slang", "top.sv", "top.sv"),
                 ("slang", "script.tcl"), ("slang", "../other/top.sv"),
                 ("verible-format", "top.sv", "-名字 file.v")]:
        assert cli(root, env, "--tool", *args, code=2) is None
    report = cli(root, env, "--tool", "verible-syntax", "-名字 file.v", "top.sv")
    assert report["stdout"].splitlines() == ["-名字 file.v=sample", "top.sv=module top; endmodule"]
    server(root, other, env, False)
    server(root, other, dict(env, ONE_HDL_LSP_TOOLS="slang,verible-format"), True)
    assert (root / "top.sv").read_text() == "module top; endmodule"
    print("Tool CLI and LSP checks passed")
    if os.getenv("ONE_HDL_TEST_TOOLS") == "1":
        native(root)


if __name__ == "__main__":
    with TemporaryDirectory() as temp:
        main(Path(temp).resolve())
