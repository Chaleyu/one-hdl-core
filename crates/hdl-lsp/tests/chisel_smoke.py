"""Scala 2/3, Chisel workspace navigation and versioned CIRCT source maps."""
from hashlib import sha256
import os
import time
from pathlib import Path
from tempfile import TemporaryDirectory

from graph_smoke import BIN, Client, ROOT

FIXTURES = ROOT / "fixtures/chisel"
counter = (FIXTURES / "Counter.scala").read_text(encoding="utf8")
top = (FIXTURES / "Top.scala").read_text(encoding="utf8")
rtl = Path(os.environ.get("ONE_HDL_CHISEL_RTL", FIXTURES / "Counter.sv")).read_text(encoding="utf8")


def pos(line, character=0):
    return dict(line=line, character=character)


def point(uri, source, token, offset=0):
    before = source[:source.index(token) + offset]
    char = len(before.split("\n")[-1].encode("utf-16-le")) // 2
    return dict(textDocument=dict(uri=uri), position=pos(before.count("\n"), char))


def stamp(uri, text, version=0):
    return dict(uri=uri, version=version, sha256=sha256(text.encode()).hexdigest())


def run(base, client):
    a, b = base / "design", base / "other"
    a.mkdir()
    b.mkdir()
    for folder in (a, b):
        (folder / "Counter.scala").write_bytes(counter.encode())
    (a / "Top.scala").write_bytes(top.encode())
    (a / "Counter.sv").write_bytes(rtl.encode())
    src = (a / "Counter.scala").as_uri()
    other = (b / "Counter.scala").as_uri()
    parent = (a / "Top.scala").as_uri()
    sv = (a / "Counter.sv").as_uri()
    diagnostics = []

    def rpc(method, invalid=False, **params):
        rid = client.send(method, params)
        while True:
            msg = client.read()
            if msg.get("method") == "textDocument/publishDiagnostics":
                diagnostics.append(msg["params"]["uri"])
            if msg.get("id") == rid:
                break
        if invalid:
            assert msg["error"]["code"] == -32602, msg
            return
        assert "result" in msg, msg
        return msg["result"]

    def notify(method, **params):
        client.send(method, params, request=False)

    def opened(uri, text, language="scala"):
        notify("textDocument/didOpen", textDocument=dict(uri=uri, languageId=language, version=1, text=text))

    def changed(uri, version, text, span=None):
        change = dict(text=text)
        if span is not None:
            change["range"] = span
        notify("textDocument/didChange", textDocument=dict(uri=uri, version=version), contentChanges=[change])

    def close(uri):
        notify("textDocument/didClose", textDocument=dict(uri=uri))

    def goto(where):
        return rpc("textDocument/definition", **where)

    caps = rpc("initialize", capabilities={}, workspaceFolders=[dict(name=r.name, uri=r.as_uri()) for r in (a,b)])
    experimental = caps["capabilities"]["experimental"]
    assert experimental["OneHDLChisel"] == experimental["OneHDLSourceMap"] == 1
    notify("initialized")
    assert rpc("OneHDL/structure", uri=src) is None
    assert rpc("OneHDL/chisel", uri=sv) is None
    assert [s["path"] for s in rpc("OneHDL/project", rootUri=a.as_uri())["sources"]] == ["Counter.sv"]
    sv_input = dict(schema=1, revision=10, target="design", sources=[
        dict(path="Counter.sv", language="systemverilog", library="work", origin="filelist")])
    rpc("OneHDL/project", rootUri=a.as_uri(), input=sv_input)
    initial = rpc("OneHDL/chisel", uri=src)
    assert initial["version"] == 0 and not initial["hasErrors"]
    assert [c["name"] for c in initial["components"]] == ["Counter"]
    assert initial["components"][0]["members"][3]["width"] == "width"
    assert len(rpc("OneHDL/chisel", uri=parent)["edges"]) == 2
    assert len([s for s in rpc("workspace/symbol", query="Counter") if s["location"]["uri"].endswith(".scala")]) == 2

    opened(parent, top)
    symbol, = rpc("textDocument/documentSymbol", textDocument=dict(uri=parent))
    assert symbol["name"] == "Top" and [s["name"] for s in symbol["children"]] == ["counter", "another", "data"]
    leaf = point(parent, top, "Counter(8)")
    field = point(parent, top, "io.count", 3)
    assert goto(leaf)["uri"] == src
    assert goto(field) == dict(uri=src, range=initial["components"][0]["members"][3]["selection"])
    assert "Output(UInt(width.W))" in rpc("textDocument/hover", **field)["contents"]["value"]
    assert "width: Int = 8" in rpc("textDocument/hover", **leaf)["contents"]["value"]
    assert [i["label"] for i in rpc("textDocument/completion", **field)] == ["enable", "count"]
    assert any(i["label"] == "Counter" for i in rpc("textDocument/completion", **leaf))
    root, = rpc("textDocument/prepareCallHierarchy", **point(parent, top, "Top"))
    edge, = rpc("callHierarchy/outgoingCalls", item=root)
    assert edge["to"]["uri"] == src and len(edge["fromRanges"]) == 2
    incoming, = rpc("callHierarchy/incomingCalls", item=edge["to"])
    assert incoming["from"]["uri"] == parent
    assert len(rpc("textDocument/references", **leaf, context={"includeDeclaration": True})) == 3

    # Real incompletely typed receiver, then an incremental restoration.
    changed(parent, 2, top.replace("io.count", "io."))
    assert [i["label"] for i in rpc("textDocument/completion", **field)] == ["enable", "count"]
    assert not rpc("callHierarchy/outgoingCalls", item=root)
    changed(parent, 3, "count", dict(start=field["position"], end=field["position"]))
    assert goto(field)["uri"] == src
    assert rpc("OneHDL/chisel", uri=parent)["version"] == 3
    close(parent)
    assert rpc("OneHDL/chisel", uri=parent)["version"] == 0

    plain = (a / "Plain.scala").as_uri()
    unknown = (a / "Unknown.txt").as_uri()
    opened(plain, "class Other extends Module { val x = 1 }")
    opened(unknown, "package Test; endpackage", "plaintext")
    assert not rpc("textDocument/documentSymbol", textDocument=dict(uri=plain))
    assert not rpc("textDocument/documentSymbol", textDocument=dict(uri=unknown))
    assert not rpc("textDocument/completion", textDocument=dict(uri=unknown), position=pos(0))
    close(unknown)
    close(plain)
    bundle = (a / "Bus.scala").as_uri()
    opened(bundle, "import chisel3._\nclass Bus extends Bundle { val valid = Input(Bool()) }")
    use = "import chisel3._\nclass Device extends Module { val io = IO(new Bus); val r = RegNext(io.valid) }"
    opened(plain, use)
    assert goto(point(plain, use, "valid"))["uri"] == bundle
    close(bundle)
    assert goto(point(plain, use, "valid")) is None

    q = dict(scala=stamp(src, counter), rtl=stamp(sv, rtl))
    hit = point(sv, rtl, "Counter.scala:15:22, :17:20")["position"]
    back = rpc("OneHDL/sourceMap", **q, uri=sv, position=hit)
    assert [v["range"]["start"] for v in back["locations"]] == [pos(14,21), pos(16,19)]
    assert all(v["uri"] == src for v in back["locations"])
    forward = rpc("OneHDL/sourceMap", **q, uri=src, position=pos(14, 6))
    assert len(forward["locations"]) >= 2 and hit["line"] in [v["range"]["start"]["line"] for v in forward["locations"]]
    assert all(v["uri"] == sv for v in forward["locations"])
    rpc("OneHDL/sourceMap", invalid=True, **dict(q, scala=stamp(other, counter)), uri=sv, position=hit)
    rpc("OneHDL/sourceMap", invalid=True, **dict(q, rtl=stamp(sv, rtl+" ")), uri=src, position=pos(14))
    duplicate = (a / "nested/Counter.scala").as_uri()
    opened(duplicate, counter)
    current_root, = rpc("textDocument/prepareCallHierarchy", **point(parent, top, "Top"))
    assert goto(leaf) is None and not rpc("callHierarchy/outgoingCalls", item=current_root)
    rpc("OneHDL/sourceMap", invalid=True, **q, uri=sv, position=hit)
    close(duplicate)
    opened(src, counter)
    rpc("OneHDL/sourceMap", invalid=True, **q, uri=sv, position=hit)
    changed(src, 2, counter.replace("class Counter", "class Other"))
    assert goto(leaf) is None
    rpc("OneHDL/sourceMap", invalid=True, **dict(q, scala=stamp(src, counter, 2)), uri=sv, position=hit)
    close(src)
    assert goto(leaf)["uri"] == src
    fake = 'module Foo; string s = "// Counter.scala:15:22"; endmodule'
    opened(sv, fake, "systemverilog")
    assert not rpc("OneHDL/sourceMap", **dict(q, rtl=stamp(sv, fake, 1)), uri=src, position=pos(14))["locations"]
    close(sv)

    (a / "Counter.scala").write_bytes(counter.replace("class Counter", "class Other").encode())
    notify("workspace/didChangeWatchedFiles", changes=[dict(uri=src, type=2)])
    deadline = time.monotonic() + 5
    while goto(leaf) is not None:
        assert time.monotonic() < deadline, "Scala watcher did not refresh"
        time.sleep(0.02)
    assert not set(diagnostics) - {sv}, diagnostics
    print("Chisel Scala 2/3, hierarchy, scoped lookup, overlays and CIRCT mapping: ok")


if __name__ == "__main__":
    with TemporaryDirectory() as temp:
        client = Client(BIN)
        try:
            run(Path(temp).resolve(), client)
        finally:
            client.close()
            client.proc.wait()
