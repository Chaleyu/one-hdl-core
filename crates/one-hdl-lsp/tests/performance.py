"""Reproducible end-to-end local LSP timings. No download, no external projects."""
import argparse
import json
import statistics
import tempfile
import time
from pathlib import Path
from graph_smoke import BIN, Client


def timed(call):
    before = time.perf_counter()
    result = call()
    return result, (time.perf_counter()-before)*1000


def sample(root, count, rounds):
    padding = ("//" + "x"*125 + "\n") * 130
    for i in range(count):
        text = f"module M{i}; M{i-1} u(); endmodule" if i else "module M0; endmodule"
        (root / f"m{i:04}.sv").write_bytes((text+"\n"+(padding if count == 500 else "")).encode())
    durations = []
    for _ in range(rounds):
        start = time.perf_counter()
        client = Client(BIN)

        def rpc(method, **params):
            return client.wait(client.send(method, params))["result"]

        try:
            rpc("initialize", rootUri=root.as_uri(), capabilities={})
            client.send("initialized", {}, request=False)
            n = len(rpc("workspace/symbol", query="M"))
            durations.append((time.perf_counter()-start)*1000)
            view, export = timed(lambda: rpc("OneHDL/project", rootUri=root.as_uri()))
            assert n == min(4096, count), n
            assert (view["completeness"] == "complete") == (n == count), view["issues"][:2]
            if count == 500:
                values = {}
                doc = dict(uri=(root / "m0499.sv").as_uri())
                source = "module M499; M498 u(); endmodule\n" + "// edit\n"*1998
                client.send("textDocument/didOpen", dict(textDocument=dict(doc, languageId="systemverilog", version=1, text=source)), request=False)
                for method in ["textDocument/definition", "textDocument/references", "OneHDL/structure"]:
                    times = []
                    for i in range(110):
                        if method.startswith("One"):
                            edit = dict(range=dict(start=dict(line=0, character=18), end=dict(line=0, character=19)), text="uv"[i % 2])
                            def query():
                                client.send("textDocument/didChange", dict(textDocument=dict(doc, version=i+2), contentChanges=[edit]), request=False)
                                return rpc(method, **doc)
                        else:
                            def query():
                                return rpc(method, textDocument=doc, position=dict(line=0, character=14), context=dict(includeDeclaration=True))
                        result, elapsed = timed(query)
                        assert result, method
                        if method.startswith("One"):
                            assert result["version"] == i+2 and not result["hasErrors"]
                        if i >= 10:
                            times.append(elapsed)
                    values[method] = round(sorted(times)[94], 3)
            else:
                values = {}
        finally:
            client.close()
            client.proc.wait()
    return dict(count=count, runs=rounds, indexed=n, skipped=count-n, coldMedianMs=round(statistics.median(durations), 2),
                coldMaxMs=round(max(durations), 2), lastReportMs=round(export, 2), lastP95Ms=values)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--rounds", type=int, default=10)
    args = parser.parse_args()
    for count in [500, 5000]:
        with tempfile.TemporaryDirectory() as folder:
            print(json.dumps(sample(Path(folder).resolve(), count, args.rounds if count == 500 else 1)))
