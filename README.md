# One HDL Core

A Rust and Tree-sitter backend shared by the One HDL extensions for VS Code and Zed. Version 0.7.0 is the first extracted version. Both clients pin the same Git revision. The editor extensions own their UI, tool selection and project settings.

## Build and verify

Use stable Rust, a C compiler and Python 3.11 or later. From this directory run

```sh
cargo build --locked --bins
cargo test --locked --workspace
python3 crates/one-hdl-lsp/tests/smoke.py
python3 crates/one-hdl-lsp/tests/hdl_smoke.py
python3 crates/one-hdl-lsp/tests/project_smoke.py
python3 crates/one-hdl-lsp/tests/structure_smoke.py
python3 crates/one-hdl-lsp/tests/graph_smoke.py
python3 scripts/build.py target/staged
```

The staging command produces a host-native executable, SHA-256 metadata and license notices. It does not install software. Zed looks for `one-hdl-lsp` on PATH and can use `bsv-lsp` for Bluespec. VS Code stages the native binary for its extension host.

## 1.0.0 compatibility and rollback

The GitHub pre-release includes the native server, manifest and dependency
notices. Compare the archive SHA-256 with the companion file, then extract
the archive for your host. Run `one-hdl-lsp --version` and
`one-hdl-lsp --capabilities` before switching clients. Keep the previous
directory and the corresponding editor build together for rollback.

During 1.x, `OneHDL/structure` and `OneHDL/project` retain schema 1, their
method names, required fields, data types, units and field meanings. New
optional fields may be ignored. A breaking change requires a new schema
and major release. Negotiate both capabilities independently. Missing or
unsupported schemas disable the corresponding operation. Reject stale
document versions, root revisions and mismatched URIs. Never infer write
permission from structural results. Editor releases pin the exact tested
Core revision even when the wire format is compatible.

## Protocol

The server uses LSP over stdio. The unified server supports incremental document sync, document and workspace symbols, module definitions and references, instance navigation via call hierarchy, hover, completion and connecting empty instance port lists. The separate BSV entry point retains its original behavior.

The unified server advertises `experimental.OneHDLStructure = 1`. Send `OneHDL/structure` with `{"uri":"file:///demo/top.sv"}`. A missing document returns null. Otherwise the response contains schema 1, URI, document version, hasErrors and modules. Each module supplies its name, declaration and selection ranges, parameter names, port names and instances. Instances include target, targetRange, name, selection, range, connected names, empty port-list range and generated flag. All ranges use zero-based UTF-16 positions. Clients must discard replies for superseded versions.

The project scanner accepts workspace folders and root-level files.f lists. Set initializationOptions.fileLists to an empty array for open buffers only. Relative -f and -F entries resolve from the containing list. Discovery excludes symlinks and paths outside a root. Names are resolved within the closest workspace folder, preferring a unique declaration in the same file. Ambiguous results have no definition.

## Bluespec components

[tree-sitter-bsv](grammars/tree-sitter-bsv) contains the grammar, generated
parser, Rust binding and highlight query. Zed uses this directory directly.
[hdl-bsv](crates/hdl-bsv) uses the grammar with `hdl-core` for document symbols,
completion, hover and definition lookup. Both `bsv-lsp` and `one-hdl-lsp`
delegate to the same library.

## Scope and provenance

The parser tracks syntax, including incomplete edits. It does not preprocess macros, evaluate generate conditions, elaborate instances, format code or replace Slang. The walk that extracts symbols currently runs on the complete updated syntax tree.

The initial Rust server, HDL libraries and independent Bluespec grammar were extracted from [zed-one-hdl](https://github.com/Chaleyu/zed-one-hdl). See the MIT license and per-crate notices. The SystemVerilog parser comes from tree-sitter-systemverilog 0.3.1 under MIT.

## Project queries in 0.8.2

`one-hdl-lsp --capabilities` prints the package version and experimental protocol revisions. Both server entry points support `--version`. Standard LSP remains available to editors that never call an experimental method. Structure v1 also reports interfaces separately. [Contract samples](fixtures/structure/responses.json) are replayed against full and incremental text, including a Unicode CRLF buffer.

`OneHDL/project` accepts a registered local `rootUri`, optional `changed` file URIs and optional `input`. Without input it describes the current disk discovery plus open document versions. Explicit input replaces the active configuration of just that root. The next revision must increase. Keep paths relative to the root. Nested file lists use their containing directory. No option is executed.

```json
{
  "rootUri": "file:///demo",
  "changed": ["file:///demo/leaf.sv"],
  "input": {
    "schema": 1, "revision": 1, "target": "design", "top": "top",
    "defines": ["WIDTH=8"], "includeDirs": ["rtl"],
    "sources": [
      {"path": "leaf.sv", "language": "systemverilog", "library": "work", "origin": "filelist"},
      {"path": "top.sv", "language": "systemverilog", "library": "work", "origin": "filelist"}
    ]
  }
}
```

The response carries ordered sources, disk input SHA-256, open versions, declarations, typed edges with candidate locations, cycle detection, transitive affected files, completeness and issues. File origin and editor revisions are excluded from the digest. The disk digest must be paired with open versions for live results. A report describes source structure only. It cannot establish compiler semantics or authorize edits. Include edges point to indexed sources. Missing headers, unresolved vendor primitives, unrecognized options, scan limits, syntax errors and ambiguous candidates produce partial reports.

The server reuses unchanged documents, reverse caller lists and candidate bindings. It rebuilds the serialized view and checks cycles on each explicit report. A changed list, library, macro, compilation target or source order invalidates cached bindings. Run `python3 crates/one-hdl-lsp/tests/performance.py` with `ONE_HDL_LSP` pointing to the release executable for the 500-file timing and 5,000-file truncation probes.

## Evidence and test impact in 0.9.3

Run `one-hdl-lsp --project rtl/leaf.sv` from the project root for a JSON report
on saved files. Pass multiple changed paths to get separate witnesses. This
uses the same discovery and bounds as the LSP, without launching a compiler
or simulator. Use `files.f` to define source order and include paths.

`OneHDL/project` v1 adds three optional fields. `sourceDigests` maps root-relative
paths to SHA-256 of indexed disk content. Pair it with `openVersions` and the
ordered input descriptor when comparing a compiler run. `referenceCandidates`
lists each instance type token and its candidate declaration locations.
These are read-only, including when exactly one target exists.

`testImpact.matches` includes a file path from each changed source to each
reachable testbench. Detection uses naming, directory and explicit simulation
top hints. Paths are conservative at file granularity. A partial graph, unknown
change, conditional preprocessing, dynamic UVM or exhausted traversal budget
sets `broaden` and supplies reasons. An empty match list never proves coverage.

Platform builds probe the executable, record its capabilities and hash the
notice file alongside the executable in `manifest.json`.
