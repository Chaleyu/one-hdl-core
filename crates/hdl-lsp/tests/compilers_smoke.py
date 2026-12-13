"""Package compiler projects, isolated libraries, dirty overlays and save publication."""
import hashlib
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import threading
from unittest.mock import patch

from compile_smoke import BIN, Client, cli, query


def exercise(root, native=False):
    env = dict(os.environ, ONE_HDL_LSP_TOOLS="ghdl,bsc")
    if not native:
        fake = root / ("test.exe" if os.name == "nt" else "test")
        subprocess.run(["rustc", "--edition=2021", Path(__file__).parent / "fixtures/packages.rs",
                        "-o", fake], check=True)
        env.update(ONE_HDL_BSC=str(fake), ONE_HDL_GHDL=str(fake))
    (root / "rtl").mkdir()
    (root / "lib").mkdir()
    (root / "lib/defs.vhd").write_text("package defs is constant N: integer := 8; end;\n")
    (root / "lib/Types.bsv").write_text("package Types; typedef Bit#(`WIDTH) Word; endpackage\n")
    (root / "vhdl.f").write_text("-work util\nlib/defs.vhd\n-work work\nrtl/top.vhdl\n")
    (root / "bsv.f").write_text("-D WIDTH=8\nrtl/Top.bsv\nlib/Types.bsv\n")
    (root / "unlisted.bsv").write_text("invalid")
    cases = {
        "ghdl": ("rtl/top.vhdl", "library util; use util.defs.all;\nentity top is end;\n"
                 "architecture rtl of top is constant k: integer := N + 1; begin end;\n"),
        "bsc": ("rtl/Top.bsv", "package Top;\nimport Types::*;\nfunction Word f(); return 1; endfunction\nendpackage\n"),
    }
    for path, text in cases.values():
        (root / path).write_bytes(text.encode())
    before = {p: p.read_bytes() for p in root.rglob("*") if p.is_file()}
    for tool, (path, _) in cases.items():
        result = cli(root, env, "--project-tool", tool)
        assert result["status"] == "success" and not result["diagnostics"], result
        assert len(result["inputs"]) == 2
        if tool == "ghdl":
            assert [s["library"] for s in result["project"]["sources"]] == ["util", "work"]
        else:
            assert result["project"]["defines"] == ["WIDTH=8"]
            if not native:
                assert "-p ./rtl:./lib:%/Libraries -D WIDTH=8" in result["stdout"]
        missing = dict(env, **{"ONE_HDL_"+tool.upper(): str(root / "missing")})
        assert cli(root, missing, "--project-tool", tool, code=2)["status"] == "unavailable"
        other = "ghdl" if tool == "bsc" else "bsc"
        assert cli(root, env, "--tool", other, path, code=2) is None
    with patch.dict(os.environ, env, clear=True):
        c = Client(BIN)
    timer = threading.Timer(40, c.proc.kill)
    timer.start()

    def rpc(method, **params):
        reply = c.wait(c.send("OneHDL/"+method, params))
        assert "result" in reply, reply
        return reply["result"]

    def publish(uri):
        while True:
            msg = c.read()
            if msg.get("method") == "window/logMessage" and msg["params"]["type"] < 3:
                raise AssertionError(msg)
            if msg.get("method") == "textDocument/publishDiagnostics":
                assert msg["params"]["uri"] == uri, msg
                return [d for d in msg["params"]["diagnostics"] if d["source"].startswith("one-hdl/")]

    try:
        init = c.wait(c.send("initialize", dict(capabilities={}, rootUri=root.as_uri(),
                      initializationOptions=dict(projectDiagnostics=["ghdl","bsc","slang"]))))
        assert init["result"]["capabilities"]["experimental"]["OneHDLCompilerProject"] == 1
        c.send("initialized", {}, False)
        for tool, (path, text) in cases.items():
            uri = (root / path).as_uri()
            doc = dict(uri=uri, version=3)
            dirty = text.replace("1", "missing")
            c.send("textDocument/didOpen", dict(textDocument=dict(doc, text=dirty,
                   languageId="bsv" if tool == "bsc" else "vhdl")), False)
            assert not publish(uri)
            graph = rpc("compilerProject", rootUri=root.as_uri(), tool=tool)
            assert graph["openVersions"] == {uri: 3}
            assert graph["inputDigest"] != graph["snapshotDigest"]
            q = dict(query(graph), tool=tool)
            report = rpc("projectTool", **q)
            assert report["status"] == "failed", report
            assert report["project"] == graph
            items = report["editorDiagnostics"][uri]
            assert items[0]["source"] == "one-hdl/"+tool and "missing" in items[0]["message"], items
            assert items[0]["range"]["start"]["line"] == 2
            assert any(s["sha256"] == hashlib.sha256(dirty.encode()).hexdigest() for s in report["inputs"])
            c.send("textDocument/didSave", dict(textDocument=dict(uri=uri)), False)
            assert publish(uri) == items
        for tool, (path, text) in cases.items():
            uri = (root / path).as_uri()
            graph = rpc("compilerProject", rootUri=root.as_uri(), tool=tool)
            c.send("textDocument/didChange",dict(textDocument=dict(uri=uri,version=4),
                   contentChanges=[dict(text=text)]),False)
            assert not publish(uri)
            assert not publish(uri)
            reply = c.wait(c.send("OneHDL/projectTool", dict(query(graph),tool=tool)))
            assert reply["error"]["code"] == -32602
            graph = rpc("compilerProject", rootUri=root.as_uri(), tool=tool)
            assert rpc("projectTool", **dict(query(graph),tool=tool))["status"] == "success"
            manifest = root / ("vhdl.f" if tool == "ghdl" else "bsv.f")
            saved = manifest.read_bytes()
            manifest.write_bytes(saved.replace(b"util",b"other").replace(b"WIDTH=8",b"WIDTH=9"))
            reply = c.wait(c.send("OneHDL/projectTool",dict(query(graph),tool=tool)))
            assert reply["error"]["code"] == -32602
            manifest.write_bytes(saved)
    finally:
        timer.cancel()
        c.close()
    assert before == {p: p.read_bytes() for p in root.rglob("*") if p.is_file()}
    for bad in ["../bad.bsv", "-u\nrtl/Top.bsv", "rtl/top.vhdl", "rtl/Top.bsv\nrtl/Top.bsv"]:
        (root / "bsv.f").write_text(bad)
        assert cli(root, env, "--project-tool", "bsc", code=2) is None
    (root / "bsv.f").unlink()
    (root / "unlisted.bsv").unlink()
    (root / "lib/Types.bsv").write_text("package Types; typedef Bit#(8) Word; endpackage\n")
    assert cli(root,env,"--project-tool","bsc")["status"] == "success"


if __name__ == "__main__":
    with TemporaryDirectory() as name:
        exercise(Path(name).resolve())
    if os.getenv("ONE_HDL_TEST_COMPILERS") == "1":
        with TemporaryDirectory() as name:
            exercise(Path(name).resolve(), True)
    print("GHDL libraries, BSC packages, overlays, invalidation and save reports: OK")
