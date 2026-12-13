"""Protocol contract, two sources of project inputs and cold/incremental equivalence."""
import json
import os
import random
import subprocess
import hashlib
from pathlib import Path
from tempfile import TemporaryDirectory
from smoke import Client

ROOT = Path(__file__).resolve().parents[3]
BIN = os.environ.get("ONE_HDL_LSP", str(ROOT / "target/debug/one-hdl-lsp"))


def run(root):
    client = Client(BIN)

    def request(method, **params):
        reply = client.wait(client.send(method, params))
        assert "result" in reply, reply
        return reply["result"]

    def graph(**params):
        return request("OneHDL/project", rootUri=root.as_uri(), **params)

    def notify(method, **params):
        client.send(method, params, request=False)

    def symbols(uri):
        return request("OneHDL/structure", uri=uri)

    try:
        info = request("initialize", rootUri=root.as_uri(), capabilities={})
        advertised = info["capabilities"]["experimental"]
        cli = json.loads(subprocess.check_output([BIN, "--capabilities"]))
        assert advertised == cli["experimental"]
        assert advertised["OneHDLProject"] == advertised["OneHDLStructure"] == 1
        assert subprocess.check_output([BIN, "--version"], text=True).strip() == "one-hdl-lsp " + cli["version"]
        notify("initialized")
        uri = (root / "rtl/子 🚀.sv").as_uri()
        assert symbols(uri) is None
        contracts = []
        details = []
        for fixture in json.loads((ROOT / "fixtures/structure/v1.json").read_text(encoding="utf8")):
            source = fixture["source"]
            notify("textDocument/didOpen", textDocument=dict(
                uri=uri, version=1, languageId="systemverilog", text=source))
            full = symbols(uri)
            assert full["schema"] == 1 and full["hasErrors"] == fixture.get("error", False), full
            # Freeze the original schema-1 projection separately from optional additions.
            previous = json.loads(json.dumps(full))
            previous["uri"] = "file:///contract.sv"
            for module in previous["modules"] + previous["interfaces"]:
                ports = module.pop("portDetails")
                params = module.pop("parameterDetails")
                assert [d["name"] for d in ports] == module["ports"]
                assert [d["name"] for d in params] == module["parameters"]
                if ports or params:
                    details.append(dict(module=module["name"], ports=ports, parameters=params))
            contracts.append(dict(source=source, result=previous))
            if not full["hasErrors"]:
                assert [m["name"] for m in full["modules"]] == fixture["modules"]
                assert [i["name"] for m in full["modules"] for i in m["instances"]] == fixture["instances"]
            pos = dict(line=0, character=0)
            for version, change in enumerate([
                    dict(range=dict(start=pos, end=pos), text="// draft\n"),
                    dict(range=dict(start=pos, end=dict(line=1, character=0)), text=""),
                    dict(text=source)], 2):
                notify("textDocument/didChange", textDocument=dict(uri=uri, version=version), contentChanges=[change])
                result = symbols(uri)
                if version >= 3:
                    assert result == dict(full, version=version), result
            notify("textDocument/didClose", textDocument=dict(uri=uri))
            assert symbols(uri) is None

        golden = ROOT / "fixtures/structure/responses.json"
        assert contracts == json.loads(golden.read_text(encoding="utf8"))
        additions = golden.with_name("details.json")
        if os.environ.get("UPDATE_ONE_HDL_FIXTURES") == "1":
            additions.write_text(json.dumps(details, indent=2, ensure_ascii=False)+"\n", encoding="utf8")
        assert details == json.loads(additions.read_text(encoding="utf8"))
        leaf = (root / "rtl/leaf.sv").as_uri()
        base = graph(changed=[leaf])
        assert base["completeness"] == "complete", base["issues"]
        assert len(base["affected"]) == 2, base
        assert any(d["kind"]=="interface" and d["name"]=="link_if" for d in base["declarations"])
        assert len(graph(changed=[(root / "rtl/pkg.sv").as_uri()])["affected"]) == 2
        assert {e["kind"] for e in base["edges"]} == {"include", "import", "instance"}, base
        assert base["defines"] == ["WIDTH=8"] and base["includeDirs"] == ["rtl"]
        assert [s["path"] for s in base["sources"]] == ["rtl/defs.svh", "rtl/pkg.sv", "rtl/leaf.sv", "top.sv"]
        common = {k: base[k] for k in ("schema", "sources", "defines", "includeDirs", "target")}
        for unit in common["sources"]:
            unit["origin"] = "vivado-project"
        equivalent = graph(input=dict(common, revision=10))
        assert equivalent["inputDigest"] == base["inputDigest"]
        assert equivalent["edges"] == base["edges"]
        assert "error" in client.wait(client.send("OneHDL/project", dict(rootUri=root.as_uri(), input=dict(common, revision=9))))
        assert "error" in client.wait(client.send("OneHDL/project", dict(rootUri=root.parent.as_uri())))
        partial = graph(input=dict(common, revision=11, sources=common["sources"] +
            [dict(path="../bad.sv", language="systemverilog", origin="test")]))
        assert partial["completeness"] == "partial" and len(partial["sources"]) == 4
        sim = graph(input=dict(common, revision=12, target="simulation", top="top"))
        assert sim["inputDigest"] != base["inputDigest"]
        notify("textDocument/didOpen", textDocument=dict(
            uri=leaf, version=1, languageId="systemverilog", text="module leaf; top u(); endmodule"))
        draft = graph()
        assert draft["cyclic"] and draft["openVersions"] == {leaf: 1}
        assert draft["inputDigest"] == sim["inputDigest"]
        notify("textDocument/didClose", textDocument=dict(uri=leaf))
        assert not graph()["cyclic"]
        # Deterministic mutations. Re-read the same on-disk inputs in a fresh server.
        rng = random.Random(709)
        extra = root / "rtl/other.sv"
        for revision in range(13, 113):
            action = rng.randrange(5)
            if action == 0:
                extra.unlink(missing_ok=True)
            elif action == 1 and extra.exists():
                new_path = root / "rtl" / ("renamed.sv" if extra.name == "other.sv" else "other.sv")
                extra.rename(new_path)
                extra = new_path
            else:
                name = ["leaf", "other", "alt"][rng.randrange(3)]
                extra.write_text(f"module {name}; endmodule // {revision}")
            units = common["sources"] + ([dict(path=extra.relative_to(root).as_posix(),
                language="systemverilog", origin="test")] if extra.exists() else [])
            params = dict(rootUri=root.as_uri(), input=dict(common, sources=units, revision=revision))
            updated = request("OneHDL/project", **params)
            cold = Client(BIN)
            try:
                cold.wait(cold.send("initialize", dict(rootUri=root.as_uri(), capabilities={}, initializationOptions=dict(fileLists=[]))))
                cold.send("initialized", {}, request=False)
                expected = cold.wait(cold.send("OneHDL/project", params))["result"]
                assert updated == expected, (revision, updated, expected)
            finally:
                cold.close()
                cold.proc.wait()
        duplicate = root / "rtl/duplicate.sv"
        duplicate.write_text("module leaf; endmodule")
        duplicates = [dict(unit, library="work") for unit in common["sources"]]
        duplicates.append(dict(path="rtl/duplicate.sv", language="systemverilog", origin="test", library="other"))
        assert graph(input=dict(common, sources=duplicates, revision=113))["completeness"] == "complete"
        duplicates[-1]["library"] = "work"
        ambiguous = graph(input=dict(common, sources=duplicates, revision=114))
        assert any(e["state"] == "ambiguous" for e in ambiguous["edges"])
        assert len([e for e in ambiguous["edges"] if e["state"]=="ambiguous"][0]["candidates"])==2
        assert graph(input=dict(common, revision=115))["completeness"] == "complete"
        print("v1 contract, manifests, packages, include, cycles, overlays and 100 cold comparisons: ok")
    finally:
        client.close()
        client.proc.wait()


