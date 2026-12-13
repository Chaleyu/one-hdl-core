"""M22 CLI, stdio, invalidation, and optional real compiler contracts."""
import copy
import json
import os
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory
from unittest.mock import patch

from graph_smoke import BIN, ROOT, Client
from tools_smoke import cli


TEXT = """module top #(parameter int W=4);
    /*🚀*/ logic [W-1:0] data;
    logic out;
    assign out = data[0];
    function automatic logic pick(input logic data);
        return data;
    endfunction
endmodule
"""


def artifact():
    def decl(kind, name, line, addr, **fields):
        text = TEXT.splitlines()[line-1]
        col = len(text[:text.index(name)].encode()) + 1
        return dict(kind=kind, name=name, addr=addr, source_file="top.sv",
                    source_line=line, source_column=col, **fields)

    bit = dict(kind="ScalarType", name="logic", isSigned=False)
    members = [
        decl("Parameter", "W", 1, 2, value="4"),
        decl("Variable", "data", 2, 3, type=dict(
            kind="PackedArrayType", range="[3:0]", elementType=bit)),
        decl("Variable", "out", 3, 4, type=bit),
        dict(kind="NamedValue", symbol="3 data", source_file_start="top.sv",
             source_line_start=4, source_column_start=18),
        decl("FormalArgument", "data", 5, 7, type=bit),
        dict(kind="NamedValue", symbol="7 data", source_file_start="top.sv",
             source_line_start=6, source_column_start=16),
    ]
    body = decl("InstanceBody", "top", 1, 5, members=members)
    return dict(design=dict(kind="Root", members=[decl("Instance", "top", 1, 6, body=body)]),
                definitions=[decl("Definition", "top", 1, 1, definitionKind="Module")])


def server(root, env, enabled, mutate=False):
    with patch.dict(os.environ, env, clear=True):
        c = Client(BIN)

    def rpc(method, params):
        return c.wait(c.send(method, params))

    try:
        uri = root.as_uri()
        caps = rpc("initialize", dict(rootUri=uri, capabilities={}))["result"]["capabilities"]
        assert caps["experimental"]["OneHDLCompilerEvidence"] == 1
        c.send("initialized", {}, False)
        design = rpc("OneHDL/design", dict(rootUri=uri))["result"]
        args = dict(rootUri=uri, tool="slang", inputDigest=design["inputDigest"],
                    snapshotDigest=design["snapshotDigest"])
        method = "OneHDL/compilerEvidence"
        for extra in [dict(tool="verilator"), dict(path="/other"), dict(snapshotDigest="stale"),
                      dict(inputDigest="stale"), dict(defines=["OTHER"])]:
            assert "error" in rpc(method, dict(args, **extra))
        reply = rpc(method, args)
        if not enabled or mutate:
            assert reply["error"]["code"] == -32602, reply
            if mutate:
                assert "changed during" in reply["error"]["message"], reply
            return
        assert reply["result"]["status"] == "matched", reply
        doc = dict(uri=(root/"top.sv").as_uri(), version=7, languageId="systemverilog",
                   text=TEXT.replace("W=4", "W=8"))
        c.send("textDocument/didOpen", dict(textDocument=doc), False)
        live = rpc("OneHDL/design", dict(rootUri=uri))["result"]
        assert "error" in rpc(method, args)
        result = rpc(method, dict(args, snapshotDigest=live["snapshotDigest"]))["result"]
        assert result["openVersions"] == {doc["uri"]: 7}
        assert "W=8" in result["compiler"]["stdout"]
        assert result["status"] == "mismatch" and result["mismatched"] == 2, result
    finally:
        c.close()


def package_checks(env):
    for name, tool, coverage, count in [("semantics-vhdl", "ghdl", "libraryUnits", 6),
                                         ("semantics-bsv", "bsc", "compiledPackages", 1)]:
        report = cli(ROOT/"fixtures"/name, env, "--compiler-evidence", tool)
        assert report["version"] and report["coverage"] == coverage
        assert report["matched"] == count and report["status"] == "matched", report


