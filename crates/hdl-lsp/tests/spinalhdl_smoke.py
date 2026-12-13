"""SpinalHDL navigation, mixed Scala workspaces and generated RTL source maps."""
from hashlib import sha256
import os
from pathlib import Path
from tempfile import TemporaryDirectory

from graph_smoke import BIN, Client, ROOT


def point(uri, source, token, offset=0):
    before = source[:source.index(token) + offset]
    char = len(before.split("\n")[-1].encode("utf-16-le")) // 2
    return dict(textDocument=dict(uri=uri), position=dict(line=before.count("\n"), character=char))


def run(base, client):
    def rpc(method, **params):
        reply = client.wait(client.send(method, params))
        assert "result" in reply, reply
        return reply["result"]

    def notify(method, **params):
        client.send(method, params, request=False)

    def opened(uri, source, language="scala"):
        notify("textDocument/didOpen", textDocument=dict(uri=uri, languageId=language, version=1, text=source))

    def close(uri):
        notify("textDocument/didClose", textDocument=dict(uri=uri))

    def goto(where):
        return rpc("textDocument/definition", **where)

    fixtures = ROOT / "fixtures/spinalhdl"
    counter = (fixtures / "Counter.scala").read_text(encoding="utf8")
    top = (fixtures / "Top.scala").read_text(encoding="utf8")
    a, b = base / "design", base / "other"
    for folder in (a, b):
        folder.mkdir()
        (folder / "Counter.scala").write_bytes(counter.encode())
    (a / "Top.scala").write_bytes(top.encode())
    chisel = a / "Chisel.scala"
    chisel.write_text("package demo\nimport chisel3._\nclass Counter extends Module {}\n"
                      "class ChiselOnly extends Module {}", encoding="utf8")
    src, parent = (a / "Counter.scala").as_uri(), (a / "Top.scala").as_uri()
    init = rpc("initialize", capabilities={}, workspaceFolders=[dict(name=r.name, uri=r.as_uri()) for r in (a, b)])
    caps = init["capabilities"]["experimental"]
    assert caps["OneHDLSpinalHDL"] == caps["OneHDLChisel"] == 1
    assert caps["OneHDLSourceMap"] == caps["OneHDLSpinalHDLSourceMap"] == 1
    notify("initialized")
    assert not rpc("OneHDL/chisel", uri=src)["components"]
    assert not rpc("OneHDL/spinalhdl", uri=chisel.as_uri())["components"]
    assert rpc("OneHDL/chisel", uri=chisel.as_uri())["components"][0]["dialect"] == "chisel"
    leaf = rpc("OneHDL/spinalhdl", uri=src)
    assert leaf["schema"] == 1 and leaf["version"] == 0 and not leaf["hasErrors"]
    module, = leaf["components"]
    assert module["dialect"] == "spinalhdl" and module["name"] == "Counter"
    count = next(m for m in module["members"] if m["name"] == "io.count")
    assert count["direction"] == "output" and count["width"] == "width"
    opened(parent, top)
    view = rpc("OneHDL/spinalhdl", uri=parent)
    assert [e["instance"] for e in view["edges"]] == ["first", "second"]
    assert all(e["definition"]["uri"] == src for e in view["edges"])
    ctor = point(parent, top, "Counter(8)")
    port = point(parent, top, "first.io.count", len("first.io."))
    assert goto(ctor)["uri"] == src
    assert goto(port) == dict(uri=src, range=count["selection"])
    assert "out UInt(width bits)" in rpc("textDocument/hover", **port)["contents"]["value"]
    assert [v["label"] for v in rpc("textDocument/completion", **port)] == ["enable", "count"]
    choices = {v["label"]: v["detail"] for v in rpc("textDocument/completion", **ctor)}
    assert choices["Counter"] == "SpinalHDL Component" and "ChiselOnly" not in choices
    root, = rpc("textDocument/prepareCallHierarchy", **point(parent, top, "Top"))
    edge, = rpc("callHierarchy/outgoingCalls", item=root)
    assert edge["to"]["uri"] == src and len(edge["fromRanges"]) == 2
    incoming, = rpc("callHierarchy/incomingCalls", item=edge["to"])
    assert incoming["from"]["uri"] == parent
    assert len(rpc("textDocument/references", **ctor, context={"includeDeclaration": True})) == 3

    duplicate = (a / "other/Counter.scala").as_uri()
    opened(duplicate, counter)
    assert goto(ctor) is None and not rpc("callHierarchy/outgoingCalls", item=root)
    assert all(e["definition"] is None for e in rpc("OneHDL/spinalhdl", uri=parent)["edges"])
    close(duplicate)
    assert goto(ctor)["uri"] == src
    opened(src, counter)
    notify("textDocument/didChange", textDocument=dict(uri=src, version=2),
           contentChanges=[dict(range=count["selection"], text="countNext")])
    assert goto(port) is None and rpc("OneHDL/spinalhdl", uri=src)["version"] == 2
    close(src)
    assert goto(port)["uri"] == src

    bus, device = (a / "Bus.scala").as_uri(), (a / "Device.scala").as_uri()
    opened(bus, "import spinal.core._\nclass Bus extends Bundle { val ready = in Bool() }")
    use = "import spinal.core._\nclass Device extends Component { val io = new Bus(); val r = RegNext(io.ready) }"
    opened(device, use)
    assert goto(point(device, use, "ready"))["uri"] == bus
    close(bus)
    assert goto(point(device, use, "ready")) is None

    print("SpinalHDL mixed workspaces, navigation, hierarchy and overlays: ok")
    rtl_file = Path(os.environ.get("ONE_HDL_SPINAL_RTL", fixtures / "Top.v"))
    language = "systemverilog" if rtl_file.suffix.lower() == ".sv" else "verilog"
    sv = (a / rtl_file.name).as_uri()
    verilog = rtl_file.read_bytes().decode("utf8")
    opened(sv, verilog, language)
    structure = rpc("OneHDL/structure", uri=sv)
    assert not structure["hasErrors"]
    modules = {m["name"]: m for m in structure["modules"]}
    assert set(modules) == {"Counter", "Top"}
    for component in (module, view["components"][0]):
        ports = {m["name"].replace(".", "_"): m["direction"]
                 for m in component["members"] if m["kind"] == "port"}
        rtl = modules[component["name"]]
        assert ports == {p["name"]: p["direction"] for p in rtl["portDetails"] if p["name"].startswith("io_")}
    assert [(i["name"], i["target"]) for i in modules["Top"]["instances"]] == [
        (e["instance"], e["target"]) for e in view["edges"]]
    print("SpinalHDL generated Verilog ports and instances: ok")

    def stamp(uri, text, version):
        return dict(uri=uri, version=version, sha256=sha256(text.encode()).hexdigest())

    def locations(pair, uri, position, invalid=False):
        reply = client.wait(client.send("OneHDL/sourceMap", dict(pair, uri=uri, position=position)))
        if invalid:
            assert reply["error"]["code"] == -32602, reply
            return
        result = reply["result"]
        assert result["schema"] == 1 and result["uri"] == uri
        assert result["scalaVersion"] == pair["scala"]["version"]
        assert result["rtlVersion"] == pair["rtl"]["version"]
        return result["locations"]

    def span(uri, text, fragment):
        start = point(uri, text, fragment)["position"]
        end = point(uri, text, fragment, len(fragment))["position"]
        return dict(uri=uri, range=dict(start=start, end=end))

    # Top.v includes code from both Scala files and a library source.
    rtl_stamp = stamp(sv, verilog, 1)
    child_pair = dict(scala=stamp(src, counter, 0), rtl=rtl_stamp)
    top_pair = dict(scala=stamp(parent, top, 1), rtl=rtl_stamp)
    for pair, source, statement, assignment in [
        (child_pair, counter, "count := count + 1", "count <= (count + 8'h01);"),
        (child_pair, counter, "io.count := count", "assign io_count = count;"),
        (top_pair, top, "second.io.enable := first.io.count.msb", "assign second_io_enable = first_io_count[7];"),
        (top_pair, top, "io.total := second.io.count", "assign io_total = second_io_count;"),
    ]:
        uri = pair["scala"]["uri"]
        scala_hit = span(uri, source, statement)
        rtl_hit = span(sv, verilog, assignment)
        assert locations(pair, uri, scala_hit["range"]["start"]) == [rtl_hit]
        assert locations(pair, sv, rtl_hit["range"]["end"]) == [scala_hit]

    inc = point(src, counter, "count := count")["position"]
    reg = point(sv, verilog, "count <= (count")["position"]
    assert not locations(top_pair, sv, reg)
    assert not locations(child_pair, sv, point(sv, verilog, "count <= 8'h0")["position"])
    assert not locations(child_pair, src, point(src, counter, "class Counter")["position"])
    locations(dict(child_pair, scala=stamp((b / "Counter.scala").as_uri(), counter, 0)), sv, reg, invalid=True)
    locations(dict(child_pair, rtl=stamp(sv, verilog + " ", 1)), src, inc, invalid=True)
    locations(dict(child_pair, scala=stamp(src, counter + " ", 0)), sv, reg, invalid=True)
    opened(duplicate, counter)
    locations(child_pair, sv, reg, invalid=True)
    close(duplicate)

    # A UTF-16 edit of the generator comment moves the link to a different line.
    tag = span(sv, verilog, "// @ Counter.scala l13")["range"]
    replacement = "// @ Counter.scala l15"
    edited = verilog.replace("// @ Counter.scala l13", replacement)
    notify("textDocument/didChange", textDocument=dict(uri=sv, version=2),
           contentChanges=[dict(range=tag, text=replacement)])
    locations(child_pair, src, inc, invalid=True)
    current = dict(child_pair, rtl=stamp(sv, edited, 2))
    assert not locations(current, src, inc)
    output = span(src, counter, "io.count := count")
    assert locations(current, sv, reg) == [output]
    assert locations(current, src, output["range"]["start"]) == [
        span(sv, edited, "assign io_count = count;"), span(sv, edited, "count <= (count + 8'h01);")]
    close(sv)

    # Reject textual lookalikes, out-of-range locations and path traversal.
    sample = """module Test;
  string s = "// @ Counter.scala l13";
  // @ Counter.scala l13
  /* // @ Counter.scala l13 */
  assign x = y; // @ ../Counter.scala l13
  assign y = z; // @ Counter.scala l99999
  assign z = x; // @ Counter.scala l10
endmodule"""
    opened(sv, sample, language)
    bad = dict(child_pair, rtl=stamp(sv, sample, 1))
    assert not locations(bad, src, inc)
    for token in ("assign y", "assign z"):
        assert not locations(bad, sv, point(sv, sample, token)["position"])
    close(sv)

    # A whole-line annotation must return a UTF-16 span, including non-BMP text.
    unicode_src = counter.replace("count := count + 1", "count := count + 1 /* 🚀 */  ").replace("\n", "\r\n")
    opened(src, unicode_src)
    opened(sv, verilog, language)
    locations(child_pair, sv, reg, invalid=True)
    unicode_pair = dict(child_pair, scala=stamp(src, unicode_src, 1))
    assert locations(unicode_pair, sv, reg) == [span(src, unicode_src, "count := count + 1 /* 🚀 */")]
    print("SpinalHDL bidirectional maps, ambiguity, UTF-16 ranges and stale snapshots: ok")


if __name__ == "__main__":
    with TemporaryDirectory() as temp:
        client = Client(BIN)
        try:
            run(Path(temp).resolve(), client)
        finally:
            client.close()
            client.proc.wait()
