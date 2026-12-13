"""Compare explicit project reports with native save diagnostics on the same snapshot."""
from pathlib import Path
from tempfile import TemporaryDirectory
import os
import subprocess
import threading
import time
from unittest.mock import patch

from compile_smoke import BIN, Client, query


def exercise(base, native=False):
    roots = [base / name for name in ("first", "second")]
    bad = "module chip; /* 🚀 */ assign x = bad; endmodule\n"
    good = "module chip; endmodule\n"
    env = dict(os.environ, ONE_HDL_LSP_TOOLS="slang" if native else "slang,iverilog",
               TEST_TOOL_STARTED=str(base / "started"))
    if not native:
        fake = base / ("test.exe" if os.name == "nt" else "test")
        subprocess.run(["rustc", "--edition=2021", Path(__file__).parent / "fixtures/tool.rs",
                        "-o", fake], check=True)
        env.update(ONE_HDL_SLANG=str(fake), ONE_HDL_IVERILOG=str(fake), TEST_EDITOR_DIAGNOSTICS="1")
    for folder in roots:
        folder.mkdir()
        (folder / "files.f").write_text("chip.sv\n")
        (folder / "chip.sv").write_text(bad, encoding="utf8")
    a, b = [(root / "chip.sv").as_uri() for root in roots]
    with patch.dict(os.environ, env, clear=True):
        c = Client(BIN)
    timeout = threading.Timer(35, c.proc.kill)
    timeout.start()

    def notify(method, **params):
        c.send(method, params, False)

    def rpc(method, **params):
        reply = c.wait(c.send(method, params))
        assert "result" in reply, reply
        return reply["result"]

    def read(uri, expected):
        while True:
            msg = c.read()
            if msg.get("method") == "window/logMessage" and msg["params"]["type"] < 3:
                raise AssertionError(msg)
            if msg.get("method") != "textDocument/publishDiagnostics":
                continue
            params = msg["params"]
            assert params["uri"] == uri, msg
            items = [d for d in params["diagnostics"] if d["source"].startswith("one-hdl/")]
            assert bool(items) == expected, msg
            return items

    def edit(version, text):
        notify("textDocument/didChange", textDocument=dict(uri=a, version=version), contentChanges=[dict(text=text)])

    try:
        init = rpc("initialize", capabilities={}, initializationOptions=dict(
            projectDiagnostics=["slang", "slang", "iverilog", "verilator"]),
            workspaceFolders=[dict(uri=d.as_uri(), name=d.name) for d in roots])
        caps = init["capabilities"]
        assert caps["experimental"]["OneHDLProjectDiagnostics"] == 1 and caps["textDocumentSync"]["save"]
        notify("initialized")
        for uri in (a, b):
            notify("textDocument/didOpen", textDocument=dict(uri=uri, version=1, languageId="systemverilog", text=bad))
            read(uri, False)
        graph = rpc("OneHDL/project", rootUri=roots[0].as_uri())
        result = rpc("OneHDL/projectTool", **query(graph))
        assert set(result["editorDiagnostics"]) == {a}
        notify("textDocument/didSave", textDocument=dict(uri=a))
        notify("workspace/didChangeWatchedFiles", changes=[dict(uri=a, type=2)])
        items = read(a, True)
        assert [d for d in items if d["source"] == "one-hdl/slang"] == result["editorDiagnostics"][a]
        if native:
            position = items[0]["range"]["start"]
            assert position == dict(line=0, character=len(bad.split("bad")[0].encode("utf-16-le")) // 2)
        else:
            assert sorted(d["source"] for d in items) == ["one-hdl/iverilog", "one-hdl/slang"]
        notify("textDocument/didSave", textDocument=dict(uri=b))
        read(b, True)
        edit(2, good)
        read(a, False)
        read(a, False)
        notify("workspace/didChangeWatchedFiles", changes=[dict(uri=(roots[1] / "files.f").as_uri(), type=2)])
        read(b, False)
        if not native:
            edit(3, bad + "// wait_for_edit")
            read(a, False)
            notify("textDocument/didSave", textDocument=dict(uri=a))
            marker = Path(env["TEST_TOOL_STARTED"])
            deadline = time.monotonic() + 5
            while not marker.exists():
                assert time.monotonic() < deadline
                time.sleep(0.01)
            edit(4, good)
            read(a, False)
            marker.unlink(missing_ok=True)
            notify("textDocument/didSave", textDocument=dict(uri=b))
            read(b, True)
    finally:
        timeout.cancel()
        c.close()


if __name__ == "__main__":
    with TemporaryDirectory() as name:
        exercise(Path(name).absolute())
    if os.getenv("ONE_HDL_TEST_TOOLS") == "1":
        with TemporaryDirectory() as name:
            exercise(Path(name).resolve(), True)
    print("Project report and save diagnostics, roots, invalidation, cancellation: OK")
