"""Tcl/XDC structure, navigation, completions and isolation, without a Tcl runtime."""
from pathlib import Path
from tempfile import TemporaryDirectory
import time

from graph_smoke import BIN, ROOT, Client

FIXTURES = ROOT / "fixtures/tcl"


def run(root, other, options):
    client = Client(BIN)

    def rpc(method, **params):
        reply = client.wait(client.send(method, params))
        assert "result" in reply, reply
        return reply["result"]

    def notify(method, **params):
        client.send(method, params, request=False)

    def view(uri):
        return rpc("OneHDL/tcl", uri=uri)

    def open_text(uri, text, language="tcl"):
        notify("textDocument/didOpen", textDocument=dict(
            uri=uri, version=1, text=text, languageId=language))

    def close(uri):
        notify("textDocument/didClose", textDocument=dict(uri=uri))

    def point(uri, r):
        return dict(textDocument=dict(uri=uri), position=r["start"])

    def refresh(path, kind, exists):
        uri = path.as_uri()
        notify("workspace/didChangeWatchedFiles", changes=[dict(uri=uri, type=kind)])
        deadline = time.monotonic() + 5
        while (view(uri) is not None) != exists:
            assert time.monotonic() < deadline, path
            time.sleep(0.01)

    try:
        init = rpc("initialize", capabilities={}, initializationOptions=options,
                   workspaceFolders=[dict(uri=d.as_uri(), name=d.name) for d in (root, other)])
        assert init["capabilities"]["experimental"]["OneHDLTcl"] == 1
        assert {"[", "-"} <= set(init["capabilities"]["completionProvider"]["triggerCharacters"])
        notify("initialized")
        helper = (root / "helpers.tcl").as_uri()
        script = (root / "build.tcl").as_uri()
        xdc = (root / "pins.XDC").as_uri()
        if options:
            assert view(helper) is None and view(xdc) is None
            open_text(xdc, (FIXTURES / "pins.xdc").read_text(), "plaintext")
            assert len(view(xdc)["constraints"]) == 4
            close(xdc)
            assert view(xdc) is None
            return
        project = rpc("OneHDL/project", rootUri=root.as_uri())
        assert [f["path"] for f in project["sources"]] == ["top.sv"]
        assert view((root / "top.sv").as_uri()) is None
        assert rpc("OneHDL/structure", uri=xdc) is None
        s = view(script)
        assert s["schema"] == 1 and s["version"] == 0 and s["language"] == "tcl"
        assert [link["definition"]["uri"] for link in s["files"]] == [helper, xdc]
        source = s["commands"][0]
        loc = rpc("textDocument/definition", **point(script, source["arguments"][0]["range"]))
        assert loc["uri"] == helper
        proc, = view(helper)["procedures"]
        assert proc["parameters"] == ["path", "top"]
        call = point(script, s["commands"][2]["selection"])
        assert rpc("textDocument/definition", **call) == dict(uri=helper, range=proc["selection"])
        assert "add_design" in rpc("textDocument/hover", **call)["contents"]
        refs = rpc("textDocument/references", **call, context={"includeDeclaration": False})
        assert refs == [dict(uri=script, range=s["commands"][2]["selection"])]
        assert len(rpc("workspace/symbol", query="add_design")) == 2
        symbols = rpc("textDocument/documentSymbol", textDocument=dict(uri=script))
        assert [sym["name"] for sym in symbols] == ["design_file"]

        board = view(xdc)
        assert board["language"] == "xdc" and not board["hasErrors"]
        clock, pin, standard, led = board["constraints"]
        assert (clock["clockName"], clock["periodNs"]) == ("sys_clk", "10.000")
        assert pin["packagePin"] == "E3" and standard["iostandard"] == "LVCMOS33"
        assert led["port"] == "led[0]" and led["packagePin"] == "H5"
        refs = rpc("textDocument/references", **point(xdc, pin["portRange"]),
                   context={"includeDeclaration": False})
        assert [r["range"] for r in refs] == [c["portRange"] for c in [clock, pin, standard]]
        assert "H5" in rpc("textDocument/hover", **point(xdc, led["portRange"]))["contents"]
        assert "-period" in rpc("textDocument/hover", **point(xdc, board["commands"][0]["selection"]))["contents"]

        dup = root / "duplicate.tcl"
        dup.write_text("proc add_design {} {}\n")
        refresh(dup, 1, True)
        assert rpc("textDocument/definition", **call) is None
        dup.unlink()
        refresh(dup, 3, False)
        assert rpc("textDocument/definition", **call)["uri"] == helper
        open_text(helper, "proc alternate {} {}")
        assert rpc("textDocument/definition", **call) is None
        close(helper)
        assert rpc("textDocument/definition", **call)["uri"] == helper

        scratch = (root / "scratch.txt").as_uri()
        prefix = 'puts "🚀"; create_clock -p'
        open_text(scratch, prefix, "xdc")
        end = len(prefix.encode("utf-16-le")) // 2
        cursor = dict(textDocument=dict(uri=scratch), position=dict(line=0, character=end))
        item, = rpc("textDocument/completion", **cursor, context=dict(triggerKind=2, triggerCharacter="-"))
        assert item["label"] == "-period" and item["textEdit"]["range"]["start"]["character"] == end - 2
        notify("textDocument/didChange", textDocument=dict(uri=scratch, version=2),
               contentChanges=[dict(range=item["textEdit"]["range"], text="-period $p [get_ports clk]")])
        update = view(scratch)
        assert update["version"] == 2 and update["language"] == "xdc"
        assert not update["constraints"] and update["commands"][-1]["unresolved"] == "dynamicArgument"
        close(scratch)
        open_text(scratch, "add_des")
        assert [i["label"] for i in rpc("textDocument/completion", textDocument=dict(uri=scratch),
                                         position=dict(line=0, character=7))] == ["add_design", "add_design_id"]
        close(scratch)

        marker = root / "must-not-exist"
        open_text(scratch, f"set fd [open {{{marker.as_posix()}}} w]\nsource $script\n"
                  "set_property PACKAGE_PIN $value [get_ports {a b}]\n")
        unsafe = view(scratch)
        assert unsafe["files"][0]["definition"] is None and not unsafe["constraints"]
        assert not marker.exists()
        assert rpc("OneHDL/project", rootUri=root.as_uri())["inputDigest"] == project["inputDigest"]
    finally:
        client.close()


if __name__ == "__main__":
    with TemporaryDirectory() as tmp:
        root, other = (Path(tmp).resolve() / name for name in ("根 A", "B"))
        for folder in (root, other):
            folder.mkdir()
            for fixture in ("build.tcl", "helpers.tcl", "pins.xdc"):
                data = (FIXTURES / fixture).read_bytes().replace(b"pins.xdc", b"pins.XDC")
                (folder / fixture.replace(".xdc", ".XDC")).write_bytes(data)
        (root / "files.f").write_text("top.sv\n")
        (root / "top.sv").write_text("module top; endmodule\n")
        for options in ({}, {"indexTcl": False}, {"fileLists": []}):
            run(root, other, options)
    print("Tcl procedures, XDC constraints, catalog, roots, overlay edits and static-only lookup: ok")
