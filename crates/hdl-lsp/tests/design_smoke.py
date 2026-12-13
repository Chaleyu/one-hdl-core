"""Mixed design contract, XPR projections, binding evidence and live hierarchy."""
from pathlib import Path
import os
import shutil
from tempfile import TemporaryDirectory
from unittest.mock import patch

from graph_smoke import BIN, ROOT, Client
from tools_smoke import cli


def design(root, *args):
    return cli(root, None, "--design", *args)


def edge(report, kind, name):
    return next(e for e in report["edges"] if e["kind"] == kind and e["target"] == name)


def exercise(root):
    xpr = root / "chip.xpr"
    text = xpr.read_text()
    view = design(root)
    assert view["completeness"] == "complete", view["issues"]
    assert view["inputDigest"] == view["snapshotDigest"]
    assert view["top"] == "top" and view["roots"] == view["topCandidates"] == [0]
    assert view["defines"] == ["WIDTH=8", "DEBUG"] and view["includeDirs"] == ["rtl"]
    assert [s["language"] for s in view["sources"]] == ["systemverilog","vhdl","vhdl","bsv","verilog"]
    assert view["sources"][1]["library"] == "util"
    assert view["fileDependencies"] == [[2,3],[],[1,4],[4],[]]
    assert edge(view, "import", "defs")["state"] == "resolved"
    assert {e["kind"] for e in view["edges"] if e["crossLanguage"]} == {"instance","component","bvi"}
    assert edge(view,"constructor","mkLeaf")["instance"] == "child"
    assert design(root,"--xpr","chip.xpr") == view
    sim = design(root,"--target","simulation")
    assert sim["top"] == "tb" and len(sim["sources"]) == 6
    assert sim["snapshotDigest"] != view["snapshotDigest"]
    assert [s["path"] for s in cli(root,None,"--project")["sources"]] == ["rtl/top.sv","rtl/leaf.v"]
    if os.getenv("ONE_HDL_TEST_COMPILERS") == "1":
        for tool, language in [("ghdl","vhdl"),("bsc","bsv")]:
            result = cli(root,None,"--project-tool",tool)
            assert result["status"] == "success"
            assert [s["path"] for s in result["project"]["sources"]] == [
                u["path"] for u in view["sources"] if u["language"] == language]
    nested = root / "nested"
    nested.mkdir()
    (nested/"leaf.v").write_text("module leaf(); endmodule")
    other = root.parent / "other"
    other.mkdir()
    (other/"leaf.v").write_text("module leaf(); endmodule")
    with patch.dict(os.environ, ONE_HDL_LSP_TOOLS="ghdl,bsc"):
        c = Client(BIN)

    def rpc(method, **params):
        reply = c.wait(c.send(method, params))
        assert "result" in reply, reply
        return reply["result"]

    try:
        folders = [dict(uri=d.as_uri(), name=d.name) for d in [root,nested,other]]
        caps = rpc("initialize",capabilities={},workspaceFolders=folders)
        assert caps["capabilities"]["experimental"]["OneHDLDesign"] == 1
        c.send("initialized",{},False)
        params = dict(rootUri=root.as_uri())
        assert rpc("OneHDL/design",**params) == view
        for tool in ("ghdl","bsc"):
            selected = rpc("OneHDL/compilerProject",**params,tool=tool,xpr="chip.xpr")
            assert all(u["origin"]=="vivado:sources_1" for u in selected["sources"])
        assert "error" in c.wait(c.send("OneHDL/design",dict(rootUri=root.parent.as_uri())))
        assert "error" in c.wait(c.send("OneHDL/design",dict(**params,xpr="../chip.xpr")))
        top = dict(uri=(root/"rtl/top.sv").as_uri())
        item = rpc("textDocument/prepareCallHierarchy",textDocument=top,position=dict(line=0,character=8))[0]
        children = rpc("callHierarchy/outgoingCalls",item=item)
        assert [i["to"]["name"] for i in children] == ["Bridge","mkWrapper"],children
        bridge = children[0]["to"]
        assert rpc("callHierarchy/incomingCalls",item=bridge)[0]["from"]["name"] == "top"
        arch = rpc("callHierarchy/outgoingCalls",item=bridge)[0]["to"]
        leaf = rpc("callHierarchy/outgoingCalls",item=arch)[0]["to"]
        assert leaf["name"]=="leaf"
        assert {i["from"]["name"] for i in rpc("callHierarchy/incomingCalls",item=leaf)} == {"mkLeaf","rtl"}
        source=root/"rtl/Wrapper.bsv"
        doc=dict(uri=source.as_uri())
        c.send("textDocument/didOpen",dict(textDocument=dict(doc,version=5,languageId="bsv",
               text=source.read_text().replace("(* synthesize *)","// (* synthesize *)"))),False)
        dirty=rpc("OneHDL/design",**params)
        assert dirty["openVersions"]=={doc["uri"]:5}
        assert dirty["inputDigest"]==view["inputDigest"]!=dirty["snapshotDigest"]
        assert edge(dirty,"instance","mkWrapper")["state"]=="unresolved"
        assert not rpc("callHierarchy/outgoingCalls",item=item)
        c.send("textDocument/didClose",dict(textDocument=doc),False)
        assert rpc("OneHDL/design",**params)["snapshotDigest"]==view["snapshotDigest"]
        xpr.write_text(text.replace("disabled.v","nested/leaf.v").replace("AutoDisabled","Unused"))
        blocked = rpc("OneHDL/design",**params)
        assert blocked["issues"] and len(blocked["sources"])==5
    finally:
        c.close()
    xpr.write_text(text.replace('<File Path="$PPRDIR/rtl/Wrapper.bsv"/>',''))
    (root/"bsv.f").write_text("-D SIDECAR=1\nrtl/Wrapper.bsv\n")
    sidecar=design(root)
    assert sidecar["bsvDefines"] == ["SIDECAR=1"] and edge(sidecar,"bvi","leaf")["crossLanguage"]
    (root/"bsv.f").unlink()
    xpr.write_text(text.replace("disabled.v","../other/leaf.v").replace("AutoDisabled","Unused"))
    assert design(root)["issues"]
    xpr.write_text(text.replace("disabled.v","nested/leaf.v").replace("AutoDisabled","Unused"))
    ambiguous=design(root)
    assert edge(ambiguous,"bvi","leaf")["state"]=="ambiguous"
    assert edge(ambiguous,"component","leaf")["state"]=="ambiguous"
    xpr.write_text(text)
    leaf=root/"rtl/leaf.v"
    leaf.write_text("module leaf(input clk); top again(); endmodule")
    assert design(root)["cycles"]
    (root/"bad.xpr").write_text('<!DOCTYPE Project [<!ENTITY fake "test">]><Project/>')
    assert cli(root,None,"--design",code=2) is None
    assert cli(root,None,"--design","--xpr","bad.xpr",code=2) is None
    assert design(root,"--xpr","chip.xpr")["cycles"]
    (root/"bad.xpr").unlink()
    xpr.unlink()
    (root/"files.f").write_text("rtl/top.sv\nrtl/leaf.v\n")
    (root/"vhdl.f").write_text("-work util\nrtl/defs.vhd\n-work work\nrtl/bridge.vhdl\n")
    (root/"bsv.f").write_text("-D TEST=1\nrtl/Wrapper.bsv\n")
    lists=design(root)
    assert lists["bsvDefines"]==["TEST=1"] and len(lists["sources"])==5
    assert lists["cycles"]


if __name__=="__main__":
    with TemporaryDirectory() as folder:
        root=Path(folder).resolve()/"project"
        shutil.copytree(ROOT/"fixtures/mixed",root)
        exercise(root)
    print("Mixed hierarchy, Vivado targets, library projections, overlays, cycles and ambiguous bindings: OK")
