# One Verilog Core

A Rust and Tree-sitter backend shared by the One Verilog VS Code extension and the Zen Verilog Zed extension. Version 0.7.0 is the first extracted version. Both clients pin the same Git revision. The editor extensions own their UI, tool selection and project settings.

## Build and verify

Use stable Rust, a C compiler and Python 3.11 or later. From this directory run

```sh
cargo build --locked --bins
cargo test --locked --workspace
python3 crates/one-verilog-lsp/tests/smoke.py
python3 crates/one-verilog-lsp/tests/hdl_smoke.py
python3 crates/one-verilog-lsp/tests/project_smoke.py
python3 crates/one-verilog-lsp/tests/structure_smoke.py
python3 scripts/build.py target/staged
```

The staging command produces a host-native executable, SHA-256 metadata and license notices. It does not install software. Zed looks for `one-verilog-lsp` on PATH and can use `bsv-lsp` for Bluespec. VS Code stages the native binary for its extension host.

## Protocol

The server uses LSP over stdio. The unified server supports incremental document sync, document and workspace symbols, module definitions and references, instance navigation via call hierarchy, hover, completion and connecting empty instance port lists. The separate BSV entry point retains its original behavior.

The unified server advertises `experimental.oneVerilogStructure = 1`. Send `oneVerilog/structure` with `{"uri":"file:///demo/top.sv"}`. A missing document returns null. Otherwise the response contains schema 1, URI, document version, hasErrors and modules. Each module supplies its name, declaration and selection ranges, parameter names, port names and instances. Instances include target, targetRange, name, selection, range, connected names, empty port-list range and generated flag. All ranges use zero-based UTF-16 positions. Clients must discard replies for superseded versions.

The project scanner accepts workspace folders and root-level files.f lists. Set initializationOptions.fileLists to an empty array for open buffers only. Relative -f and -F entries resolve from the containing list. Discovery excludes symlinks and paths outside a root. Names are resolved within the closest workspace folder, preferring a unique declaration in the same file. Ambiguous results have no definition.

## Scope and provenance

The parser tracks syntax, including incomplete edits. It does not preprocess macros, evaluate generate conditions, elaborate instances, format code or replace Slang. The walk that extracts symbols currently runs on the complete updated syntax tree.

The initial Rust server, HDL libraries and independent Bluespec grammar were extracted from [zed-one-verilog](https://github.com/Chaleyu/zed-one-verilog). See the MIT license and per-crate notices. The SystemVerilog parser comes from tree-sitter-systemverilog 0.3.1 under MIT.
