"""M23 directed signal graphs, overlays, budgets and independent Slang edges."""
import json
import os
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory
from unittest.mock import patch

from graph_smoke import BIN, ROOT, Client
from tools_smoke import cli


def edges(result):
    return {(e["from"], e["to"]) for e in result["links"]}


def trace(root, signal="top.mid", *args, code=0, env=None):
    return cli(root, env, "--signal-trace", signal, *args, code=code)


def hierarchy(root):
    result = trace(root)
    assert result["verification"] is None and not result["truncated"]
    assert len(result["nodes"]) == 15 and len(result["links"]) == 14
    assert {n["bits"] for n in result["nodes"]} == {4}
    assert {s["reason"] for s in result["stops"]} == {"open-port"}
    assert len(result["stops"]) == 2
    link = next(n for n in result["nodes"] if n["path"] == "top.first.link")
    # The function argument called link is a different symbol.
    assert link["range"]["start"]["line"] == 4
    design = cli(root, None, "--design")
    assert design["semantics"]["symbols"][link["symbol"]]["kind"] == "signal"
    assert result["snapshotDigest"] == design["snapshotDigest"]
    drivers = cli(root, None, "--signal-drivers", "top.mid")
    loads = cli(root, None, "--signal-loads", "top.mid")
    assert len(drivers["drivers"]) == 4 and not drivers["loads"]
    assert len(loads["loads"]) == 10 and not loads["drivers"]
    assert ("top.src", "top.first.din") in edges(drivers)
    assert ("top.second.dout", "top.dst") in edges(loads)
    assert edges(result) == edges(drivers) | edges(loads)
    for index in range(2):
        pin = f"top.taps[{index}].probe.din"
        assert ("top.mid", pin) in edges(loads)
        upstream = cli(root, None, "--signal-drivers", pin)
        assert len(upstream["links"]) == 5 and not upstream["loads"]
        assert all("second" not in n for n in upstream["drivers"])
    shallow = trace(root, "top.mid", "--max-depth", "1", code=2)
    assert shallow["truncated"] and len(shallow["links"]) == 4
    limited = trace(root, "top.mid", "--max-links", "2", code=2)
    assert limited["truncated"] and len(limited["links"]) == 2
    for args in [("mid",), ("top.missing",), ("top.src", "--max-depth", "129"),
                 ("top.mid", "--max-links", "0"), ("top.mid", "--max-links", "4097")]:
        assert trace(root, *args, code=2) is None
    return result


def boundaries(root):
    root.mkdir()
    file = root/"top.sv"

    def case(text, signal="top.x", code=0):
        file.write_bytes(text.encode())
        return trace(root, signal, code=code)

    cycle = case("module top; wire x,y; assign y=x; assign x=y; endmodule")
    assert cycle["cycleDetected"] and len(cycle["links"]) == 2 and not cycle["truncated"]
    diamond = case("module top; wire x,a,b,y; assign a=x; assign b=x; assign y=a; assign y=b; endmodule")
    assert not diamond["cycleDetected"] and diamond["multipleDrivers"] == ["top.y"]
    assert len(diamond["links"]) == 4
    assert edges(case("module top; wire x; wire y=x; endmodule")) == {("top.x", "top.y")}
    assert not edges(case("module top; wire x,y; if (0) begin : g assign y=x; end endmodule"))
    assert not edges(case("module top; wire x,y; if (1) begin : g wire x; assign y=x; end endmodule"))
    for text, reason in [
        ("module top; wire x,y; assign y=~x; endmodule", "opaque-assignment"),
        ("module top; logic x,y; always_comb y=x; endmodule", "procedural-assignment"),
        ("module top; wire x; missing u(.i(x)); endmodule", "unresolved-instance"),
        ("module top; wire x; leaf u(.*); endmodule module leaf(input x); endmodule", "ambiguous-port-map"),
        ("module top; wire x; leaf u(.i(x)); endmodule module leaf(inout i); endmodule", "unknown-direction"),
        ("module top; wire x; leaf u(.i(!x)); endmodule module leaf(input i); endmodule", "opaque-actual"),
    ]:
        result = case(text, code=2)
        assert not result["links"] and reason in {s["reason"] for s in result["stops"]}, result
    file.unlink()
    (root/"top.vhd").write_text(
        "entity leaf is port(x:in bit; y:out bit); end; architecture rtl of leaf is begin y <= x; end;\n"
        "entity top is port(A:in bit; B:out bit); end; architecture rtl of top is begin "
        "u: entity work.leaf port map(x=>A, y=>B); end;\n")
    assert edges(trace(root, "top.a")) == {("top.a", "top.u.x"), ("top.u.x", "top.u.y"), ("top.u.y", "top.b")}


