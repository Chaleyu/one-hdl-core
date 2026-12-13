"""M17 structural interfaces. Set ONE_HDL_TEST_COMPILERS=1 to regenerate with BSC."""
from pathlib import Path
import json
import os
import shutil
import subprocess
from tempfile import TemporaryDirectory

from graph_smoke import BIN, ROOT, Client
from tools_smoke import cli


def inspect(root, status="matched", *codes):
    result = cli(root, None, "--design")
    assert result["interfaceStatus"] == status, (status, result["issues"], result["interfaceDiagnostics"])
    assert not result["issues"], result["issues"]
    found = {d["code"] for d in result["interfaceDiagnostics"]}
    assert found.issuperset(codes), (found, codes)
    assert cli(root, None, "--check-interfaces", code={"matched":0,"mismatch":1,"partial":2}[status]) == result
    return result


def mappings(root):
    base = inspect(root)
    assert [c["status"] for c in base["interfaceChecks"]] == ["matched", "matched"]
    top = root/"top.sv"
    bridge = root/"bridge.vhd"
    leaf = root/"leaf.sv"

    def change(file, old, new, *codes, status="mismatch"):
        text = file.read_text()
        assert old in text
        file.write_text(text.replace(old, new))
        try:
            inspect(root, status, *codes)
        except AssertionError:
            print(file, old, new)
            raise
        finally:
            file.write_text(text)

    change(top,".D(data)",".bad(data)","unknown-port","missing-port")
    change(top,".Q(result)",".D(result)","duplicate-port")
    change(top,".WIDTH(N*2)",'.WIDTH("four")',"parameter-type")
    change(top,".WIDTH(N*2)",".WIDTH(0)","parameter-type")
    change(top,".WIDTH(N*2)",".foo(8)","unknown-parameter")
    change(top,".WIDTH(N*2)",".WIDTH(8),.width(8)","duplicate-parameter")
    change(top,".WIDTH(N*2)",".WIDTH(7)","width")
    change(top,".Q(result)",".Q(data)","direction")
    change(top,".D(data)",".D(4'b0011)","width")
    change(top,".D(data)",".D(unknown_signal)","unverified",status="partial")
    change(top,".D(data), .Q(result)",".*","unverified",status="partial")
    change(top,".D(data), .Q(result)","data, result",status="matched")
    change(top,".WIDTH(N*2)","8",status="matched")
    change(top,"    Bridge #(.WIDTH(N*2)) u_bridge(.D(data)",
           "    logic [2:0] net_d; Bridge #(.WIDTH(N*2)) u_bridge(.D(net_d)","width")
    change(top,"    Bridge #(.WIDTH(N*2)) u_bridge(.D(data)",
           "    wire [2:0] net_d; Bridge #(.WIDTH(N*2)) u_bridge(.D(net_d)","width")
    change(bridge,"W => WIDTH","W => 8",status="matched")
    change(bridge,"W => WIDTH","wrong => 2","unknown-parameter")
    change(bridge,"W => WIDTH","WIDTH",status="matched")
    change(bridge,"din => d, dout => q","d, q",status="matched")
    change(bridge,"din => d","din => open","missing-port")
    change(bridge,"dout => q","dout => open",status="matched")
    change(bridge,"din => d","bad => d","unknown-port")
    change(bridge,"din : in","din : out","direction")
    change(bridge,"W-1 downto","W downto","width")
    change(bridge,"positive := 4","positive",status="matched")
    change(bridge,"W => WIDTH","W => 4","width")
    change(top,"endmodule","Bridge #(.WIDTH(4)) second(.D(4'b0000),.Q()); endmodule","unverified",status="partial")
    change(leaf," W = 8"," SIZE = 8","unknown-parameter")
    change(leaf," dout"," other","unknown-port","missing-port")
    change(leaf,"input logic","output logic","direction")
    text = bridge.read_text()
    bridge.write_text(text.replace("positive := 4","positive"))
    change(top,"#(.WIDTH(N*2))","","missing-parameter")
    bridge.write_text(text)
    overlay(root, top, top.read_text().replace("N*2))","7))"), "width")


