# tree-sitter-bsv (independent)

An independent Tree-sitter grammar for Bluespec SystemVerilog, maintained for the
[zen-verilog](https://github.com/Chaleyu/zed-one-verilog) Zed extension.

The grammar is written from the language structure described by the official BSC
reference guide. It is **not** a line-by-line port of `BSV_lang.tex` and does not
yet cover all 299 grammar rules in that document. The goal is a useful editor
grammar first: modules, interfaces, packages, typeclasses, rules, methods,
types, expressions, statements, comments, strings, and numeric literals.

## Status

- Parser generation: clean with `tree-sitter-cli 0.27.x`.
- Sample corpus: parses `examples/counter.bsv` without ERROR/MISSING nodes.
- Highlight query: `queries/highlights.scm`, validated with `tree-sitter query`.
- Editor integration: used as the BSV grammar by zen-verilog; the companion
  `bsv-lsp` server implements symbols, completion, hover, definitions, and
  syntax diagnostics.

## Development

```sh
tree-sitter generate
tree-sitter parse examples/counter.bsv
tree-sitter query queries/highlights.scm examples/counter.bsv
```

Run `cargo test --locked` for the parser corpus and highlight query.

## Coverage and limitations

Covered: package/module/interface/typeclass/instance, imports/exports,
typedefs, functions, methods, rules, begin/if/case/for/while/return,
assignments, operators, calls, field access, indexing, concatenation, casts,
type applications, comments, strings, and common literal forms.

Not yet complete: the full official type system and scheduling annotations,
every attribute/proviso form, and every corner of the reference BNF. Unknown
constructs should be added with a focused example and a corpus test rather than
loosening the grammar globally.

## License

MIT. See `LICENSE`.