def live(root, env, expected=None, mutate=False):
    with patch.dict(os.environ, env, clear=True):
        client = Client(BIN)

    def rpc(method, **params):
        return client.wait(client.send(method, params))

    try:
        uri = root.as_uri()
        caps = rpc("initialize", capabilities={}, rootUri=uri)["result"]["capabilities"]
        assert caps["experimental"]["OneHDLSignalTrace"] == 1
        client.send("initialized", {}, False)
        design = rpc("OneHDL/design", rootUri=uri)["result"]
        query = dict(rootUri=uri, signal="top.mid" if expected else "top.x",
                     snapshotDigest=design["snapshotDigest"], inputDigest=design["inputDigest"])
        method = "OneHDL/signalTrace"
        if mutate:
            response = rpc(method, **query, verifySlang=True)
            assert "changed during" in response["error"]["message"], response
            return
        if expected is None:
            assert rpc(method, **query, verifySlang=True)["result"]["verification"]["matched"] == 1
            return
        assert rpc(method, **query)["result"] == expected
        for key, suffix in [("drivers", "Drivers"), ("loads", "Loads")]:
            r = rpc("OneHDL/signal"+suffix, **query)["result"]
            assert r[key] == expected[key]
        for extra in [dict(maxDepth=0), dict(snapshotDigest="bad"), dict(inputDigest="bad"),
                      dict(verifySlang=True), dict(executable="unsafe"), dict(signal="top.fake")]:
            assert rpc(method, **dict(query, **extra))["error"]["code"] == -32602
        top = root/"top.sv"
        buffer = dict(uri=top.as_uri(), version=3, languageId="systemverilog",
                      text=top.read_text().replace("second(mid", "second(src"))
        client.send("textDocument/didOpen", dict(textDocument=buffer), False)
        changed = rpc("OneHDL/design", rootUri=uri)["result"]
        assert "error" in rpc(method, **query)
        now = rpc(method, **dict(query, snapshotDigest=changed["snapshotDigest"]))["result"]
        assert "top.dst" not in now["loads"] and now["openVersions"] == {top.as_uri(): 3}
        client.send("textDocument/didClose", dict(textDocument=dict(uri=top.as_uri())), False)
        assert rpc(method, **query)["result"] == expected
    finally:
        client.close()


def compiler(base):
    fake = base/("compiler.exe" if os.name == "nt" else "compiler")
    subprocess.run(["rustc", "--edition=2021", Path(__file__).parent/"fixtures/evidence.rs", "-o", fake], check=True)
    root = base/"compiler-test"
    root.mkdir()
    path = root/"top.sv"
    path.write_text("module top; wire x,y,z; assign y=x; endmodule")
    members = [dict(name=name, kind="Net", addr=i) for i, name in enumerate("xyz", 1)]
    assign = dict(kind="Assignment", left=dict(kind="NamedValue", symbol="2 y"),
                  right=dict(kind="NamedValue", symbol="1 x"))
    members.append(dict(kind="ContinuousAssign", assignment=assign))
    body = dict(name="top", kind="InstanceBody", source_file="top.sv", source_line=1, source_column=8,
                members=members)
    ast = dict(design=dict(kind="Root", members=[dict(kind="Instance", name="top", body=body)]),
               definitions=[])
    env = dict(os.environ, ONE_HDL_SLANG=str(fake), ONE_HDL_LSP_TOOLS="slang", TEST_AST=json.dumps(ast))
    live(root, env)
    assign["left"]["symbol"] = "3 z"
    result = trace(root, "top.x", "--verify-slang", env=dict(env, TEST_AST=json.dumps(ast)), code=1)
    verify = result["verification"]
    assert verify["coreOnly"] == [["top.x", "top.y", "assign"]]
    assert verify["slangOnly"] == [["top.x", "top.z", "assign"]]
    assert edges(result) == {("top.x", "top.y")}
    for bad in [dict(TEST_AST="{}"), dict(ONE_HDL_SLANG=str(base/"missing"))]:
        r = trace(root, "top.x", "--verify-slang", env=dict(env, **bad), code=2)
        assert r["status"] == "blocked" and len(r["links"]) == 1
    live(root, dict(env, CHANGE_DURING_TEST=str(path)), mutate=True)


if __name__ == "__main__":
    with TemporaryDirectory() as temp:
        base = Path(temp).resolve()
        root = base/"project"
        shutil.copytree(ROOT/"fixtures/trace", root)
        live(root, dict(os.environ, ONE_HDL_LSP_TOOLS=""), hierarchy(root))
        boundaries(base/"boundaries")
        compiler(base)
        if os.getenv("ONE_HDL_TEST_COMPILERS") == "1":
            for mode, count in [("trace", 14), ("drivers", 4), ("loads", 10)]:
                report = cli(root, None, "--signal-"+mode, "top.mid", "--verify-slang")
                verification = report["verification"]
                assert verification["status"] == "matched" and verification["matched"] == count
            assert not (root/".one-hdl").exists()
    print("Signal paths, directed traversal, budgets, overlays and Slang edge comparison passed")