if __name__ == "__main__":
    with TemporaryDirectory() as tmp:
        root = Path(tmp).resolve() / "sample"
        (root / "rtl").mkdir(parents=True)
        (root / "files.f").write_text("+incdir+rtl +define+WIDTH=8 -f rtl/rtl.f top.sv")
        (root / "rtl/rtl.f").write_text("defs.svh pkg.sv leaf.sv")
        (root / "rtl/defs.svh").write_text("// defs\n")
        (root / "rtl/pkg.sv").write_text("package pkg; endpackage\ninterface link_if; endinterface")
        (root / "rtl/leaf.sv").write_text("module leaf; endmodule")
        (root / "top.sv").write_text('`include "defs.svh"\nmodule top; import pkg::*; leaf u(); link_if bus(); endmodule')
        run(root)

    with TemporaryDirectory() as tmp:
        root = Path(tmp).resolve()
        top = root / "tb_top.sv"
        files = {"defs.svh": "// definitions\n", "pkg.sv": '`include "defs.svh"\npackage p; endpackage\n',
                 "leaf.sv": "module leaf; import p::*; endmodule\n",
                 top.name: "module tb_top; leaf u(); endmodule\n"}
        for name, text in files.items():
            (root / name).write_bytes(text.encode())

        def inspect(*names):
            return json.loads(subprocess.check_output([str(Path(BIN).resolve()), "--project", *names], cwd=root))

        view = inspect("defs.svh", "pkg.sv", "leaf.sv")
        assert view["sourceDigests"] == {k:hashlib.sha256(v.encode()).hexdigest() for k,v in files.items()}
        assert not view["testImpact"]["broaden"], view
        assert sorted(len(m["path"]) for m in view["testImpact"]["matches"]) == [2,3,4]
        [ref] = view["referenceCandidates"]
        assert ref["name"] == "leaf" and ref["state"] == "resolved"
        assert ref["uri"] == top.as_uri() and ref["targets"][0]["uri"] == (root/"leaf.sv").as_uri()
        top.write_text("module tb_top; leaf u(); initial run_test(); endmodule")
        assert "dynamic-uvm" in inspect("leaf.sv")["testImpact"]["reasons"]
        (root/"alt.sv").write_text("module leaf; endmodule")
        conflict = inspect("leaf.sv")
        assert conflict["referenceCandidates"][0]["state"] == "ambiguous"
        assert "partial-graph" in conflict["testImpact"]["reasons"]
        print("content digests, scoped reference candidates and test witnesses: ok")
