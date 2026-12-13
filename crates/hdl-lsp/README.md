# hdl-lsp

The `hdl-lsp` package builds the default `one-hdl-lsp` binary and the
standalone `bsv-lsp` binary. The following documentation covers the
BSV entry point. See [One HDL](../../README.md#protocol)
for the unified server and Verilog/SystemVerilog features.

A small Language Server Protocol implementation for Bluespec SystemVerilog,
using [hdl-bsv](../hdl-bsv) for language analysis and
[tree-sitter-bsv](../../grammars/tree-sitter-bsv) for parsing.
Both server entry points use the same BSV implementation.

It is the companion server for the one-hdl Zed extension. It is intentionally
small: it complements the parser, it is not a replacement for the BSC compiler.

## Features

- Incremental UTF-16 synchronization (`textDocument/didOpen` / `didChange`).
- Syntax diagnostics for tree-sitter ERROR and MISSING nodes.
- Document symbols for packages, modules, interfaces, typeclasses, typedefs,
  functions, methods, rules, and variable declarations.
- Completion for BSV keywords, built-in types, and declarations in open files.
- Hover for keywords, built-in types, and documented identifiers.
- Go-to-definition for declarations in any open document.

## Build and run

```sh
cargo build --release --locked
# Put the binary on PATH so the Zed extension can find it:
install -m 755 ../../target/release/bsv-lsp ~/.local/bin/bsv-lsp
```

The server speaks LSP over stdin/stdout. It does not compile or simulate BSV;
use BSC for that.

## Test

```sh
cargo test --locked -p tree-sitter-bsv -p hdl-bsv -p hdl-lsp
cargo build --locked
python3 tests/smoke.py
python3 tests/hdl_smoke.py
python3 tests/benchmark.py
```

The smoke test drives the server over JSON-RPC and checks symbols, completion,
hover, definition, and syntax diagnostics.

## Limitations

- Diagnostics are syntax-only; no type checking or elaboration.
- Definition lookup is name-based across open documents, not scope-resolved.
- No rename, references, formatting, or code actions yet.

## License

MIT.
