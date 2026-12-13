"""VHDL index, explicit bindings, editor overlays and isolation from SV project v1."""
import time
from pathlib import Path
from tempfile import TemporaryDirectory

from graph_smoke import BIN, ROOT, Client

FIXTURES = ROOT / "fixtures/vhdl"


def exercise(root, other, options):
    client = Client(BIN)

    def rpc(method, **params):
        reply = client.wait(client.send(method, params))
        assert "result" in reply, reply
        return reply["result"]

    def notify(method, **params):
        client.send(method, params, request=False)

    def view(uri):
        return rpc("OneHDL/vhdl", uri=uri)

    def opened(uri, source, language="vhdl"):
        notify("textDocument/didOpen", textDocument=dict(
            uri=uri, languageId=language, version=1, text=source))

    def at(uri, selection):
        return dict(textDocument=dict(uri=uri), position=selection["start"])

    def goto(uri, selection):
        return rpc("textDocument/definition", **at(uri, selection))

    def changed(path, kind, expected):
        notify("workspace/didChangeWatchedFiles", changes=[dict(uri=path.as_uri(), type=kind)])
        deadline = time.monotonic() + 5
        while not expected(view(path.as_uri())):
            assert time.monotonic() < deadline, path
            time.sleep(0.01)

    try:
        info = rpc("initialize", capabilities={}, initializationOptions=options,
                   workspaceFolders=[dict(uri=r.as_uri(), name=r.name) for r in (root, other)])
        assert info["capabilities"]["experimental"]["OneHDLVhdl"] == 1
        notify("initialized")
        leaf_path = root / "Counter.VHD"
        leaf = leaf_path.as_uri()
        top = (root / "top.vhdl").as_uri()
        src = (FIXTURES / "top.vhdl").read_text(encoding="utf8")
        if options:
            assert view(leaf) is None and view(top) is None
            opened(top, src)
            assert view(top)["edges"][0]["definition"] is None
            opened(leaf, leaf_path.read_text(encoding="utf8"), "plaintext")
            assert view(top)["edges"][0]["definition"]["uri"] == leaf
            notify("textDocument/didClose", textDocument=dict(uri=leaf))
            assert view(leaf) is None
            return

        def project():
            return rpc("OneHDL/project", rootUri=root.as_uri())

        before = project()
        assert [s["path"] for s in before["sources"]] == ["design.sv"]
        assert rpc("OneHDL/structure", uri=leaf) is None
        assert view((root / "design.sv").as_uri()) is None
        snapshot = view(leaf)
        assert snapshot["schema"] == 1 and snapshot["version"] == 0 and not snapshot["hasErrors"]
        entity = snapshot["entities"][0]
        assert entity["name"] == "Counter"
        gen, = entity["generics"]
        assert gen["defaultExpression"] == "8"
        ports = entity["ports"]
        assert [p["name"] for p in ports] == ["clk", "rst_n", "count"]
        assert ports[-1]["mode"] == "out" and "WIDTH" in ports[-1]["dataType"]
        symbols = rpc("textDocument/documentSymbol", textDocument=dict(uri=leaf))
        assert [s["name"] for s in symbols[0]["children"]] == ["WIDTH", "clk", "rst_n", "count"]
        assert len(rpc("workspace/symbol", query="cOunTeR")) == 2
        doc = view(top)
        edge, = doc["edges"]
        inst, = doc["architectures"][0]["instances"]
        assert edge["definition"] == dict(uri=leaf, range=entity["selection"])
        assert goto(top, inst["entityRange"]) == edge["definition"]
        header = rpc("textDocument/hover", **at(top, inst["entityRange"]))["contents"]["value"]
        assert "entity Counter is" in header and "WIDTH : positive := 8" in header and "count : out" in header
        assert goto(top, inst["architectureRange"]) == edge["architectureCandidates"][0]
        assert goto(top, inst["genericMap"][0]["selection"]) == dict(uri=leaf, range=gen["selection"])
        formal = inst["portMap"][-1]["selection"]
        assert goto(top, formal) == dict(uri=leaf, range=ports[-1]["selection"])
        hover = rpc("textDocument/hover", **at(top, formal))
        assert "unsigned" in hover["contents"]["value"]
        refs = rpc("textDocument/references", **at(leaf, entity["selection"]),
                   context=dict(includeDeclaration=False))
        assert sorted(r["uri"] for r in refs) == sorted([top, leaf]), refs
        items = rpc("textDocument/completion", **at(top, inst["entityRange"]))
        assert "Counter" in [item["label"] for item in items]

        extra = root / "sim.vhd"
        extra.write_text("architecture sim of COUNTER is begin end;", encoding="utf8")
        changed(extra, 1, lambda v: v is not None)
        assert len(view(top)["edges"][0]["architectureCandidates"]) == 1
        opened(top, src.replace("COUNTER(rtl)", "COUNTER"))
        assert len(view(top)["edges"][0]["architectureCandidates"]) == 2
        notify("textDocument/didChange", textDocument=dict(uri=top, version=2),
               contentChanges=[dict(range=inst["entityRange"], text="NoSuchEntity")])
        assert view(top)["version"] == 2 and view(top)["edges"][0]["definition"] is None
        extra.write_text("architecture sim2 of COUNTER is begin end;", encoding="utf8")
        changed(extra, 2, lambda v: v["architectures"][0]["name"] == "sim2")
        assert view(top)["version"] == 2
        notify("textDocument/didClose", textDocument=dict(uri=top))
        assert view(top) == doc

        dup = root / "duplicate.vhd"
        dup.write_text("entity COUNTER is end;", encoding="utf8")
        changed(dup, 1, lambda v: v is not None)
        assert goto(top, inst["entityRange"]) is None
        assert view(top)["edges"][0]["architectureCandidates"] == []
        dup.unlink()
        changed(dup, 3, lambda v: v is None)
        assert goto(top, inst["entityRange"]) == edge["definition"]
        header = rpc("textDocument/hover", **at(top, inst["entityRange"]))["contents"]["value"]
        assert "entity Counter is" in header and "WIDTH : positive := 8" in header and "count : out" in header
        assert before["inputDigest"] == project()["inputDigest"]
        bad = (root / "scratch.txt").as_uri()
        opened(bad, "entity Bad is port (; @@@")
        while True:
            msg = client.read()
            if msg.get("method") == "textDocument/publishDiagnostics" and msg["params"]["uri"] == bad:
                diagnostics = msg["params"]["diagnostics"]
                assert diagnostics and all(d["source"] == "one-hdl-vhdl" for d in diagnostics)
                break
        assert view(bad)["hasErrors"]
    finally:
        client.close()


if __name__ == "__main__":
    with TemporaryDirectory() as tmp:
        root, other = (Path(tmp).resolve() / name for name in ("根 A", "B"))
        for folder in (root, other):
            folder.mkdir()
            (folder / "Counter.VHD").write_bytes((FIXTURES / "counter.vhd").read_bytes())
        (root / "top.vhdl").write_bytes((FIXTURES / "top.vhdl").read_bytes())
        (root / "design.sv").write_text("module design_top; endmodule\n", encoding="utf8")
        (root / "files.f").write_text("design.sv\n", encoding="utf8")
        for options in ({}, {"indexVhdl": False}, {"fileLists": []}):
            exercise(root, other, options)
    print("VHDL design units, named maps, root isolation, overlays and SV digest: ok")