def portable(base):
    fake = base/("test.exe" if os.name == "nt" else "test")
    subprocess.run(["rustc", "--edition=2021", Path(__file__).parent/"fixtures/evidence.rs",
                    "-o", fake], check=True)
    root = base/"project"
    root.mkdir()
    path = root/"top.sv"
    path.write_bytes(TEXT.encode())
    ast = artifact()
    env = dict(os.environ, ONE_HDL_SLANG=str(fake), ONE_HDL_GHDL=str(fake), ONE_HDL_BSC=str(fake),
               TEST_AST=json.dumps(ast), ONE_HDL_LSP_TOOLS="slang")
    args = ("--compiler-evidence", "slang")
    result = cli(root, env, *args, "--single-unit", "--define", "FLAG")
    assert result["version"] == "compiler 12.0-test" and result["dependencies"] == ["top.sv"]
    assert "--single-unit" in result["compiler"]["stdout"] and "-DFLAG" in result["compiler"]["stdout"]
    assert len(result["compiler"]["diagnostics"]) == 1
    assert result["status"] == "matched" and "addr" not in json.dumps(result)
    assert {c["kind"] for c in result["checks"]} == {"instance", "type", "parameter", "symbol", "binding"}
    assert not (root/".one-hdl").exists()

    wrong = copy.deepcopy(ast)
    members = wrong["design"]["members"][0]["body"]["members"]
    members[0]["value"] = "2"
    members[1]["type"]["range"] = "[7:0]"
    members[2]["type"]["isSigned"] = True
    # An independent declaration of the same name at another source location.
    members[3]["symbol"] = "7 data"
    mismatch = cli(root, dict(env, TEST_AST=json.dumps(wrong)), *args, code=1)
    assert {c["kind"] for c in mismatch["checks"] if c["status"] == "mismatch"} == {"parameter", "type", "binding"}
    assert mismatch["mismatched"] == 4, mismatch

    changed = artifact()
    changed["design"]["members"][0]["body"]["name"] = "other"
    mismatch = cli(root, dict(env, TEST_AST=json.dumps(changed)), *args, code=1)
    assert [c["kind"] for c in mismatch["checks"] if c["status"] == "mismatch"] == ["instance"]
    for extra in [dict(TEST_AST="{}"), dict(TEST_AST="{"), dict(TEST_DEPS="../escaped.sv"),
                  dict(TEST_DEPS=""), dict(ONE_HDL_SLANG=str(base/"absent"))]:
        report = cli(root, dict(env, **extra), *args, code=2)
        assert report["status"] == "blocked" and not report["checks"]
    server(root, dict(env, ONE_HDL_LSP_TOOLS=""), False)
    server(root, env, True)
    assert path.read_bytes() == TEXT.encode()
    server(root, dict(env, CHANGE_DURING_TEST=str(path)), True, mutate=True)
    path.write_bytes((TEXT+"// fail-test").encode())
    failed = cli(root, env, *args, code=2)
    assert failed["compiler"]["status"] == "failed" and not failed["checks"]
    package_checks(env)


def mixed(base):
    root = base/"mixed"
    root.mkdir()
    for name, text in {
        "files.f": "-top top\n-work work top.sv\n-work alt leaf.sv\n",
        "leaf.sv": "module leaf(input logic [3:0] d); endmodule\n",
        "top.sv": "module top; logic [3:0] sig; leaf u(.d(sig)); leaf v(.d(sig)); endmodule\n",
        "vhdl.f": "-work util\npkg.vhd\n-work work\na.vhd\n",
        "pkg.vhd": "package pkg is constant N: integer := 8; end;\n",
        "a.vhd": "library util; use util.pkg.all;\nentity a is end;\n"
                 "architecture rtl of a is constant k: integer := N + 1; begin end;\n",
        "bsv.f": "-D WIDTH=8\nTop.bsv\nTypes.bsv\n",
        "Top.bsv": "package Top;\nimport Types::*;\nfunction Word f(); return 1; endfunction\nendpackage\n",
        "Types.bsv": "package Types; typedef Bit#(`WIDTH) Word; endpackage\n",
    }.items():
        (root/name).write_bytes(text.encode())
    sv = cli(root, None, "--compiler-evidence", "slang")
    assert {row["key"] for row in sv["checks"] if row["kind"] == "instance"} == {"top", "top.u", "top.v"}
    vhdl = cli(root, None, "--compiler-evidence", "ghdl")
    assert vhdl["matched"] == 3 and any(row["key"][:3] == ["util", "package", "pkg"]
                                       for row in vhdl["checks"])
    # A typedef unsupported by the native grammar must not suppress the compiler.
    incomplete = bool(cli(root, None, "--design")["issues"])
    bsv = cli(root, None, "--compiler-evidence", "bsc", code=2 if incomplete else 0)
    assert bsv["matched"] == 2 and bool(bsv["analysisIssues"]) == incomplete
    assert sv["snapshotDigest"] == vhdl["snapshotDigest"] == bsv["snapshotDigest"]


def native(base):
    root = base/"real"
    shutil.copytree(ROOT/"fixtures/semantics", root)
    result = cli(root, None, "--compiler-evidence", "slang", code=2)
    assert result["status"] == "partial" and not result["mismatched"], result
    assert set(result["dependencies"]) == {"width.svh", "types.sv", "lane.sv", "top.sv"}
    checks = result["checks"]
    assert sum(c["kind"] == "instance" and c["status"] == "matched" for c in checks) == 5
    for i, width in enumerate((4, 8)):
        path = f"top.lanes[{i}].u_lane"
        for name, value in [("WIDTH", width), ("ADDR", i+2)]:
            assert any(c["key"] == [path, name] and c["compiler"] == c["core"] == value for c in checks)
        assert any(c["key"] == [path, "packet"] and c["compiler"]["bits"] == width+1 for c in checks)
    for name in ["BASE", "i", "data", "octet"]:
        assert any(c["kind"] == "binding" and c["key"][0] == name and c["status"] == "matched" for c in checks)
    assert not (root/".one-hdl").exists()
    package_checks(None)


if __name__ == "__main__":
    with TemporaryDirectory() as tmp:
        base = Path(tmp).resolve()
        portable(base)
        if os.getenv("ONE_HDL_TEST_COMPILERS") == "1":
            native(base)
            mixed(base)
    print("Compiler evidence, scoped comparisons, versioning and stale results passed")
