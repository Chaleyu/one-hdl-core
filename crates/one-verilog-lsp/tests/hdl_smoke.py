"""Exercise the unified server with three open documents over stdio."""
import os
from pathlib import Path
from smoke import Client

server = Path(__file__).resolve().parents[3] / "target/debug/one-verilog-lsp"
client = Client(os.environ.get("ZEN_HDL_LSP", str(server)))
leaf = "file:///leaf.v"
top = "file:///top.sv"


def request(method, **params):
    response = client.wait(client.send(method, params))
    assert "error" not in response, response
    return response["result"]


def opened(uri, language, text):
    client.send("textDocument/didOpen", {"textDocument": {
        "uri": uri, "languageId": language, "version": 1, "text": text
    }}, request=False)


def at(uri, line, character):
    return dict(textDocument={"uri": uri}, position=dict(line=line, character=character))


try:
    request("initialize", processId=None, capabilities={})
    client.send("initialized", {}, request=False)
    opened(leaf, "verilog", "module leaf #(parameter W=1)(input a, output b); endmodule")
    opened("file:///leaf.bsv", "bsv", "package leaf; endpackage")
    opened(top, "systemverilog", """module top;
  leaf #(.W(2)) u();
  leaf v(.a(a), .b(b));
  wire leaf;
endmodule""")
    point = at(top, 1, 3)
    assert request("textDocument/definition", **point)["uri"] == leaf
    assert request("textDocument/definition", **at(top, 3, 8)) is None
    refs = request("textDocument/references", **point, context={"includeDeclaration": True})
    assert len(refs) == 3, refs
    [root] = request("textDocument/prepareCallHierarchy", **at(top, 0, 8))
    [edge] = request("callHierarchy/outgoingCalls", item=root)
    assert edge["to"]["name"] == "leaf" and len(edge["fromRanges"]) == 2
    [caller] = request("callHierarchy/incomingCalls", item=edge["to"])
    assert caller["from"]["name"] == "top"
    items = request("textDocument/completion", **at(top, 3, 0))
    assert any("u_leaf(" in item["insertText"] for item in items)
    hover = request("textDocument/hover", **point)
    assert ".W(W)" in hover["contents"]["value"], hover
    existing = at(top, 2, 4)["position"]
    assert not request("textDocument/codeAction", textDocument={"uri": top},
                       range=dict(start=existing, end=existing), context={"diagnostics": []})
    pos = point["position"]
    [action] = request("textDocument/codeAction", textDocument={"uri": top},
                       range=dict(start=pos, end=pos), context={"diagnostics": []})
    [edit] = action["edit"]["changes"][top]
    assert edit["range"]["start"]["character"] == len("  leaf #(.W(2)) u("), edit
    assert ".a(a)" in edit["newText"] and ".b(b)" in edit["newText"]
    client.send("textDocument/didChange", {"textDocument": {"uri": top, "version": 2},
        "contentChanges": [{"text": "module top; leaf v(.a(a), .); endmodule"}]}, request=False)
    items = request("textDocument/completion", **at(top, 0, len("module top; leaf v(.a(a), .")))
    assert [item["label"] for item in items] == ["b"], items
    client.send("textDocument/didClose", {"textDocument": {"uri": leaf}}, request=False)
    assert request("textDocument/definition", **at(top, 0, 13)) is None
    print("one-verilog-lsp smoke: ok")
finally:
    client.close()
