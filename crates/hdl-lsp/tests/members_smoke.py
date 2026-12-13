"""Exercise declaration details, scoped navigation and read-only code generation over stdio."""
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

from graph_smoke import BIN, Client

COUNTER = """module counter #(
    parameter WIDTH = 8
)(
    input logic clk, rst_n,
    output logic [WIDTH-1:0] count
);
endmodule"""
TOP = """module top;
    logic clk, rst_n;
    logic [15:0] q;
    counter #(.WIDTH(16)) u(.clk(clk), /* keep */ .count(q)), v(.count(q));
    always_comb begin : shadow
        logic q;
        q = clk;
    end
endmodule"""
client = Client(BIN)


def request(method, **params):
    reply = client.wait(client.send(method, params))
    assert "result" in reply, reply
    return reply["result"]


def notify(method, **params):
    client.send(method, params, request=False)


def opened(uri, source):
    notify("textDocument/didOpen", textDocument=dict(uri=uri, languageId="systemverilog", version=1, text=source))


def change(uri, version, text, span=None):
    edit = {"text": text}
    if span is not None:
        edit["range"] = span
    notify("textDocument/didChange", textDocument=dict(uri=uri, version=version), contentChanges=[edit])


def pos(line, col):
    return dict(line=line, character=col)


def point(uri, source, line, token, offset=0):
    return dict(textDocument=dict(uri=uri), position=pos(line, source.splitlines()[line].index(token)+offset))


def definition(where):
    return request("textDocument/definition", **where)


def refs(where, include=False):
    return request("textDocument/references", **where, context=dict(includeDeclaration=include))


def action(where):
    return request("textDocument/codeAction", textDocument=where["textDocument"],
                   range=dict(start=where["position"], end=where["position"]), context=dict(diagnostics=[]))


def compile_sv(source, name):
    slang = os.environ.get("ONE_HDL_SLANG")
    if not slang:
        return
    with TemporaryDirectory() as tmp:
        path = Path(tmp) / "example.sv"
        path.write_text(source, encoding="utf8")
        subprocess.run([slang, "--top", name, str(path)], check=True)


