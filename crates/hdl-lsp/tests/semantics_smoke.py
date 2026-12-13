"""M18–M21 end-to-end active source, instance and binding contract."""
from pathlib import Path
from tempfile import TemporaryDirectory
import os
import shutil
import subprocess

from graph_smoke import BIN, ROOT, Client
from tools_smoke import cli


def paths(report):
    return {i["path"]: i for i in report["elaboration"]["instances"]}


def position(text, word):
    line = next(i for i, s in enumerate(text.splitlines()) if word in s)
    return dict(line=line, character=text.splitlines()[line].index(word))


def live(root, disk):
    client = Client(BIN)

    def request(method, **kwargs):
        response = client.wait(client.send(method, kwargs))
        assert "result" in response, response
        return response["result"]

    try:
        folder = root.as_uri()
        caps = request("initialize", capabilities={}, workspaceFolders=[dict(name="semantic", uri=folder)])
        for name in ("Elaboration", "Types", "Preprocessor", "Semantics"):
            assert caps["capabilities"]["experimental"]["OneHDL"+name] == 1
        client.send("initialized", {}, False)
        opts = dict(rootUri=folder)
        assert request("OneHDL/design", **opts) == disk
        top = root/"top.sv"
        lane = root/"lane.sv"
        lookup = dict(**opts, uri=top.as_uri(), snapshotDigest=disk["snapshotDigest"],
                      position=position(top.read_text(), "lane #"))
        binding = request("OneHDL/semantic", **lookup)
        assert binding["state"] == "resolved" and binding["definitions"][0]["uri"] == lane.as_uri()
        alias = request("OneHDL/semantic", **opts, uri=top.as_uri(),
                        position=position(top.read_text(), "octet_t"))
        assert alias["definitions"][0]["uri"] == (root/"types.sv").as_uri()
        # Function argument shadows the module-level vector.
        arg = position(lane.read_text(), "return data")
        arg["character"] += 7
        info = request("OneHDL/semantic", **opts, uri=lane.as_uri(), position=arg)
        assert info["definitions"][0]["symbol"]["kind"] == "port" and len(info["references"]) == 1
        header = root/"width.svh"
        doc = dict(uri=header.as_uri())
        client.send("textDocument/didOpen", dict(textDocument=dict(
            doc, languageId="systemverilog", version=1,
            text=header.read_text().replace("LANES 2", "LANES 3"))), False)
        changed = request("OneHDL/design", **opts)
        assert changed["inputDigest"] == disk["inputDigest"] != changed["snapshotDigest"]
        assert paths(changed)["top.lanes[2].u_lane"]["values"]["WIDTH"] == 12
        assert "error" in client.wait(client.send("OneHDL/semantic", lookup))
        client.send("textDocument/didClose", dict(textDocument=doc), False)
        assert request("OneHDL/design", **opts)["snapshotDigest"] == disk["snapshotDigest"]
    finally:
        client.close()


