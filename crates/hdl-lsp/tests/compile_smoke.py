"""One ordered compilation input for disk, workspace, graph and external tools."""
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory
import time
from unittest.mock import patch

from graph_smoke import BIN, ROOT, Client
from tools_smoke import cli

FIXTURE = ROOT / "fixtures/compilation"
KEYS = ("revision", "inputDigest", "snapshotDigest", "rootUri")


def query(view):
    return dict(tool="slang", **{k: view[k] for k in KEYS})


def compare(view, report):
    assert report["status"] == "success", report
    for key in (*KEYS, "top", "target", "defines", "includeDirs", "sources", "sourceDigests", "openVersions"):
        assert report["project"][key] == view[key], key
    assert [Path(s["path"]).as_posix() for s in report["inputs"]] == [s["path"] for s in view["sources"]]


def exercise(root, env):
    view = cli(root, env, "--project")
    assert view["inputDigest"] == view["snapshotDigest"]
    assert view["defines"] == ["WIDTH=8", "RESET=8'h5"]
    assert view["includeDirs"] == ["include dir"] and view["top"] == "chip"
    assert [s["path"] for s in view["sources"]] == [
        "rtl/settings.sv", "rtl/leaf.v", "chip.sv", "include dir/defs.svh", "include dir/value.vh"]
    assert view["sources"][1]["libraryFile"]
    assert all(e["state"] == "resolved" for e in view["edges"])
    disk = cli(root, env, "--project-tool", "slang")
    compare(view, disk)
    assert disk["stdout"].splitlines() == [
        "--color-diagnostics=false", "--diag-column-unit=byte", "-I./include dir", "-DWIDTH=8", "-DRESET=8'h5", "--top", "chip",
        "--defaultLibName", "rtl", "./rtl/settings.sv", "-v", "./rtl/leaf.v", "./chip.sv",
        "`define INIT `RESET", ""], disk
    assert cli(root, env, "--project-tool", "verible-format", code=2) is None
    assert cli(root, env, "--project-tool", "slang", "chip.sv", code=2) is None
    with patch.dict(os.environ, env, clear=True):
        c = Client(BIN)

    def rpc(method, **params):
        response = c.wait(c.send(method, params))
        assert "result" in response, response
        return response["result"]

    def graph(**params):
        return rpc("OneHDL/project", rootUri=root.as_uri(), **params)

    def reject(request):
        response = c.wait(c.send("OneHDL/projectTool", request))
        assert response["error"]["code"] == -32602, response

    def opened(path, text):
        c.send("textDocument/didOpen", dict(textDocument=dict(
            uri=path.as_uri(), version=1, text=text, languageId="systemverilog")), False)

    try:
        init = rpc("initialize", rootUri=root.as_uri(), capabilities={})
        assert init["capabilities"]["experimental"]["OneHDLProjectTool"] == 1
        c.send("initialized", {}, False)
        base = graph()
        assert base == view
        assert rpc("OneHDL/projectTool", **query(base)) == disk
        for change in (dict(tool="iverilog"), dict(args=["-f"]), dict(revision=100),
                       dict(inputDigest="0"), dict(rootUri=root.parent.as_uri())):
            reject(dict(query(base), **change))
        header = root / "include dir/value.vh"
        text = "`define INIT 8'hff\n"
        opened(header, text)
        dirty = graph()
        assert dirty["inputDigest"] == base["inputDigest"] and dirty["snapshotDigest"] != base["snapshotDigest"]
        assert dirty["openVersions"] == {header.as_uri(): 1}
        reject(query(base))
        live = rpc("OneHDL/projectTool", **query(dirty))
        compare(dirty, live)
        assert text in live["stdout"] and live["inputs"][-1]["sha256"] == hashlib.sha256(text.encode()).hexdigest()
        c.send("textDocument/didClose", dict(textDocument=dict(uri=header.as_uri())), False)
        assert graph()["snapshotDigest"] == view["snapshotDigest"]
        # Same sources, different target, macro and revision supplied by the host.
        config = dict(schema=1, revision=10, target="simulation", top="chip",
                      sources=view["sources"][:3], includeDirs=view["includeDirs"],
                      defines=["WIDTH=8", "RESET=0"])
        override = graph(input=config)
        reject(query(base))
        result = rpc("OneHDL/projectTool", **query(override))
        compare(override, result)
        assert "-DRESET=0" in result["stdout"] and override["inputDigest"] != base["inputDigest"]
        # A reconfiguration during a running compiler invalidates its result.
        opened(root / "chip.sv", (root / "chip.sv").read_text() + "// wait_for_edit\n")
        pending = c.send("OneHDL/projectTool", query(graph()))
        marker = Path(env["TEST_TOOL_STARTED"])
        deadline = time.monotonic() + 4
        while not marker.exists():
            assert time.monotonic() < deadline
            time.sleep(0.01)
        graph(input=dict(config, revision=11))
        marker.unlink()
        assert "changed" in c.wait(pending)["error"]["message"]
        for revision, bad in enumerate([dict(defines=["-f"]), dict(top="--version"),
                                        dict(includeDirs=["../"]), dict(issues=["missing file"])], 12):
            reject(query(graph(input=dict(config, revision=revision, **bad))))
    finally:
        c.close()
    assert header.read_text() != text


