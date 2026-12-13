"""M22.4–M22.6. Exercise snapshot mappings, overloads and parameter specializations."""
import os
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory

from graph_smoke import BIN, ROOT, Client
from tools_smoke import cli

REAL = os.getenv("ONE_HDL_TEST_COMPILERS") == "1"


def types(root):
    design = cli(root, None, "--design")
    elab = design["elaboration"]
    assert not design["issues"] and not elab["issues"], design
    top = next(i for i in elab["instances"] if i["path"] == "top")
    assert top["typeIds"]["packet"] == top["typeIds"]["other"]
    packet = elab["typeCatalog"][top["typeIds"]["packet"]]
    assert packet == top["types"]["packet"] and packet["bits"] == 7
    assert [(f["name"], f["lsb"]) for f in packet["members"]] == [
        ("header", 2), ("ready", 1), ("last", 0)]
    [d] = elab["typeDiagnostics"]
    assert (d["code"], d["expected"], d["actual"]) == ("truncation", 3, 4)
    macro, label = next(u["expansions"] for u in design["preprocessing"] if u["expansions"])
    assert macro["original"] == [22, 34] and macro["expanded"] == [22, 26]
    assert [f["name"] for f in macro["frames"]] == ["FIELD", "JOIN"]
    inner = macro["frames"][1]
    assert inner["parent"] == 0 and inner["pastes"] == 1
    assert design["sources"][inner["definition"][0]]["path"] == "defs.svh"
    assert label["frames"][0]["stringifications"] == 1
    if REAL:
        subprocess.run([os.getenv("ONE_HDL_SLANG", "slang"), "--top", "top", "top.sv"],
                       cwd=root, check=True, timeout=60)
        subprocess.run([os.getenv("ONE_HDL_GHDL", "ghdl"), "-a", "--std=08", "overloads.vhd"],
                       cwd=root, check=True, timeout=60)

    client = Client(BIN)
    uri = root.as_uri()

    def rpc(method, **options):
        response = client.wait(client.send(method, options))
        assert "result" in response, response
        return response["result"]

    def lookup(file, token, offset=0):
        lines = (root/file).read_text(encoding="utf8").splitlines()
        row = next(i for i, line in enumerate(lines) if token in line)
        column = lines[row].index(token) + offset
        return rpc("OneHDL/semantic", rootUri=uri, uri=(root/file).as_uri(),
                   position=dict(line=row, character=column))

    try:
        rpc("initialize", rootUri=uri, capabilities={})
        client.send("initialized", {}, False)
        for token, offset, field in [("header.code", 0, "header"), ("header.code", 7, "code")]:
            hit = lookup("top.sv", token, offset)
            [definition] = hit["definitions"]
            assert definition["symbol"]["kind"] == "field" and definition["symbol"]["name"] == field
        [decl] = lookup("top.sv", "bus3 =")["definitions"]
        assert decl["symbol"]["range"] == dict(start=dict(line=12, character=22),
                                                end=dict(line=12, character=34))
        file = "overloads.vhd"
        for arg, ty in [("1", "integer"), ("true", "boolean"), ("enabled", "boolean")]:
            [decl] = lookup(file, f"pick({arg})")["definitions"]
            assert decl["symbol"]["signature"] == [ty]
        [decl] = lookup(file, "v.flag", 2)["definitions"]
        assert decl["symbol"]["kind"] == "field"
        doc = dict(uri=(root/file).as_uri(), languageId="vhdl", version=1,
                   text=(root/file).read_text().replace("pick(enabled)", "pick(missing)"))
        client.send("textDocument/didOpen", dict(textDocument=doc), False)
        assert lookup(file, "pick(enabled)")["state"] == "ambiguous"
        client.send("textDocument/didClose", dict(textDocument=dict(uri=doc["uri"])), False)
        assert lookup(file, "pick(enabled)")["state"] == "resolved"
    finally:
        client.close()


def recursion(root):
    design = cli(root, None, "--design")
    assert design["cycles"] and not design["elaboration"]["issues"]
    items = {i["path"]: i for i in design["elaboration"]["instances"]}
    chain = ["top.r" + ".down.next_rec"*n for n in range(3)]
    assert [items[k]["values"]["N"] for k in chain] == [2, 1, 0]
    assert len({items[k]["specializationId"] for k in chain}) == 3
    leaves = [chain[-1] + f".stop.u[{i}]" for i in (1, 2)]
    leaves += ["top.genblk1[1].probe", "top.genblk1[2].probe", "top.genblk2.extra"]
    assert len(items) == 9 and len({items[k]["specializationId"] for k in leaves}) == 1
    if REAL:
        report = cli(root, None, "--compiler-evidence", "slang")
        assert report["status"] == "matched" and not report["skipped"], report
        assert sum(c["kind"] == "binding" and c["key"][0] == "i" for c in report["checks"]) == 2
        assert {c["key"] for c in report["checks"]
                if c["kind"] == "instance" and c["status"] == "matched"} == set(items)
    source = root/"top.sv"

    def run(text):
        source.write_text(text)
        return cli(root, None, "--design")["elaboration"]

    simple = "module rec #(parameter int N=2); if(N>0) rec #(.N(N-1)) u(); endmodule"
    view = run(simple)
    assert not view["issues"] and len(view["instances"]) == 3, view
    repeated = run(simple.replace("N-1", "N"))
    assert len(repeated["instances"]) == 1 and "repeated specialization" in repeated["issues"][0]
    growing = run(simple.replace("N-1", "N+1"))
    assert growing["issues"] and len(growing["instances"]) <= 64
    siblings = run(simple.replace("N-1", "N+1") +
                   " module leaf; endmodule module top; rec first(); leaf last_ok(); endmodule")
    assert any("depth" in issue for issue in siblings["issues"]), siblings
    assert "top.last_ok" in {item["path"] for item in siblings["instances"]}
    for dim in ("[invalid:0]", "[999999:1]"):
        view = run(f"module leaf; endmodule module top; leaf u{dim}(); endmodule")
        assert view["issues"] and len(view["instances"]) == 1
    run("""module top;
        localparam MASK = 128'h1 << 100;
        wire x, y, z;
        if (MASK[100]) assign y=x;
        if (!MASK[100]) assign z=x;
    endmodule""")
    trace = cli(root, None, "--signal-trace", "top.x")
    assert [(e["from"], e["to"]) for e in trace["links"]] == [("top.x", "top.y")]


if __name__ == "__main__":
    with TemporaryDirectory() as temp:
        base = Path(temp).resolve()
        shutil.copytree(ROOT/"fixtures/semantics-advanced", base/"advanced")
        types(base/"advanced/types")
        recursion(base/"advanced/recursive")
    print("Macro origins, member and overload resolution, generate arrays and recursion passed")