def sv(root):
    report = cli(root, None, "--design")
    assert not report["issues"] and not report["elaboration"]["issues"], report["issues"]
    instances = paths(report)
    assert len(instances) == 5
    for i, w, suffix in [(0, 4, "small_width.low"), (1, 8, "large_width.high")]:
        name = f"top.lanes[{i}].u_lane"
        assert instances[name]["values"] == {"WIDTH": w, "ADDR": i+2}
        assert instances[name]["types"]["packet"]["bits"] == w+1
        assert instances[name+"."+suffix]["types"]["word_data"]["bits"] == w
    assert report["elaboration"]["typeDiagnostics"][0]["code"] == "truncation"
    assert 3 in report["fileDependencies"][2]
    assert report["preprocessing"][2]["expansions"][1]["definition"] == [3, 2]
    top = root/"top.sv"
    sym = next(s for s in report["semantics"]["symbols"] if s["name"]=="u_lane")
    assert sym["range"]["start"] == position(top.read_text(),"u_lane")
    live(root, report)
    listing = root/"files.f"
    listing.write_text(listing.read_text().replace("+define+ENABLE_LANES",""))
    assert "top.fallback" in paths(cli(root,None,"--design"))
    assert paths(cli(root,None,"--design","--define","ENABLE_LANES")) == instances
    # File scope macros must not leak into the next compilation unit by default.
    types = root/"types.sv"
    types.write_text("`define ENABLE_LANES\n"+types.read_text())
    assert "top.fallback" in paths(cli(root,None,"--design"))
    assert paths(cli(root,None,"--design","--single-unit")) == instances
    header = root/"width.svh"
    header.write_text(header.read_text()+"\ntypedef logic [5:0] hdr_t;\n")
    top.write_text(top.read_text().replace("octet_t octet;", "octet_t octet; hdr_t aux;"))
    assert paths(cli(root,None,"--design"))["top"]["types"]["aux"]["bits"]==6
    header.write_text('`include "width.svh"\n')
    assert any("recursive" in i for i in cli(root,None,"--design")["issues"])


def main():
    with TemporaryDirectory() as temp:
        root = Path(temp).resolve()
        projects = [Path(shutil.copytree(ROOT/"fixtures"/name,root/name))
                    for name in ["semantics","semantics-vhdl","semantics-bsv"]]
        system, vhdl, bsv = projects
        if os.getenv("ONE_HDL_TEST_COMPILERS") == "1":
            subprocess.run([os.environ.get("ONE_HDL_SLANG","slang"),"--top","top","+incdir+.",
                            "+define+ENABLE_LANES","types.sv","lane.sv","top.sv"],cwd=system,check=True,timeout=60)
            subprocess.run([os.environ.get("ONE_HDL_GHDL","ghdl"),"-a","--std=08","design.vhd"],
                           cwd=vhdl,check=True,timeout=60)
            subprocess.run([os.environ.get("ONE_HDL_BSC","bsc"),"-u","-sim","Example.bsv"],
                           cwd=bsv,check=True,timeout=60)
        sv(system)
        view = cli(vhdl,None,"--design")
        assert not view["issues"] and not view["elaboration"]["issues"]
        items = paths(view)
        assert items["fabric"]["types"]["bus_data"]["bits"] == 9
        assert items["fabric.config_sel.big"]["values"]["w"] == 2
        assert [v["values"]["w"] for k,v in items.items() if ".lanes[" in k] == [4,8,16]
        model = cli(bsv,None,"--design")["semantics"]
        ref = next(r for r in model["references"] if r["name"]=="value")
        assert model["symbols"][ref["candidates"][0]]["layout"]["bits"]==4
        cases = root/"cases"
        cases.mkdir()
        text = """module top;
          case (2) 1,2: child a(); default: child b(); endcase
        endmodule
        module child; endmodule"""
        file = cases/"only.sv"
        file.write_text(text)
        assert set(paths(cli(cases,None,"--design")))=={"top","top.a"}
        file.write_text("module a; localparam X=Y,Y=X; endmodule")
        assert any("cyclic" in s for s in cli(cases,None,"--design")["elaboration"]["issues"])
        file.write_text("module a; b u(); endmodule module b; a v(); endmodule")
        assert cli(cases,None,"--design")["elaboration"]["issues"]
        file.write_text("module a; for(genvar i=0;i<8;i=i) begin : g b u(); end endmodule module b; endmodule")
        assert cli(cases,None,"--design")["elaboration"]["issues"]
        file.write_text("package A; int v; endpackage package B; int v; endpackage module top; import A::*; import B::*; int x; assign x=v; endmodule")
        refs = cli(cases,None,"--design")["semantics"]["references"]
        assert any(r["state"]=="ambiguous" and r["name"]=="v" for r in refs), refs
    print("Instance elaboration, type layouts, preprocessing and semantic bindings passed")


if __name__ == "__main__":
    main()