def native_overlay(root):
    with patch.dict(os.environ, ONE_HDL_LSP_TOOLS="slang"):
        c = Client(BIN)

    def rpc(method, **params):
        response = c.wait(c.send(method, params))
        assert "result" in response, response
        return response["result"]

    try:
        rpc("initialize", rootUri=root.as_uri(), capabilities={})
        c.send("initialized", {}, False)
        header = (root / "include dir/value.vh").as_uri()
        c.send("textDocument/didOpen", dict(textDocument=dict(uri=header, version=1,
               languageId="verilog", text="`define INIT undeclared_macro_value\n")), False)
        dirty = rpc("OneHDL/project", rootUri=root.as_uri())
        result = rpc("OneHDL/projectTool", **query(dirty))
        assert result["status"] == "failed" and "undeclared_macro_value" in result["stderr"], result
        c.send("textDocument/didClose", dict(textDocument=dict(uri=header)), False)
        saved = rpc("OneHDL/project", rootUri=root.as_uri())
        assert saved["inputDigest"] == dirty["inputDigest"] != dirty["snapshotDigest"]
        compare(saved, rpc("OneHDL/projectTool", **query(saved)))
    finally:
        c.close()


def libraries(root, env, native):
    (root / "wrong.sv").write_text("module leaf; endmodule\n")
    with (root / "files.f").open("a") as manifest:
        manifest.write("-work alt wrong.sv\n")
    graph = cli(root, env, "--project")
    leaf = next(e for e in graph["edges"] if e["kind"] == "instance")
    assert leaf["state"] == "resolved" and leaf["candidates"][0]["uri"].endswith("/rtl/leaf.v")
    multi = cli(root, env, "--project-tool", "slang")
    compare(graph, multi)
    assert 'library alt "wrong.sv";' in multi["stdout"]
    for tool in ("iverilog", "verilator"):
        assert cli(root, env, "--project-tool", tool, code=2) is None
    if native:
        compare(graph, cli(root, None, "--project-tool", "slang"))
    (root / "files.f").write_text("missing.sv chip.sv")
    assert cli(root, env, "--project-tool", "slang", code=2) is None


if __name__ == "__main__":
    with TemporaryDirectory() as tmp:
        base = Path(tmp).resolve()
        root = base / "sample"
        shutil.copytree(FIXTURE, root)
        fake = base / ("compiler.exe" if os.name == "nt" else "compiler")
        subprocess.run(["rustc", "--edition=2021", Path(__file__).parent / "fixtures/tool.rs",
                        "-o", fake], check=True)
        env = dict(os.environ, ONE_HDL_SLANG=str(fake), ONE_HDL_LSP_TOOLS="slang",
                   TEST_TOOL_STARTED=str(base / "started"))
        exercise(root, env)
        native = os.getenv("ONE_HDL_TEST_TOOLS") == "1"
        if native:
            native_overlay(root)
            for compiler in ("iverilog", "verilator", "slang"):
                compare(cli(root, None, "--project"), cli(root, None, "--project-tool", compiler))
        libraries(root, env, native)
        print("Project compilation, graph identity, headers, overlays, stale inputs and libraries: OK")
