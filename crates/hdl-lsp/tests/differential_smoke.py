"""M22.7–10. Portable negative controls plus optional compiler-version matrix."""
from collections import Counter
import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

from evidence_smoke import artifact
from graph_smoke import BIN, ROOT
from tools_smoke import cli

PROBE = ROOT/"fixtures/semantics-evidence"
XML = """<root><library_unit kind="entity_declaration" file="./probe.vhd" identifier="probe">
<generic_chain><el identifier="w" mode="in"><subtype_indication identifier="positive"/>
<default_value kind="integer_literal" value=" 4"/></el></generic_chain>
<port_chain>
<el identifier="clk" mode="in"><subtype_indication identifier="bit"/></el>
<el identifier="ready" mode="out"><subtype_indication identifier="bit"/></el>
<el identifier="a" mode="in"><subtype_indication><subtype_type_mark identifier="bit_vector"/></subtype_indication></el>
</port_chain></library_unit></root>"""
SCHEDULE = """=== Generated schedule for mkProbe ===
Method: read
Rule: tick
=========
"""


def portable(base):
    fake = base/("compiler.exe" if os.name == "nt" else "compiler")
    subprocess.run(["rustc", "--edition=2021", Path(__file__).parent/"fixtures/evidence.rs",
                    "-o", fake], check=True)
    env = dict(os.environ, ONE_HDL_GHDL=str(fake), ONE_HDL_BSC=str(fake), ONE_HDL_SLANG=str(fake),
               TEST_UNITS="entity probe\narchitecture rtl of probe", TEST_XML=XML,
               TEST_SCHEDULE=SCHEDULE)

    def compare(tool, code=0, root=PROBE, **updates):
        r = cli(root, dict(env, **updates), "--compiler-evidence", tool, code=code)
        assert r["status"] == ["matched", "mismatch", "partial"][code], r
        assert not r["truncated"]
        return r

    assert compare("ghdl")["matched"] == 6
    assert compare("bsc")["matched"] == 4
    for original, wrong, kind in [('value=" 4"', 'value=" 9"', "generic"),
                                  ('mode="out"', 'mode="in"', "port"),
                                  ('identifier="clk"', 'identifier="clock"', "port")]:
        r = compare("ghdl", 1, TEST_XML=XML.replace(original, wrong))
        assert [c["kind"] for c in r["checks"] if c["status"] == "mismatch"] == [kind]
    for tool, kw in [("ghdl", dict(TEST_XML="<incomplete>")),
                     ("bsc", dict(TEST_SCHEDULE=SCHEDULE.replace("mkProbe", "mkOther")))]:
        r = compare(tool, 2, **kw)
        assert r["detailError"] and r["limitations"]["detailExportFailed"] == 1
        assert any(c["kind"] == "unit" and c["status"] == "matched" for c in r["checks"])
    assert compare("bsc", 2, TEST_SCHEDULE=SCHEDULE.replace("tick", "inlined_tick"))["skipped"] == 1

    sv = base/"packed"
    sv.mkdir()
    (sv/"top.sv").write_text("module top; localparam P=8'bxz001011; endmodule\n")
    ast = artifact()
    body = ast["design"]["members"][0]["body"]
    param = dict(kind="Parameter", name="P", value="8'bxz001011",
                 type=dict(kind="PackedArrayType", range="[7:0]",
                           elementType=dict(kind="ScalarType", name="logic", isSigned=False)))
    body["members"] = [param]
    for version in ["12.0-test", "12.2-test"]:
        r = compare("slang", root=sv, TEST_AST=json.dumps(ast), TEST_VERSION=version)
        assert r["version"] == version
        [row] = [c for c in r["checks"] if c["kind"] == "packedParameter"]
        assert row["core"] == row["compiler"] == dict(binary="xz001011", bits=8, signed=False)
    param["value"] = "8'bzx001011"
    assert compare("slang", 1, sv, TEST_AST=json.dumps(ast))["mismatched"] == 1
    param["type"]["elementType"]["isSigned"] = True
    param["value"] = "8'bxz001011"
    assert compare("slang", 1, sv, TEST_AST=json.dumps(ast))["mismatched"] == 1
    param["value"] = "unavailable"
    assert compare("slang", 2, sv, TEST_AST=json.dumps(ast))["skipped"] == 1


def matrix():
    # Each group specifies minimum coverage. Additional matches on newer compilers
    # are allowed. A partial report must still meet every required comparison.
    cases = [
        ("slang", "semantics-values", {"packedParameter": 14, "instance": 2}),
        ("slang", "semantics-advanced/types", {"field": 10, "binding": 3}),
        ("slang", "semantics-advanced/recursive", {"instance": 9, "binding": 4}),
        ("ghdl", "semantics-evidence", {"generic": 1, "port": 3, "unit": 2}),
        ("bsc", "semantics-evidence", {"scheduledModule": 1, "method": 1, "rule": 1, "unit": 1}),
    ]
    for tool, name, minimum in cases:
        variable = "ONE_HDL_" + tool.upper()
        for path in os.getenv(variable + "_VERSIONS", "").split(os.pathsep):
            env = os.environ.copy()
            if path:
                env[variable] = str(Path(path).resolve(strict=True))
            proc = subprocess.run([BIN, "--compiler-evidence", tool], cwd=ROOT/"fixtures"/name,
                                  env=env, capture_output=True, timeout=45)
            assert proc.returncode in (0, 2), (tool, name, proc.stderr, proc.stdout[:500])
            r = json.loads(proc.stdout)
            assert r["status"] in ("matched", "partial") and r["version"], r
            assert not (r["mismatched"] or r["truncated"] or r["importError"] or r["detailError"]), r
            matched = [c for c in r["checks"] if c["status"] == "matched"]
            counts = Counter(c["kind"] for c in matched)
            assert all(counts[k] >= n for k, n in minimum.items()), (name, counts, minimum)
            if "field" in minimum:
                assert {"header", "code"} <= {c["key"][0] for c in matched if c["kind"] == "binding"}
            print(json.dumps(dict(fixture=name, tool=tool, version=r["version"],
                                  matched=counts, skipped=r["skipped"], status=r["status"])))


if __name__ == "__main__":
    with TemporaryDirectory() as tmp:
        portable(Path(tmp).resolve())
    if os.getenv("ONE_HDL_TEST_COMPILERS") == "1":
        matrix()
    print("Packed values, compiler interfaces, schedules and unavailable evidence passed")
