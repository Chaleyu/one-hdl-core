"""Regression check for two folders with duplicate module names and unsaved edits."""
from pathlib import Path
import os
from tempfile import TemporaryDirectory
from smoke import Client

binary = Path(__file__).resolve().parents[3] / "target/debug/one-verilog-lsp"
client = Client(os.environ.get("ONE_VERILOG_LSP", str(binary)))


def rpc(method, **params):
    response = client.wait(client.send(method, params))
    assert "error" not in response, response
    return response["result"]


def notify(method, **params):
    client.send(method, params, request=False)


with TemporaryDirectory() as tmp:
    try:
        roots = [Path(tmp).resolve() / x for x in ("rtl", "rtl-two", "rtl/sub")]
        for root in roots:
            root.mkdir(parents=True)
            (root / "shared.sv").write_text("module shared(input clk); endmodule")
        info = rpc("initialize", processId=None, capabilities={},
                   workspaceFolders=[dict(name=r.name, uri=r.as_uri()) for r in roots])
        assert info["serverInfo"]["name"] == "one-verilog-lsp"
        assert info["capabilities"]["experimental"]["oneVerilogStructure"] == 1
        notify("initialized")
        for root in roots:
            uri = (root / "top.sv").as_uri()
            doc = dict(uri=uri)
            prefix = "  /* 中文 🚀 */ shared "
            text = "module top;\r\n" + prefix + "u_rx(.clk(c));\r\nendmodule"
            notify("textDocument/didOpen", textDocument=dict(
                uri=uri, version=1, languageId="systemverilog", text=text))
            start = len(prefix.encode("utf-16-le")) // 2
            pos = dict(line=1, character=start-5)
            loc = rpc("textDocument/definition", textDocument=doc, position=pos)
            assert loc["uri"] == (root / "shared.sv").as_uri(), loc
            span = dict(start=dict(line=1, character=start), end=dict(line=1, character=start+4))
            notify("textDocument/didChange", textDocument=dict(uri=uri, version=2),
                   contentChanges=[dict(range=span, text="u_new")])
            data = rpc("oneVerilog/structure", uri=uri)
            assert data["schema"] == 1 and data["version"] == 2 and not data["hasErrors"], data
            instance, = data["modules"][0]["instances"]
            assert instance["name"] == "u_new" and instance["selection"]["start"] == span["start"]
            assert instance["connected"] == ["clk"] and not instance["generated"]
            assert not (root / "top.sv").exists()
            notify("textDocument/didChange", textDocument=dict(uri=uri, version=3),
                   contentChanges=[dict(text="module top; for(genvar j=0;j<2;j++) begin:g shared u(); end endmodule")])
            assert rpc("oneVerilog/structure", uri=uri)["modules"][0]["instances"][0]["generated"]
            notify("textDocument/didClose", textDocument=doc)
            assert rpc("oneVerilog/structure", uri=uri) is None
        print("structure v1, UTF-16 incremental edits, generated instances and root isolation: ok")
    finally:
        client.close()
