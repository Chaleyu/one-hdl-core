"""Build records and standard Go to Implementation, with and without SV discovery."""
import json
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory

from graph_smoke import BIN, Client, ROOT


def check(base, client, live):
    def request(method, **params):
        reply = client.wait(client.send(method, params))
        assert "result" in reply, reply
        return reply["result"]

    def jump(path, line):
        return request("textDocument/implementation", textDocument=dict(uri=path.as_uri()),
                       position=dict(line=line, character=0)) or []

    def record(root, *paths):
        return subprocess.check_output([BIN, "--source-map", *paths], cwd=root)

    a, b = base / "spinalhdl", base / "chisel"
    for root in (a, b):
        shutil.copytree(ROOT / "fixtures" / root.name, root)
    multi = base / "multi"
    for root in (a, b):
        shutil.copytree(root, multi / root.name)
    # Build outputs under target/ are intentionally not part of SV discovery.
    (a / "target").mkdir()
    rtl = a / "target/Top.v"
    (a / "Top.v").rename(rtl)
    counter, top = a / "Counter.scala", a / "Top.scala"
    output, source = b / "Counter.sv", b / "Counter.scala"
    maps = a / ".onehdl-map.json"
    opts = dict(fileLists=[], scalaWithoutFileLists=True) if live else {}
    caps = request("initialize", capabilities={}, initializationOptions=opts, workspaceFolders=[
        dict(uri=root.as_uri(), name=root.name) for root in (a, b, multi)])["capabilities"]
    assert caps["implementationProvider"] and caps["experimental"]["OneHDLEditorMap"] == 1
    client.send("initialized", {}, request=False)
    assert not jump(counter, 12)
    assert request("OneHDL/spinalhdl", uri=top.as_uri())["edges"][0]["definition"]["uri"] == counter.as_uri()
    original = record(a, "target/Top.v", "Counter.scala", "Top.scala")
    maps.write_bytes(original)
    (b / maps.name).write_bytes(record(b, "Counter.sv", "Counter.scala"))
    hit, = jump(counter, 12)
    assert hit["uri"] == rtl.as_uri() and hit["range"]["start"] == dict(line=50, character=8)
    assert jump(rtl, 50)[0]["uri"] == counter.as_uri()
    assert jump(rtl, 28)[0]["uri"] == top.as_uri()
    assert [h["range"]["start"]["line"] for h in jump(source, 14)] == [6, 9]
    assert [h["range"]["start"]["line"] for h in jump(output, 9)] == [14, 16]
    assert request("OneHDL/structure", uri=rtl.as_uri()) is None
    assert not jump(rtl, 47)  # Data.scala is not an input.
    # Reject changes to any input in the recorded group, including unsaved edits.
    contents = top.read_bytes()
    top.write_bytes(contents + b" ")
    assert not jump(rtl, 50)
    top.write_bytes(contents)
    client.send("textDocument/didOpen", dict(textDocument=dict(
        uri=counter.as_uri(), languageId="scala", version=1, text="class Changed {}")), request=False)
    assert not jump(rtl, 50)
    client.send("textDocument/didClose", dict(textDocument=dict(uri=counter.as_uri())), request=False)
    assert jump(rtl, 50)[0]["uri"] == counter.as_uri()
    # Multiple outputs and redundant groups yield deterministic, unique ranges.
    shutil.copyfile(rtl, a / "target/Other.sv")
    group = ["target/Top.v", "Counter.scala", "Top.scala"]
    maps.write_bytes(record(a, *group, *group, "target/Other.sv", "Counter.scala"))
    assert [Path(h["uri"]).name for h in jump(counter, 12)] == ["Other.sv", "Top.v"]
    data = json.loads(original)
    data["groups"][0]["scala"][0]["path"] = "../chisel/Counter.scala"
    maps.write_text(json.dumps(data), encoding="utf8")
    assert not jump(rtl, 50)
    maps.write_bytes(b"{")
    assert not jump(counter, 12)
    for path in ("../chisel/Counter.scala", str(counter), "target/Top.v"):
        result = subprocess.run([BIN, "--source-map", "target/Top.v", path], cwd=a, capture_output=True)
        assert result.returncode and not result.stdout, result
    # Same root and basenames, distinct build inputs. Bare locations only
    # identify a source within the complete set of inputs to that output.
    sc = multi / "spinalhdl/Counter.scala"
    cc = multi / "chisel/Counter.scala"
    sv = multi / "chisel/Counter.sv"
    verilog = multi / "spinalhdl/Top.v"
    manifest = multi / maps.name
    spinal = ["spinalhdl/Top.v", "spinalhdl/Counter.scala", "spinalhdl/Top.scala"]
    chisel = ["chisel/Counter.sv", "chisel/Counter.scala", "chisel/Top.scala"]
    manifest.write_bytes(record(multi, *spinal, *chisel))
    assert [h["uri"] for h in jump(sc, 12)] == [verilog.as_uri()]
    assert [h["uri"] for h in jump(verilog, 50)] == [sc.as_uri()]
    assert [h["uri"] for h in jump(verilog, 28)] == [(sc.parent / "Top.scala").as_uri()]
    assert [h["uri"] for h in jump(cc, 14)] == [sv.as_uri()] * 2
    assert [(h["uri"], h["range"]["start"]["line"]) for h in jump(sv, 9)] == [
        (cc.as_uri(), 14), (cc.as_uri(), 16)]
    previous = cc.read_bytes()
    cc.write_bytes(previous + b" ")
    assert not jump(sv, 9) and jump(verilog, 50)
    cc.write_bytes(previous)
    for extra in ([chisel[1]], [spinal[0], chisel[1]]):
        manifest.write_bytes(record(multi, *spinal, *extra))
        assert not jump(verilog, 50) and not jump(sc, 12) and not jump(cc, 12)
    # Qualified comments still work with both files in one output group.
    qualified = multi / "qualified.v"
    qualified.write_text(verilog.read_text().replace("@ Counter.scala", "@ spinalhdl/Counter.scala"))
    manifest.write_bytes(record(multi, qualified.name, *spinal[1:], chisel[1]))
    assert [h["uri"] for h in jump(qualified, 50)] == [sc.as_uri()]
    assert [h["uri"] for h in jump(sc, 12)] == [qualified.as_uri()]
    assert not jump(cc, 12)
    print("Editor navigation, build hashes, cross-root isolation and stale overlays: ok", opts)


if __name__ == "__main__":
    for live in (True, False):
        with TemporaryDirectory() as temp:
            client = Client(BIN)
            try:
                check(Path(temp).resolve(), client, live)
            finally:
                client.close()
                client.proc.wait()
