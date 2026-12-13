"""Exercise project discovery, closed-file navigation and open-buffer precedence."""
import os
from pathlib import Path
from tempfile import TemporaryDirectory
import time

from smoke import Client

binary = Path(__file__).resolve().parents[3] / "target/debug/one-verilog-lsp"


def run(root, lists=None):
    client = Client(os.environ.get("ZEN_HDL_LSP", str(binary)))

    def request(method, **params):
        reply = client.wait(client.send(method, params))
        assert "result" in reply, reply
        return reply["result"]

    def notify(method, **params):
        client.send(method, params, request=False)

    def names():
        return {s["name"] for s in request("workspace/symbol", query="")}

    def refresh(path, kind, expected):
        notify("workspace/didChangeWatchedFiles", changes=[dict(uri=path.as_uri(), type=kind)])
        deadline = time.monotonic() + 5
        while names() != expected:
            assert time.monotonic() < deadline, (names(), expected)
            time.sleep(0.02)

    try:
        leaf = root / "rtl/leaf v.v"
        top = root / "top.sv"
        manifest = root / "files.f"
        args = dict(rootUri=root.as_uri(), capabilities={})
        if lists is not None:
            args.update(initializationOptions={"fileLists": lists},
                        workspaceFolders=[dict(uri=root.as_uri(), name="test")], rootUri=None)
        else:
            args["capabilities"] = {"workspace": {"didChangeWatchedFiles": {"dynamicRegistration": True}}}
        caps = request("initialize", **args)["capabilities"]
        assert caps["workspaceSymbolProvider"]
        notify("initialized")
        if lists is not None:
            assert names() == ({"leaf"} if lists else set()), names()
            return
        registration = client.read()
        assert registration["method"] == "client/registerCapability", registration
        [watch] = registration["params"]["registrations"]
        assert watch["method"] == "workspace/didChangeWatchedFiles"
        patterns = {item["globPattern"] for item in watch["registerOptions"]["watchers"]}
        assert {"**/*.sv", "**/*.v", "**/*.f"} <= patterns
        client.write({"jsonrpc": "2.0", "id": registration["id"], "result": None})
        assert names() == {"top", "leaf", "other"}, names()
        manifest.write_text("top.sv -f rtl/sub.f // nested\n../outside.sv\n", encoding="utf8")
        refresh(manifest, 1, {"top", "leaf"})
        notify("textDocument/didOpen", textDocument=dict(uri=top.as_uri(),
               languageId="systemverilog", version=0, text=top.read_text()))
        cursor = dict(textDocument={"uri": top.as_uri()}, position=dict(line=1, character=2))
        definition = request("textDocument/definition", **cursor)
        assert definition["uri"] == leaf.as_uri(), definition
        assert definition["range"]["start"] == dict(line=0, character=7)
        [ref] = request("textDocument/references", **cursor, context={"includeDeclaration": False})
        assert ref["uri"] == top.as_uri()
        [item] = request("textDocument/prepareCallHierarchy", **cursor)
        [edge] = request("callHierarchy/incomingCalls", item=item)
        assert edge["from"]["name"] == "top"
        assert request("workspace/symbol", query="LEA")[0]["name"] == "leaf"
        [port] = request("textDocument/completion", textDocument=cursor["textDocument"],
                         position=dict(line=1, character=len("  leaf u(")))
        assert port["label"] == "clk", port
        pos = cursor["position"]
        [action] = request("textDocument/codeAction", textDocument=cursor["textDocument"],
                           range=dict(start=pos, end=pos), context={"diagnostics": []})
        [edit] = action["edit"]["changes"][top.as_uri()]
        assert ".clk(clk)" in edit["newText"]
        [parent] = request("textDocument/prepareCallHierarchy", textDocument=cursor["textDocument"],
                           position=dict(line=0, character=8))
        [child] = request("callHierarchy/outgoingCalls", item=parent)
        assert child["to"]["uri"] == leaf.as_uri()
        notify("textDocument/didOpen", textDocument=dict(uri=leaf.as_uri(),
               languageId="verilog", version=0, text="module overlay; endmodule"))
        assert names() == {"top", "overlay"}
        assert request("textDocument/definition", **cursor) is None
        leaf.write_text("module renamed; endmodule")
        # Force a completed scan while the overlay is still open.
        (root / "rtl/more.sv").write_text("module more; endmodule")
        manifest.write_text("top.sv -F rtl/sub.f rtl/more.sv")
        refresh(manifest, 2, {"top", "overlay", "more"})
        assert request("textDocument/definition", **cursor) is None
        # Save again without a watch notification before closing.
        leaf.write_text("module saved; endmodule")
        notify("textDocument/didClose", textDocument={"uri": leaf.as_uri()})
        deadline = time.monotonic() + 5
        while names() != {"top", "saved", "more"}:
            assert time.monotonic() < deadline, names()
            time.sleep(0.02)
        leaf.unlink()
        refresh(leaf, 3, {"top", "more"})
        manifest.unlink()
        refresh(manifest, 3, {"top", "other", "more"})
    finally:
        client.close()


with TemporaryDirectory() as tmp:
    root = Path(tmp).resolve() / "project"
    (root / "rtl").mkdir(parents=True)
    (root / "target").mkdir()
    (root / "target/ignored.sv").write_text("module ignored; endmodule")
    (root.parent / "outside.sv").write_text("module outside; endmodule")
    (root / "top.sv").write_text("module top;\n  leaf u();\nendmodule")
    (root / "other.sv").write_text("module other; endmodule")
    (root / "rtl/leaf v.v").write_text("module leaf(input clk); endmodule")
    (root / "rtl/sub.f").write_text('-F sub.f\n+define+DEBUG\n-v "leaf v.v" # comment\n')
    run(root, [])
    run(root, ["rtl/sub.f"])
    run(root)
    print("one-verilog-lsp project smoke: ok")