def exercise(base):
    a, b = base / "a", base / "b"
    a.mkdir()
    b.mkdir()
    folders = [dict(name=root.name, uri=root.as_uri()) for root in [a, b]]
    info = request("initialize", workspaceFolders=folders, initializationOptions={"fileLists": []},
                   capabilities={"workspace": {"workspaceEdit": {"documentChanges": True}}})
    assert info["capabilities"]["experimental"]["OneHDLGenerate"] == 1
    notify("initialized")
    leaf, top, other = [(r / f).as_uri() for r, f in [(a, "counter.sv"), (a, "top.sv"), (b, "counter.sv")]]
    opened(leaf, COUNTER)
    opened(other, COUNTER)
    opened(top, TOP)
    module, = request("OneHDL/structure", uri=leaf)["modules"]
    clk, rst, count = module["portDetails"]
    width, = module["parameterDetails"]
    assert clk["direction"] == rst["direction"] == "input" and rst["dataType"] == "logic"
    assert count["packedDimensions"] == ["[WIDTH-1:0]"] and width["defaultExpression"] == "8"
    p = point(top, TOP, 3, ".count", 1)
    w = point(top, TOP, 3, ".WIDTH", 1)
    assert definition(p) == {"uri": leaf, "range": count["selection"]}
    assert definition(w) == {"uri": leaf, "range": width["selection"]}
    for token in [".WIDTH(", ".clk("]:
        value = point(top, TOP, 3, token, len(token))
        assert not request("textDocument/completion", **value)
    assert "output logic [WIDTH-1:0] count" in request("textDocument/hover", **p)["contents"]["value"]
    assert "parameter WIDTH = 8" in request("textDocument/hover", **w)["contents"]["value"]
    assert len(refs(w, True)) == 2  # Shared #(.WIDTH(...)) is a single reference.
    assert len(refs(point(leaf, COUNTER, 4, "count"))) == 2
    assert refs(point(other, COUNTER, 4, "count")) == []
    local = point(top, TOP, 3, "(q)", 1)
    shadow = point(top, TOP, 6, "q =")
    assert definition(local)["range"]["start"]["line"] == 2
    assert definition(shadow)["range"]["start"]["line"] == 5
    assert len(refs(local)) == 2 and len(refs(shadow, True)) == 2

    # Multi-root isolation and same-root ambiguity, restored on close.
    dup = (a / "dup.sv").as_uri()
    opened(dup, COUNTER)
    assert definition(p) is None and refs(w) is None and not action(p)
    notify("textDocument/didClose", textDocument=dict(uri=dup))
    assert definition(p)["uri"] == leaf
    change(leaf, 2, "total", count["selection"])
    assert definition(p) is None and not action(p)
    change(leaf, 3, COUNTER)
    assert definition(p)["uri"] == leaf
    change(leaf, 4, "16", dict(start=pos(1, 22), end=pos(1, 23)))
    full = COUNTER.replace("= 8", "= 16")
    after = request("OneHDL/structure", uri=leaf)
    assert after["modules"][0]["parameterDetails"][0]["defaultExpression"] == "16"
    change(leaf, 5, full)
    assert request("OneHDL/structure", uri=leaf) == dict(after, version=5)
    change(leaf, 6, COUNTER)

    # Apply the single versioned insertion to an in-memory copy, then undo it.
    fix, = action(p)
    assert "rst_n" in fix["title"]
    edit, = fix["edit"]["documentChanges"]
    assert edit["textDocument"] == dict(uri=top, version=1)
    insert, = edit["edits"]
    assert insert["range"]["start"] == insert["range"]["end"]
    assert insert["newText"].strip() == ",\n        .rst_n(rst_n)"
    change(top, 2, insert["newText"], insert["range"])
    assert not action(p)
    updated = request("OneHDL/structure", uri=top)
    assert not updated["hasErrors"] and updated["modules"][0]["instances"][0]["connected"] == ["clk", "count", "rst_n"]
    change(top, 3, TOP)
    assert action(p)[0]["edit"]["documentChanges"][0]["textDocument"]["version"] == 3
    for version, ports in enumerate([".*", "clk, rst_n, q", ".clk(clk), .*", ".clk(clk), .clk(clk)",
                                     ".clk(clk), .", ".missing(q)", "/* keep */"], 4):
        text = f"module top; counter u({ports}); endmodule"
        change(top, version, text)
        assert not action(point(top, text, 0, "counter")), ports
    text = "module top; counter #() u(.clk(clk), .); endmodule"
    change(top, 11, text)
    items = request("textDocument/completion", **point(top, text, 0, ", .", 3))
    assert [i["label"] for i in items] == ["rst_n", "count"]
    assert "[WIDTH-1:0]" in items[1]["detail"]
    params = request("textDocument/completion", **point(top, text, 0, "#(", 2))
    assert params[0]["label"] == "WIDTH" and "= 8" in params[0]["detail"]

    query = dict(uri=leaf, version=6, position=pos(0, 8))
    for style, value in [("sameName", "WIDTH"), ("literalDefaults", "8")]:
        inst = request("OneHDL/generate", **query, kind="instance", parameterStyle=style)
        assert inst["version"] == 6 and inst["uri"] == leaf and not inst["warnings"]
        assert f".WIDTH({value})" in inst["text"]
        parent = "module parent; localparam WIDTH=8; logic clk,rst_n; logic [7:0] count;\n"
        compile_sv(COUNTER + "\n" + parent + inst["text"] + "\nendmodule", "parent")
        tb = request("OneHDL/generate", **query, kind="testbench", parameterStyle=style)
        assert not tb["warnings"] and "logic [WIDTH-1:0] count;" in tb["text"]
        assert "always" not in tb["text"] and "initial" not in tb["text"]
        compile_sv(COUNTER + "\n" + tb["text"], "tb_counter")
    change(leaf, 7, COUNTER.replace("= 8", "= 9"))
    stale = client.wait(client.send("OneHDL/generate", dict(query, kind="instance")))
    assert stale["error"]["code"] == -32602
    assert not list(base.rglob("*.sv")), "preview wrote files"
    # Switch between two disk declarations without closing the caller.
    for name, source in [("counter.sv", COUNTER), ("dup.sv", COUNTER), ("top.sv", TOP)]:
        (a / name).write_text(source, encoding="utf8")
    change(top, 12, TOP)

    def configure(revision, names):
        units = [dict(path=name, library=lib, origin="filelist", language="systemverilog") for name, lib in names]
        request("OneHDL/project", rootUri=a.as_uri(),
                input=dict(schema=1, revision=revision, target="design", sources=units))

    sources = [("counter.sv", "primary"), ("dup.sv", "secondary")]
    configure(20, sources + [("top.sv", "primary")])
    assert definition(p)["uri"] == leaf
    configure(21, sources + [("top.sv", "secondary")])
    assert definition(p)["uri"] == dup
    assert refs(point(leaf, COUNTER, 4, "count")) == []
    configure(22, [("top.sv", "secondary")])
    assert definition(p) is None
    configure(23, [("top.sv", "primary"), sources[0]])
    assert definition(p)["uri"] == leaf
    notify("textDocument/didClose", textDocument=dict(uri=leaf))
    assert "WIDTH = 8" in request("textDocument/hover", **w)["contents"]["value"]
    print("member navigation, scope, versioned edits and generation: ok")
    if not os.environ.get("ONE_HDL_SLANG"):
        print("Slang compile skipped (set ONE_HDL_SLANG to enable)")


if __name__ == "__main__":
    try:
        with TemporaryDirectory() as folder:
            exercise(Path(folder).resolve())
    finally:
        client.close()