def overlay(root, file, text, code):
    c = Client(BIN)
    def rpc(method, **params):
        r = c.wait(c.send(method, params))
        assert "result" in r, r
        return r["result"]
    try:
        folder = root.as_uri()
        cap = rpc("initialize", capabilities={}, workspaceFolders=[dict(uri=folder,name="design")])
        assert cap["capabilities"]["experimental"]["OneHDLInterfaces"] == 1
        c.send("initialized",{},False)
        initial = rpc("OneHDL/design",rootUri=folder)
        doc = dict(uri=file.as_uri())
        lang = "bsv" if file.suffix==".bsv" else "systemverilog"
        c.send("textDocument/didOpen",dict(textDocument=dict(doc,version=3,languageId=lang,text=text)),False)
        live = rpc("OneHDL/design",rootUri=folder)
        assert live["inputDigest"] == initial["snapshotDigest"] != live["snapshotDigest"]
        assert any(d["code"]==code for d in live["interfaceDiagnostics"])
        if lang == "bsv":
            assert live["bsvRtl"][0]["status"]=="modified"
        else:
            assert live["interfaceStatus"]=="mismatch"
            site = live["interfaceDiagnostics"][0]
            assert live["sourceUris"][site["source"]] == doc["uri"]
            assert site["range"]["start"]["line"]==1
        c.send("textDocument/didClose",dict(textDocument=doc),False)
        assert rpc("OneHDL/design",rootUri=folder)["interfaceStatus"]=="matched"
    finally:
        c.close()


def generated(root):
    rtl = root/"rtl"
    bsv = rtl/"Wrapper.bsv"
    top = rtl/"top.sv"
    xpr = root/"chip.xpr"
    assert inspect(root,"partial")["bsvRtl"][0]["status"]=="missing"
    xpr.write_text(xpr.read_text().replace("disabled.v","rtl/mkWrapper.v").replace("AutoDisabled","Unused"))
    top.write_text(top.read_text().replace("u_wrapper()", "u_wrapper(.CLK(clk), .RST_N(clk))"))
    gen = rtl/"mkWrapper.v"
    gen.write_text("module mkWrapper(input CLK,input RST_N); endmodule")
    assert inspect(root,"partial")["bsvRtl"][0]["status"]=="unverified"
    if os.getenv("ONE_HDL_TEST_COMPILERS")=="1":
        subprocess.run([os.environ.get("ONE_HDL_BSC","bsc"),"-u","-verilog","-g","mkWrapper",
                        "-vdir",str(rtl),str(bsv)], cwd=root, timeout=60, check=True)
    else:
        gen.write_text("""//
// Generated by Bluespec Compiler, version test
//
// Ports:
// Name I/O size props
// CLK I 1 clock
// RST_N I 1 unused
//
module mkWrapper(CLK,RST_N);
  input  CLK;
  input  RST_N;
endmodule
""")
    golden = inspect(root)
    link = golden["bsvRtl"][0]
    assert link["status"]=="matched" and len(link["rtlDigest"])==64
    assert golden["nodes"][link["rtl"]]["name"]=="mkWrapper"
    overlay(root,bsv,bsv.read_text()+"\n","unverified")
    baseline = root/"bsv-rtl.lock.json"
    baseline.write_text(json.dumps(golden["bsvRtlBaseline"]))
    assert inspect(root)["snapshotDigest"] != golden["snapshotDigest"]
    before = bsv.read_text()
    bsv.write_text(before+"\n")
    assert inspect(root,"mismatch","bsc-stale")["bsvRtl"][0]["status"]=="stale"
    bsv.write_text(before)
    baseline.write_text("[]")
    assert cli(root,None,"--design",code=2) is None
    baseline.unlink()
    saved = gen.read_text()
    gen.write_text(saved.replace("input  CLK;","output [1:0] CLK;"))
    assert inspect(root,"mismatch","direction","width")["bsvRtl"][0]["status"]=="mismatch"
    gen.write_text(saved)
    top.write_text(top.read_text().replace(".CLK(clk)",".clk(clk)"))
    inspect(root,"mismatch","unknown-port","missing-port")
    top.write_text(top.read_text().replace(".clk(clk), .RST_N",".CLK(clk), .RST_N"))
    bsv.write_text(bsv.read_text().replace("clk(clk)","clk(bad)"))
    inspect(root,"mismatch","unknown-port")
    bsv.write_text(bsv.read_text().replace("clk(bad)","clk(clk)"))
    (rtl/"copy.v").write_text(saved)
    xpr.write_text(xpr.read_text().replace("<Config>",'<File Path="$PPRDIR/rtl/copy.v"/><Config>',1))
    assert inspect(root,"partial")["bsvRtl"][0]["status"]=="ambiguous"


if __name__=="__main__":
    with TemporaryDirectory() as temp:
        for name,test in [("interfaces",mappings),("mixed",generated)]:
            test(Path(shutil.copytree(ROOT/"fixtures"/name,Path(temp).resolve()/name)))
    print("Cross-language mappings, live buffers, BVI and BSC RTL association passed")
