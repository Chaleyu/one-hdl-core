# One HDL Core

A Rust and Tree-sitter backend shared by the One HDL extensions for VS Code and Zed. Version 0.7.0 is the first extracted version. Each client pins a tested Core revision. The editor extensions own their UI, tool selection and project settings.

See the [1.x development plan (中文)](docs/development-plan.md) for milestones, compatibility checks and performance baselines.

## Build and verify

The [`hdl-lsp` package](crates/hdl-lsp) provides the Rust library `hdl_lsp`
and two executable targets, `one-hdl-lsp` (default) and `bsv-lsp`.
Use `cargo run --locked -p hdl-lsp -- --capabilities` to probe the unified server.

Use stable Rust, a C compiler and Python 3.11 or later. From this directory run

```sh
cargo build --locked --bins
cargo test --locked --workspace
python3 crates/hdl-lsp/tests/smoke.py
python3 crates/hdl-lsp/tests/hdl_smoke.py
python3 crates/hdl-lsp/tests/members_smoke.py
python3 crates/hdl-lsp/tests/chisel_smoke.py
python3 crates/hdl-lsp/tests/spinalhdl_smoke.py
python3 crates/hdl-lsp/tests/editor_map_smoke.py
python3 crates/hdl-lsp/tests/vhdl_smoke.py
python3 crates/hdl-lsp/tests/tcl_smoke.py
python3 crates/hdl-lsp/tests/tools_smoke.py
python3 crates/hdl-lsp/tests/compile_smoke.py
python3 crates/hdl-lsp/tests/diagnostics_smoke.py
python3 crates/hdl-lsp/tests/compilers_smoke.py
python3 crates/hdl-lsp/tests/design_smoke.py
python3 crates/hdl-lsp/tests/interfaces_smoke.py
python3 crates/hdl-lsp/tests/semantics_smoke.py
python3 crates/hdl-lsp/tests/evidence_smoke.py
python3 crates/hdl-lsp/tests/trace_smoke.py
python3 crates/hdl-lsp/tests/project_smoke.py
python3 crates/hdl-lsp/tests/structure_smoke.py
python3 crates/hdl-lsp/tests/graph_smoke.py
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

### Declaration details and navigation (development)

`OneHDL/structure` schema 1 keeps the ordered string arrays `ports` and
`parameters`. Optional `portDetails` and `parameterDetails` follow the same
order. Both have `name`, `selection` (identifier), `range` (declaration),
`dataType` and `unpackedDimensions`. Ports include `direction` and
`packedDimensions`. Parameters include `kind` (`value` or `type`) and
`defaultExpression`. Text is preserved without evaluating widths. Unknown
scalar details are null. For non-ANSI ports, navigation prefers the body
declaration. See the [response examples](fixtures/structure/details.json).

Hover, completion, definition and references support named ports and
parameter overrides. In `.count(q)`, `count` resolves through the instance
type and `q` can resolve to a local signal. Member references cover explicit
named connections. Local navigation covers direct signal uses in modules
and nested blocks. Hierarchical expressions, tasks, functions, macros and
implicit wildcard connections require deeper analysis.

The connect-ports action lists missing names and appends them to a named
list or fills an empty one. Positional, wildcard, duplicate, unknown and
malformed connections suppress the edit. Clients advertising
`workspace.workspaceEdit.documentChanges` receive a versioned edit.
Other clients must check freshness before applying `changes`.

### Generation previews (development)

Check `experimental.OneHDLGenerate == 1` independently. Send
`OneHDL/generate` at the name of a module declaration in the current snapshot.

```json
{
  "uri": "file:///demo/counter.sv",
  "version": 6,
  "position": {"line": 0, "character": 8},
  "kind": "testbench",
  "parameterStyle": "literalDefaults"
}
```

Choose `instance` or `testbench`. The default `sameName` style produces
`.WIDTH(WIDTH)`. With `literalDefaults`, simple defaults produce `.WIDTH(8)`
and dependent expressions keep the original module default by omitting the
override. The schema 1 result includes `uri`, `version`, `module`, `text` and
`warnings`. Invalid selections and stale versions return invalid params.
Review warnings for required parameters or missing interface declarations.
Supply clock, reset and stimulus explicitly. The service returns text only.
Recheck the version before using a preview. Set `ONE_HDL_SLANG` to a local
Slang executable to compile both styles in `members_smoke.py`.

## Mixed HDL projects (development)

Run the unified server in a trusted project root. The included
[mixed design](fixtures/mixed/chip.xpr) is a small static XPR fixture.

```sh
cargo build --locked --bins
cd fixtures/mixed
../../target/debug/one-hdl-lsp --design
../../target/debug/one-hdl-lsp --design --xpr chip.xpr --target simulation
```

The design fixture has two paths from `top` to the same Verilog `leaf`.

```text
top (SV)
├─ u_bridge → Bridge (VHDL) → rtl → u_leaf → leaf (Verilog)
└─ u_wrapper → mkWrapper (BSV) → child → mkLeaf → BVI → leaf (Verilog)
```

The simulation target adds `tb`. The importer reads enabled HDL entries
from design and, for simulation, simulation file sets in XML order.
It understands file libraries, top, literal include paths, simple defines,
`UsedIn`, `$PPRDIR`, `$PSRCDIR` and `$PGENDIR`. Paths must stay in the
owning workspace. Invalid XML, DTDs and oversized input are rejected.
Missing files and unexpanded IP, block designs and netlists are reported
as incomplete. No Tcl scripts, Vivado processes or generators are run.

A single root-level XPR is detected automatically and takes precedence over
the default source lists. With several projects, select one using `--xpr`
or the request's `xpr` field. If Vivado lists only generated RTL, an explicit
`bsv.f` supplies original packages when the XPR contains no BSV. Without an
XPR the design combines the SV input, `vhdl.f` and `bsv.f` or their scan
fallbacks. Each compiler receives only its own language. Explicit editor
SV overrides still control the existing SV graph and compilation requests.
The `--project` command and `OneHDL/project` retain their SV schema.

When `experimental.OneHDLDesign = 1`, send `OneHDL/design` with
`{rootUri, target: "design"}` or `{rootUri, target: "simulation", xpr: "chip.xpr"}`.
The query needs no compiler permission. It uses saved project files and
live source buffers. Treat all indices as local to the returned snapshot.

- `sources` and `sourceUris` share indices. `fileDependencies[i]` lists
  distinct source indices directly required by file i for the recorded edges.
- `nodes` contains declarations, UTF-16 ranges and source indices.
  `roots`, `topCandidates` and `cycles` refer to node indices.
- `edges` records the source, optional owner index `from`, instance, target,
  candidate indices, kind and state. Traverse only resolved child edges.
  Imports are file dependencies. `implementation` connects a VHDL entity
  to an architecture. Cycles are finite witnesses.
- `inputDigest` identifies the saved inputs. `snapshotDigest` reflects
  editor bytes. Check `openVersions` and refresh before navigating.
  Standard LSP incoming and outgoing calls reject stale mixed items.

These are static candidates. VHDL names use ASCII case folding. Native
same-library targets take precedence. A BSV module needs an explicit
`synthesize` attribute for an SV instance to find it. BSV Tree-sitter analysis
covers simple `mk*` constructor binds, imports and BVI wrappers. Component
binding, generated names, preprocessing, type and port compatibility,
Vivado run configuration and elaboration require independent verification.
The importer preserves declared order without reproducing Vivado compile-order
calculation. Compilers still run independently.

## Cross-language interface checks (development)

Build the unified server and run the [SV → VHDL → SV example](fixtures/interfaces).

```sh
cargo build --locked --bins
(cd fixtures/interfaces && ../../target/debug/one-hdl-lsp --check-interfaces)
```

The first instance maps `N*2` to VHDL `WIDTH`. The component maps that
generic to Verilog `W`. All three interfaces resolve to eight bits. Change
`.WIDTH(N*2)` to `.WIDTH(7)` to see the two connections that disagree.

Both `--design` and `OneHDL/design` include these fields when
`experimental.OneHDLInterfaces = 1`. The CLI also accepts `--check-interfaces`
with the same XPR and target options. It prints the same JSON and exits
0 for `matched`, 1 for `mismatch`, or 2 for `partial`, `none` or input failure.
Ordinary `--design` retains its original exit behavior.

* `interfaceStatus` is independent of structural `completeness`. Warnings
  take precedence over incomplete results. Inspect every finding even if
  some checks succeeded. `none` means no applicable checks.
* `interfaceChecks[].edge` indexes `edges`. `interfaceDiagnostics` includes
  a zero-based source index, UTF-16 range, code, severity and message.
  File-level BSC checks have a null edge. Resolve locations using the same
  report's `sourceUris` and discard results when the snapshot changes.
* Named, implicit SV and positional associations support generic/parameter
  defaults, overrides, missing required inputs, unknown and repeated names,
  direction conflicts, sized literals, simple signals and packed ranges.
  VHDL formal names fold ASCII case. Component declarations match RTL names
  exactly. Unconnected inputs are interface warnings even when a tool permits
  them. Output ports may be left open.
* Each reachable instance has its own parameter environment. Multiple
  checks can share a structural edge. Use `path` to tell them apart.
  Unsupported expressions and wildcards produce informational findings.
  Package-defined components and full language conversion rules still
  require a compiler.

### BSC output

Include both the BSV package and its generated Verilog in the active source
lists. The checker never starts BSC. For an exported `(* synthesize *)`
module, `bsvRtl` lists the source node, exact-name RTL candidates, selected
node, file digests and status. A match requires a unique single-module file
with a recognizable BSC header and port table. Names, directions and sizes
are compared against the parsed RTL. Instances using that RTL are checked
even when both endpoints are Verilog. Explicit BVI clock and reset pins
must be single-bit inputs. Missing, modified, ambiguous and unverified
outputs remain visible. The header is structural evidence only.

After a trusted generation, review `bsvRtlBaseline` and optionally save that
object as `bsv-rtl.lock.json` in the root. Use a temporary file so shell
redirection cannot truncate an existing baseline during inspection.

```sh
one-hdl-lsp --design | jq -e '.bsvRtlBaseline | select(length > 0)' > baseline.tmp
```

Review the pairs before renaming the file. Paths are compared as data.
A baseline pins the selected source and output bytes by SHA-256. Changes
produce `bsc-stale`. It cannot authenticate the generator or detect changes
in transitive packages, flags or tool versions. Regenerate independently
before accepting a new baseline. Run the [protocol test](crates/hdl-lsp/tests/interfaces_smoke.py)
with `ONE_HDL_TEST_COMPILERS=1` and BSC on PATH or set `ONE_HDL_BSC` to its
absolute path to exercise a fresh build.

## Instance elaboration and semantic queries (development)

Build the unified server with `cargo build --locked --bins`. Try the
[parameterized SV example](fixtures/semantics) from the repository root.

```sh
(cd fixtures/semantics && ../../target/debug/one-hdl-lsp --design)
(cd fixtures/semantics-vhdl && ../../target/debug/one-hdl-lsp --design)
(cd fixtures/semantics-bsv && ../../target/debug/one-hdl-lsp --design)
```

The SV example imports a package, reads a header and uses a loop index
inside a macro argument. The same module has two distinct invocations.

| Instance | WIDTH | ADDR | Packed packet | Selected branch |
|---|---:|---:|---:|---|
| `top.lanes[0].u_lane` | 4 | 2 | 5 bits | `small_width.low` |
| `top.lanes[1].u_lane` | 8 | 3 | 9 bits | `large_width.high` |

### Reading the design report

The existing `nodes` and `edges` describe source structure including generate
alternatives. For the active static expansion use the additional fields
below. They are available from `--design` and `OneHDL/design`. The server
advertises `OneHDLElaboration`, `OneHDLTypes`, `OneHDLPreprocessor` and
`OneHDLSemantics`, all at revision 1.

* `elaboration.instances` holds the path, node index, incoming edge,
  evaluated integers and known layouts of each instance. The configured
  top takes priority over inferred roots. BSV exports can also be roots
  for BVI verification. SV and VHDL static if, case and bounded loop
  branches use the caller's values. Inspect `elaboration.issues` for
  unresolved constants, cycles, ambiguous architectures and limits.
  A structural cycle in `cycles` may terminate during static expansion.
  A recursive branch stops on a repeated ancestor `specializationId`
  or at the depth limit of 64. Siblings may share a specialization.
  Paths include implicit SV `genblkN` names and constant instance array
  indices. Signal tracing stops at `instance-array-port` where a port
  connection would require distributing bits across array elements.
  See [SV constant evaluation](#sv-constant-evaluation) for packed values
  and projection limits. VHDL retains its checked integer evaluator.
* `elaboration.typeDiagnostics` records potential truncation, extension,
  signedness changes and array shape differences in simple assignments.
  Layouts contain element or packed `bits`, `signed` and `unpacked` lengths.
  Ordered `members` carry nested layouts and, for packed SV fields, an
  `lsb` offset. An instance's `typeIds` index `elaboration.typeCatalog`
  by structural layout. Both type and specialization IDs are local to
  the current report. The existing inline `types` remain available.
  Unknown layouts are omitted. These findings are advisory and do not
  control the interface check exit code.
* `preprocessing` lists each SV source's inactive lines, transitive include
  indices and macro use/definition locations. Columns are zero-based UTF-16.
  Only headers available in the selected project snapshot can be read.
  Macro calls support defaults, nested arguments, token pasting and
  macro-quoted strings. Each entry in `expansions` retains the original
  and expanded column ranges. Its `frames` record nested calls, parent
  indices, definition sites, paste counts and stringification counts.
  A substituted argument may have no unique output range. Calls must
  fit on one physical line. Headers support macros and file-level
  declarations. Arbitrary statement splicing remains unsupported.
  On preprocessing errors the original text is retained for structural
  recovery. Check `issues` before relying on any recovered result.
* `semantics.scopes`, `symbols` and `references` are indexed within one
  snapshot. Use a symbol's scope to find its source. References preserve
  all candidates on ambiguous lookup. Resolution covers lexical names,
  package imports, structural instance targets and simple field chains
  on SV typedefs and VHDL records. VHDL function lookup uses arity and
  known types of simple positional arguments. Unknown arguments can
  leave multiple candidates. Indexed member chains, full inheritance
  and general overload conversions remain outside this analysis.

Run `python3 crates/hdl-lsp/tests/advanced_smoke.py` after building the
debug binaries. Set `ONE_HDL_TEST_COMPILERS=1` to also compile the type
examples with Slang and GHDL and compare recursive instance paths with
Slang's AST.

Use repeatable `--define NAME=VALUE` to override the active design's SV
macros. By default each source begins with project defines. Use
`--single-unit` to share macro state across non-header SV sources in
project order. LSP equivalents are `defines` (a string array) and
`singleUnit` (boolean). These read-only query options affect the snapshot
digest and leave compiler invocation settings unchanged.

For a focused lookup send `OneHDL/semantic` with the same project options,
`uri`, UTF-16 `position` and optionally the previous `snapshotDigest`.
A stale digest or a file outside the selected input is rejected. The
response includes `state`, `definitions`, unambiguous `references` and
the current digest. Symbol IDs cannot be reused across snapshots.
No request applies edits or starts an external compiler.

The [protocol test](crates/hdl-lsp/tests/semantics_smoke.py) exercises all
three fixtures. Set `ONE_HDL_TEST_COMPILERS=1` to additionally compile them
using Slang, GHDL and BSC on PATH or their absolute-path overrides.

### SV constant evaluation

[hdl-value](crates/hdl-value) stores packed integers with independent X and
Z masks. [hdl-elab](crates/hdl-elab/src/sv) propagates expression widths
before evaluating arithmetic, comparisons, shifts, reductions, conditionals,
concatenations, repetitions and constant selects. Explicit casts, signed
extension, assignment truncation and two-state conversion apply at the
declared boundary. The default unsized decimal mode is signed 32-bit.
Use sized literals for wide constants. The implementation limits a value to
65,536 bits, expression text to 8 KiB and nesting to 40, with additional
work limits for exponentiation, function calls and expansion.

The [packed fixture](fixtures/semantics-values/top.sv) passes a 128-bit value
and an X/Z mask into a child. Its bus is 100 bits wide. The schema 1
`values` map exposes only known SV integers in the JavaScript safe range.
Other packed values remain available for local evaluation and comparison
in `packedParameter` evidence rows. The independent Slang test below
checks 310 expressions for bit patterns, widths and signedness.

Supported queries include `$clog2`, `$bits`, `$signed`, `$unsigned`,
`$isunknown`, `$countones` and range queries on flat descending zero-based
vectors. `$bits` accepts primitive packed types. Module-local automatic
functions with one return expression and matching explicit `int` or
`integer` inputs and result are supported. Use a compiler for arbitrary
bounds, procedural bodies, recursion, overloads and full elaboration.

```sh
cargo test --locked -p hdl-value -p hdl-elab -p hdl-types
# With Slang on PATH or ONE_HDL_SLANG pointing to its executable
cargo test --locked -p hdl-elab --test sv slang_differential -- --ignored --nocapture
```

## Compiler evidence (M22)

Run explicitly in a trusted project with a local compiler. For example,
from the repository root after building the binaries, run

```sh
(cd fixtures/semantics && ../../target/debug/one-hdl-lsp --compiler-evidence slang)
(cd fixtures/semantics-vhdl && ../../target/debug/one-hdl-lsp --compiler-evidence ghdl)
(cd fixtures/semantics-bsv && ../../target/debug/one-hdl-lsp --compiler-evidence bsc)
ONE_HDL_TEST_COMPILERS=1 python3 crates/hdl-lsp/tests/evidence_smoke.py
ONE_HDL_TEST_COMPILERS=1 python3 crates/hdl-lsp/tests/differential_smoke.py
```

The CLI accepts the same design selection flags as `--design`. Slang receives
the selected SV defines, library, include order and `--single-unit` setting.
GHDL uses VHDL libraries. BSC uses the project BSV defines and package path.
Only the selected compiler runs. The normal design, save and diagnostic
paths do not request these exports.

| Tool | `coverage` | Compared against Core |
| --- | --- | --- |
| Slang | `elaboratedAst` | Instances, four-state parameters, packed fields, widths, available signedness, unpacked dimensions, declarations, member and loop variable bindings |
| GHDL | `libraryUnits` | Library units from `--dir` plus generic and port declarations from `--file-to-xml` |
| BSC | `compiledPackages` | Compiled packages, synthesized modules, scheduled method and rule names |

The unified server advertises `OneHDLCompilerEvidence: 1`. Set
`ONE_HDL_LSP_TOOLS=slang,ghdl,bsc` in the launching environment to allow
all three, or list a subset. First request `OneHDL/design`. Send its
`inputDigest` and `snapshotDigest` to `OneHDL/compilerEvidence` with the
same `rootUri`, optional `xpr`, `target`, `defines`, `singleUnit` and a
single `tool`. The request accepts no executable, artifact path or extra
arguments. It includes unsaved content. A stale digest or changes to the
project, sources or open versions during the run invalidate the result.

Schema 1 includes the compiler `version`, effective `project`, ordered
`compiler.inputs` with SHA-256 hashes, native status and deduplicated
diagnostics, plus Slang's observed `dependencies`. Native parser recovery
is recorded under `analysisIssues` for the affected language and leaves
other compiler runs available. Slang exports a detailed
source-annotated AST (16 MiB limit) and dependency manifest (1 MiB limit)
in the temporary build directory. Unknown dependencies block import.
The [Rust importer](crates/hdl-tools/src/evidence/slang.rs) resolves
export-local addresses in memory. Paths in the AST are lookup keys only.

Each `checks` row has a `kind`, `key`, `core`, `compiler` and `status`.
Location pairs use a `sourceUris` index and a zero-based UTF-16 position.
Node and symbol IDs refer to the corresponding design snapshot. The
first 20,000 rows are retained with `truncated` indicating any omission.
Counters include all comparisons. See `limitations` for skipped items
without a row, and `importError` for artifact errors.

* Slang's `packedParameter` compares exact bits, including X/Z, width and
  signedness. Above 512 bits the report displays the SHA-256 of the binary
  digits. The comparison uses the full value. For plain decimal integers
  with missing type signedness, `parameter` and `parameterWidth` report
  the known facts. `field` rows compare declaration order, name, width,
  offset and available signedness. A loop variable handle can refer to a
  unique direct genvar declaration within its own generate block.
* GHDL uses only entities from the staged files of the requested library.
  Each `generic` or `port` key names the library, entity and zero-based slot.
  Checks cover names, base type marks, directions and simple integer
  defaults. Constraints and elaborated generic overrides remain outside
  this comparison. The XML limit is 4 MiB and 150,000 nodes per library.
* BSC uses `-show-schedule` for modules already selected for synthesis.
  `scheduledModule`, `method` and `rule` rows require a matching schedule
  and nonempty elaboration artifact. The total schedule limit is 4 MiB.
  Renamed or inlined entries without an unambiguous declaration stay
  unknown. This checks names only, without evaluating scheduling predicates.
  Optional GHDL or BSC export failures populate `detailError` and retain
  independently verified library units or packages.

- `matched` (exit 0) applies only to the stated coverage.
- `mismatch` (exit 1) means at least one definite discrepancy.
- `partial` (exit 2) includes unknown comparisons or insufficient evidence.
  The SV fixture exercises this case with Slang 12.2.0. It omits signedness
  on packed structs. The recursive fixture matches both genvar references.
- `blocked` (exit 2) means compilation or import failed. Invalid arguments
  or stale input also exit 2 and report an error without a comparison.

These read-only comparisons do not authorize edits, change symbol
resolution or publish diagnostics. Native tools require trusted inputs.
Temporary staging does not sandbox compiler execution.

### Differential tests and semantic cache

The [compiler matrix](crates/hdl-lsp/tests/differential_smoke.py) uses
portable fixtures by default. With real compilers enabled, it reports
versions, matched counts by kind and skipped counts for each fixture.
Set `ONE_HDL_SLANG_VERSIONS`, `ONE_HDL_GHDL_VERSIONS` or
`ONE_HDL_BSC_VERSIONS` to a list of local executables separated by the
platform path separator to run multiple builds. Each build must meet the
fixture's minimum coverage and produce zero definite mismatches.

The LSP server keeps one immutable native design report. Every query
still resolves project inputs and hashes disk and editor text. The key
includes the root, editor path, project configuration and revision, XPR,
macro and compilation unit settings, BSV RTL baseline and open versions.
A changed key triggers a full rebuild. CLI queries and external compiler
results bypass the cache. Evidence and trace requests recheck the snapshot
before returning. The local benchmark measures 51 builds of 129 instances
per mode, including input reads, excluding JSON transport and compilation.

```sh
cargo test --locked --release -p hdl-lsp --lib semantic_cache_benchmark -- --ignored --nocapture
```

## Signal tracing (M23)

The [hdl-trace engine](crates/hdl-trace) builds an on-demand directed graph
from the active design. Build the binaries, then try the [trace fixture](fixtures/trace).

```sh
cd fixtures/trace
../../target/debug/one-hdl-lsp --signal-trace top.mid
../../target/debug/one-hdl-lsp --signal-drivers 'top.taps[1].probe.din'
../../target/debug/one-hdl-lsp --signal-loads top.mid --max-depth 1
../../target/debug/one-hdl-lsp --signal-trace top.mid --verify-slang
```

Use an exact, unique `instance.path.signal` from the current elaboration.
Quote generated names containing brackets. VHDL local names are folded to
lowercase. All three commands accept the same project and preprocessor
options as `--design`. The default depth is 24 (allowed 1–128) and the
default link budget is 500 (allowed 1–4096). Set `--max-depth` and
`--max-links` to override them. The third command intentionally returns
a partial trace and exit 2.

| CLI | Unified LSP request | Reachable signals |
| --- | --- | --- |
| `--signal-trace` | `OneHDL/signalTrace` | Both directions independently |
| `--signal-drivers` | `OneHDL/signalDrivers` | Upstream only |
| `--signal-loads` | `OneHDL/signalLoads` | Downstream only |

The server advertises `OneHDLSignalTrace: 1`. First obtain a design with
`OneHDL/design`. Pass the same `rootUri`, `xpr`, `target`, `defines` and
`singleUnit` options, the required `snapshotDigest`, an optional
`inputDigest`, and `signal`. Optional fields are `maxDepth`, `maxLinks`
and `verifySlang`. For example, substitute values from the active project
in this request body.

```json
{
  "rootUri": "file:///workspace/trace",
  "snapshotDigest": "<from OneHDL/design>",
  "signal": "top.mid",
  "maxDepth": 24,
  "maxLinks": 500,
  "verifySlang": false
}
```

Schema 1 returns the snapshot identity, open versions, `sourceUris` and
the following graph data.

- `nodes` carries concrete paths, declaration ranges, directions and
  available widths. `instance` indexes `elaboration.instances`, and
  `symbol` when present indexes `semantics.symbols` in that same design.
- `links` always point from driver to load, including upstream queries.
  The `source` index and UTF-16 `range` locate the port map or assignment.
  `drivers` and `loads` list transitive paths excluding the query signal.
- `cycleDetected` describes the returned subgraph. `multipleDrivers`
  identifies visited nodes with several incoming connections in the full
  graph. Neither flag is a compiler diagnostic. `truncated` indicates a
  search limit. `stops` records explicit open ports and unresolved boundaries.

The first version follows whole named signals through direct SV port
connections, continuous assignments, net initializers, VHDL direct entity
maps and simple concurrent assignments. It distinguishes repeated instances
and named generate branches. Procedural assignments, slices, operators,
wildcards, bidirectional ports and ambiguous bindings can stop a path.
Generate-local nets, component binding, BSV scheduling and general
expression dataflow are outside this scope. A complete result applies
only to supported structural connections.

Slang verification is opt-in for trusted SV projects. The server host must
also allow `slang` in `ONE_HDL_LSP_TOOLS`. The [M22 compiler run](#compiler-evidence-m22)
uses the same snapshot including unsaved text. Slang's own connections,
net initializers and continuous assignments are resolved from export-local
symbol IDs. The comparison checks module definition sites and distinct
`[from, to, kind]` triples in the expanded directions. The report separates
`coreOnly`, `slangOnly`, `differentDefinitions` and unknowns. An incomplete
export can make verification partial. A discrepancy leaves the Core graph
intact. Stale requests and changes during analysis invalidate the response.

Exit 0 indicates `complete`, 1 a verified `mismatch` and 2 a `partial` or
`blocked` result. Invalid inputs and stale snapshots exit 2 without a graph.
Run `ONE_HDL_TEST_COMPILERS=1 python3 crates/hdl-lsp/tests/trace_smoke.py`
from the repository root to include live Slang comparisons. Editor integration
is deferred to M23.7.

## External tools (development)

[`hdl-tools`](crates/hdl-tools) runs a selected local program on explicit
Verilog, SystemVerilog, VHDL or Bluespec SystemVerilog inputs. There is no installation step in Core.
`--tools` lists executable names, override variables and resolved paths
(`null` when missing) without running any of them.

| ID | Executable | Purpose | Absolute path override |
| --- | --- | --- | --- |
| `ghdl` | `ghdl` | Analyze VHDL-2008 | `ONE_HDL_GHDL` |
| `bsc` | `bsc` | Compile Bluespec packages | `ONE_HDL_BSC` |
| `slang` | `slang` | Compile and elaborate SystemVerilog | `ONE_HDL_SLANG` |
| `iverilog` | `iverilog` | Check compilation with `-g2012 -tnull` | `ONE_HDL_IVERILOG` |
| `verilator` | `verilator` | Check with `--lint-only` | `ONE_HDL_VERILATOR` |
| `verible-syntax` | `verible-verilog-syntax` | Check syntax | `ONE_HDL_VERIBLE_SYNTAX` |
| `verible-lint` | `verible-verilog-lint` | Check style rules | `ONE_HDL_VERIBLE_LINT` |
| `verible-format` | `verible-verilog-format` | Preview formatting for one file | `ONE_HDL_VERIBLE_FORMAT` |

An override takes precedence even if invalid. Otherwise Core searches absolute
PATH entries. From the repository root, after a debug build, run

```sh
target/debug/one-hdl-lsp --tools
target/debug/one-hdl-lsp --tool slang fixtures/chisel/Counter.sv
target/debug/one-hdl-lsp --tool verible-format fixtures/chisel/Counter.sv
```

The CLI accepts ordered UTF-8 files under the current directory with suffix
`.v`, `.vl`, `.vh`, `.sv`, `.svh`, `.vhd`, `.vhdl` or `.bsv`. Exit code 0 indicates success, 1 a
tool-reported failure and 2 invalid input or an execution problem. Request
and I/O errors go to stderr. A completed request prints a JSON report.

The unified server advertises `experimental.OneHDLTools = 1`. **Execution
is disabled by default.** A trusted host can set the server environment
variable `ONE_HDL_LSP_TOOLS=slang,verible-format` before launch. Send
`OneHDL/tools` with no params to list enabled IDs and availability.
Send `OneHDL/tool` with parameters like these to run one tool.

```json
{"tool":"slang","documents":[{"uri":"file:///demo/top.sv","version":3}]}
```

All documents must match the tool and be indexed under the same workspace
root. The server uses the current snapshots, including unsaved text, and
rejects stale versions and edits during execution. The response includes
`documents`. Recheck versions before displaying or applying any preview.
The server runs up to two tools concurrently and never publishes these
diagnostics automatically. Client requests cannot supply executables or flags.

Schema 1 reports contain `tool`, ordered `inputs` with relative paths and
SHA-256 hashes, `status` (`success`, `failed`, `unavailable`, `launchError`,
`timeout` or `outputLimit`), nullable `exitCode`, `stdout`, `stderr` and up to
4096 parsed `diagnostics`. Positions use native one-based lines and optional
columns. Column units depend on the tool. Check raw messages for unsupported
formats. Formatter stdout is returned only on success as `formattedText`.

The file-level commands pass each selected file in a temporary directory,
preserving relative paths. These commands do not expand project lists or add include
directories, macros or libraries. Limits are 4096 files, 2 MiB each, 16 MiB
total, 30 seconds per run and 4 MiB per output stream. **Use trusted tools
and sources only.** Temporary copies protect the originals during ordinary
formatting. The process inherits host access and can read external includes.
A successful check alone cannot establish full project correctness.

The default smoke test builds a small Rust stand-in. Set
`ONE_HDL_TEST_TOOLS=1` when running `python3 crates/hdl-lsp/tests/tools_smoke.py`
to also test all six installed programs with valid and broken inputs.

## Project compilation (development)

`--project-tool` shares [project discovery](#project-queries-in-082), ordered
sources and indexed snapshots with `--project` and the Verilog workspace.
Use `slang`, `iverilog` or `verilator` for project checks. Verible remains
available through `--tool` for file-level tasks. To try the
[sample project](fixtures/compilation/files.f) after a debug build, run

```sh
cd fixtures/compilation
../../target/debug/one-hdl-lsp --project
../../target/debug/one-hdl-lsp --project-tool slang
```

### Compilation inputs

The CLI uses `files.f` in the working directory or the sorted workspace
scan. The server uses the active input for the requested root, including
`initializationOptions.fileLists` or the latest `OneHDL/project` override.
File lists are parsed as data. Paths in nested `-f` and `-F` lists resolve
from the containing list. Options apply to the project as follows.

| File list | Project field | Compiler behavior |
| --- | --- | --- |
| `-I dir`, `-Idir`, `+incdir+dir` | `includeDirs` | Preserve search order and recreate directories in the temporary tree |
| `-D NAME=value`, `-DNAME`, `+define+NAME=value` | `defines` | Pass one argument per macro in order |
| `-top chip`, `--top chip` | `top` | Select the elaboration root |
| `-work rtl` | `sources[].library` | Assign subsequent units to a logical library until the next `-work` |
| `-v cells.v` | `sources[].libraryFile` | Mark a library file, preserving its position in the source list |

The `target` field distinguishes design and simulation inputs. Both modes
run checks only. No simulation, build script or arbitrary argument is run.
The index follows literal `.vh` and `.svh` includes recursively on disk,
starting at the including file and then searching the configured directories.
Newly discovered headers appear after explicit sources with `origin: "include"`.
Headers are copied into the snapshot without becoming compilation units.
List headers explicitly for macro-generated includes or a new include
introduced only in a dirty buffer. Compiler-specific lookup and preprocessing
can differ from the static graph.

A single logical library is supported by all three tools. For multiple
libraries, use Slang with a unique explicit top. Core chooses its library as
the default, writes a temporary library map and adds search libraries in
first-use order, starting with the default. An empty library denotes `work`.
Icarus uses an internally generated list when library files are interleaved
with regular sources. Incomplete inputs, unsupported library mappings and
invalid option values are rejected before execution. Source syntax and
unresolved design references can still be checked by the compiler.

### GHDL and BSC projects

From a trusted project root run `one-hdl-lsp --project-tool ghdl` or
`one-hdl-lsp --project-tool bsc`. Without a [Vivado project](#mixed-hdl-projects-development), each compiler reads its own manifest.
With no manifest, Core recursively selects that language's disk files in
path order, excluding hidden entries, symlinks, build directories and nested
workspace roots. Use a manifest when dependency order or membership matters.
Each nonblank line is one root-relative source path or one of the directives
below. Lines beginning with `#` are comments. Save the list before checking.
Shell expansion, arbitrary flags and paths outside the root are rejected.

A root-level `vhdl.f` specifies VHDL-2008 analysis order. The initial library
is `work`. Each `-work` directive applies until the next one.

```text
-work util
lib/defs.vhd
-work work
rtl/top.vhdl
```

GHDL analyzes successive groups with `-a` and a temporary library catalog.
A root-level `bsv.f` lists Bluespec packages and optional global defines.

```text
-D WIDTH=8
rtl/Top.bsv
lib/Types.bsv
```

BSC uses `-u -sim` to compile packages, searching listed parent directories in
first-use order and then the standard libraries. List imported source files
explicitly. Generated objects, library catalogs and intermediate files stay
in a per-run directory. Checks stop on a failed step and share the execution
limits above. Core does not run simulation, synthesis or mixed-language
elaboration. These lists select diagnostic inputs independently of the SV
graph, editor build tasks and vendor project files.

The unified server advertises `experimental.OneHDLCompilerProject = 1`.
For an enabled compiler, request `OneHDL/compilerProject` with
`{rootUri, tool}` to get the ordered input, open versions and digests.
Pass its four snapshot fields and the same tool to `OneHDL/projectTool` as
below. The revision is an opaque token. Core checks saved files, manifest
options and live documents again before returning results. Run
`ONE_HDL_TEST_COMPILERS=1 python3 crates/hdl-lsp/tests/compilers_smoke.py`
with both compilers available to exercise CLI and LSP paths.

### Checking live snapshots

The unified server advertises `experimental.OneHDLProjectTool = 1` and uses
the same host allowlist and execution limits as [file checks](#external-tools-development).
For Verilog and SystemVerilog, read `OneHDL/project` first. Copy the four fields from its response and add
the tool ID. For example, a client can send

```js
const { rootUri, revision, inputDigest, snapshotDigest } =
  await client.sendRequest("OneHDL/project", { rootUri: folder.uri.toString() })
const check = await client.sendRequest("OneHDL/projectTool", {
  tool: "slang", rootUri, revision, inputDigest, snapshotDigest
})
```

`inputDigest` covers the ordered configuration and indexed disk hashes.
`snapshotDigest` applies the same calculation to the actual source bytes,
including unsaved headers. The two match for identical content. The server
rejects stale requests and results invalidated by an indexed project change
or edit during execution. Keep file watching active for disk updates.

The normal tool report adds `project` with both digests, configuration,
`defaultLibrary`, `sourceDigests`, `revision` and `openVersions`. The top-level
`inputs` record the ordered SHA-256 hashes of the temporary copies. Recheck
these identities before presenting results. External files read by a
compiler outside the snapshot are not covered. Use trusted projects only.

Set `ONE_HDL_TEST_TOOLS=1` when running
`python3 crates/hdl-lsp/tests/compile_smoke.py` from the repository root for
native checks with all three compilers, including Slang library resolution.

## Editor project diagnostics (development)

The shared server advertises `experimental.OneHDLProjectDiagnostics = 1`.
Every [project check](#project-compilation-development) adds `editorDiagnostics`
to the report. Keys are indexed file URIs. Values are LSP diagnostics tagged
`one-hdl/slang`, `one-hdl/iverilog`, `one-hdl/verilator`, `one-hdl/ghdl` or
`one-hdl/bsc`. GHDL and BSC use columns on ASCII lines without tabs and
fall back to the original line elsewhere. Slang byte
columns are converted to UTF-16. Icarus and Verilator messages use the
non-whitespace portion of the source line because columns may be missing
or refer to preprocessed text. Unmapped paths stay in the native report.

- VS Code requests `OneHDL/project` and `OneHDL/projectTool` using the current
  design inputs. In User Settings, set `OneHDL.core.projectDiagnostics` to
  `["slang", "iverilog"]` to enable the command and checks on save in trusted
  workspaces. Corresponding direct checks in the extension are disabled.
- Clients such as Zed can request native LSP publishing on save. Start the
  server with `ONE_HDL_LSP_TOOLS=slang,iverilog` in the host environment and
  pass `{"projectDiagnostics":["slang","iverilog"]}` in initialization options.
  The server accepts only the intersection with the host allowlist. When
  enabled it advertises save synchronization, checks the owning project and
  combines compiler and syntax diagnostics in `textDocument/publishDiagnostics`.

Both modes default to off. Use only trusted projects. The processes run on
the language server host. Select one provider for each compiler to avoid
duplicate messages from independent language servers. Editing a source file,
closing a buffer, changing configuration or receiving a source watcher event
invalidates the corresponding project results. Checks for other roots and languages remain
independent. The existing explicit file checks keep their original behavior.
Run `ONE_HDL_TEST_TOOLS=1 python3 crates/hdl-lsp/tests/diagnostics_smoke.py`
with Slang available to compare the two delivery modes.

## Tcl and XDC (development)

[hdl-tcl](crates/hdl-tcl) shares Zed's MIT-licensed Tree-sitter Tcl revision
`90e87ed495a04fd0bf18db4be12b7033cd7402f6`. Cargo fetches this Git dependency
on the first build. Use language ID `tcl` or `xdc` with `one-hdl-lsp`. File
discovery recognizes `.tcl` and `.xdc` case-insensitively. Both languages
share a disk index limited to 4,096 files, 2 MiB per file and 16 MiB total.
Set `initializationOptions.indexTcl=false` or `fileLists: []` for open buffers
only. Scripts and constraints stay out of the SV project graph and input digest.

Check `experimental.OneHDLTcl == 1` before sending `OneHDL/tcl` with
`{"uri":"file:///demo/pins.xdc"}`. Unknown documents return null.
Both dialects return schema 1 with `uri`, `language`, `version`, `hasErrors`,
`procedures`, `commands`, `files` and `constraints`. Ranges use zero-based
UTF-16 positions. Check the URI and version before using locations.

- [build.tcl](fixtures/tcl/build.tcl) calls a procedure in
  [helpers.tcl](fixtures/tcl/helpers.tcl). Use definition, references and hover
  on the call. Ambiguous names have no unique definition. Literal `source` and
  `read_xdc` paths are navigation hints relative to the script directory,
  limited to already indexed files within the same root.
- [pins.xdc](fixtures/tcl/pins.xdc) covers `create_clock -period` with optional
  `-name`, and `set_property` with `PACKAGE_PIN`, `IOSTANDARD` or a braced
  `-dict` of those keys. Each matched top-level statement yields a separate
  record with its source and port ranges. Find references on a target such
  as `clk` to see all matching records in the root. A braced bus bit such
  as `{led[0]}` stays intact. Wildcards, multiple targets, variable values and
  arbitrary substitutions produce no guessed constraints.
- The [command catalog](crates/hdl-tcl/data/README.md) supplies command and
  flag names. The Tcl view adds `synth_design`. The XDC view filters command
  names by category. Try `create_clock -p`, `[get_por` or `set_property PAC`.
  Already used flags are excluded. Clients providing their own Vivado
  suggestions should select one provider for overlapping completions.

The server parses text only. It never starts Tcl or Vivado, follows a script
by reading its path, evaluates variables, or expands loops. Commands include
top-level statements and direct procedure-body calls. Inspect `dynamic` and
`unresolved` before interpreting arguments. Syntax diagnostics come from
Tree-sitter. Namespace lookup, runtime call order and hardware binding remain
outside this static subset.

## VHDL (development)

[hdl-vhdl](crates/hdl-vhdl) uses the MIT-licensed `tree-sitter-vhdl` 1.4.0
Rust binding. The editor's highlighting grammar is independent. Send documents
to `one-hdl-lsp` with language ID `vhdl`. It also recognizes `.vhd` and `.vhdl`
case-insensitively. The server provides incremental syntax diagnostics,
document and workspace symbols, hover, definition, references and entity
completion after `entity work.`.

Check `experimental.OneHDLVhdl == 1` and send `OneHDL/vhdl` with
`{"uri":"file:///demo/top.vhdl"}`. Unknown documents return null.
The schema 1 response includes `uri`, `version`, `hasErrors`, `entities`,
`architectures` and `edges`. Positions use zero-based UTF-16 coordinates.
Generics and ports preserve subtype and default expressions. Each architecture
lists its direct entity instances and the simple formal names in named maps.
In [top.vhdl](fixtures/vhdl/top.vhdl), navigate from `COUNTER`, `rtl`,
`width` or `rst_n` to its declaration in [counter.vhd](fixtures/vhdl/counter.vhd).

Each edge includes an entity `definition` (null if unresolved or ambiguous)
and `architectureCandidates`. An explicit architecture selector filters the
candidates. With no selector, all matching architectures are returned.
Basic identifiers ignore case. Backslash-delimited extended identifiers
preserve case. Resolution assumes one local work library per root. It covers
direct entity instantiations, architecture headers and named generic/port
associations. Component binding, external libraries, configuration selection,
local signal references and elaboration require further semantic analysis.

VHDL disk discovery has its own limits of 4,096 files, 2 MiB per file and
16 MiB total. VHDL files do not enter the SV project digest or file lists.
Set `initializationOptions.indexVhdl=false` to index only open VHDL buffers.
An explicit `fileLists: []` disables VHDL disk discovery.

## Chisel in Scala 2 and 3 (development)

[hdl-scala](crates/hdl-scala) uses the MIT-licensed `tree-sitter-scala`
0.26.14 grammar. Send Scala buffers to `one-hdl-lsp` with language ID
`scala`. The unified server indexes Chisel and SpinalHDL declarations and leaves general
Scala diagnostics, type checking and refactoring to Metals. It never starts
Scala CLI, sbt or a generator.

Disk discovery indexes `.scala` separately from the Verilog compilation
input, including when a root uses `files.f`. Each index allows 4,096 files,
2 MiB per file and 16 MiB total. Use `initializationOptions.indexScala=false`
to limit Scala analysis to open buffers. An explicit `fileLists: []` disables
disk discovery by default. Open generated files under ignored
directories such as `target/` explicitly to make them available for mapping.

Check `experimental.OneHDLChisel == 1` and send `OneHDL/chisel` with
`{"uri":"file:///demo/Top.scala"}`. Unknown documents return null.
The result includes schema, URI, version, syntax error flag, package,
components and instance edges. Each component contains members, source
ranges and statements. Constructor defaults, types, widths and connections
are source expressions. An unresolved or ambiguous edge has a null
`definition`. Use the standard document/workspace symbol, definition,
hover, completion, module reference and call hierarchy methods for navigation.
For example, try `counter.io.` in [Top.scala](fixtures/chisel/Top.scala).

The analyzer recognizes common Chisel base classes, direct declarations,
named and anonymous bundles and explicit `Module(new Child(...))` calls.
It cannot infer arbitrary Scala inheritance, factory results, imported aliases,
loop expansion or elaborated port widths. A syntax tree can still be partial
while typing.

### Bidirectional CIRCT locations

Check `experimental.OneHDLSourceMap == 1` independently. Record both UTF-8
SHA-256 digests at generation time and use the current document versions
(0 for disk snapshots). The example below targets the [Scala fixture](fixtures/chisel/Counter.scala)
and [reduced RTL fixture](fixtures/chisel/Counter.sv) in a workspace at
`/demo`. Send it as the parameters of `OneHDL/sourceMap`.

```json
{
  "scala": {
    "uri": "file:///demo/Counter.scala",
    "version": 0,
    "sha256": "0e331b3e1286bfc1ae73b27eb35802e22abd9ec27b5a39ccd704fd4f303907e7"
  },
  "rtl": {
    "uri": "file:///demo/Counter.sv",
    "version": 0,
    "sha256": "9b0f34bb7b60120335943e402aa5b4b7d2707619773467bbff5cae589589f248"
  },
  "uri": "file:///demo/Counter.sv",
  "position": {"line": 9, "character": 6}
}
```

The response includes `schema`, origin `uri`, `scalaVersion`, `rtlVersion`
and an array of LSP `locations`. This example points to Scala lines 15 and
17 (one-based). Set the origin URI to the Scala file and the zero-based
position to line 14, character 6 for the reverse query. Matches are by
origin line. Target Scala points use the one-based coordinates in CIRCT
comments such as `// Counter.scala:15:22, :17:20` converted to LSP positions.
Target RTL ranges cover code before the comment. Paths match only indexed
documents in the same root. Ambiguous paths, stale snapshots and invalid
origins return invalid params. Comments never trigger file reads.

The digests check that both snapshots still match the pair supplied by the
caller. Only the build process can establish which input produced the RTL.
Discard superseded responses. Mapping results are read-only. To replay the
test with fresh output, set `ONE_HDL_CHISEL_RTL` to the generated
`Counter.sv` when running `chisel_smoke.py`.

## SpinalHDL in Scala (development)

Check `experimental.OneHDLSpinalHDL == 1` and send `OneHDL/spinalhdl`
with `{"uri":"file:///demo/Top.scala"}`. Both Scala methods use the same
[hardware model](crates/hdl-scala/src/model.rs) and return schema 1.
Each method filters components and instance edges by dialect. A component
has `dialect` set to `spinalhdl` or `chisel`. An indexed file without matching
declarations returns empty lists. An unknown URI returns null.

Open [Top.scala](fixtures/spinalhdl/Top.scala) alongside
[Counter.scala](fixtures/spinalhdl/Counter.scala). Go to definition on
`first.io.count` to find the output declaration, or complete `first.io.`
to see `enable` and `count`. The call hierarchy groups both instances under
one Counter entry. Cross-file lookup stays within the same workspace root
and dialect.

The analyzer recognizes direct Component, BlackBox and Bundle declarations,
ports, registers, memories, stream directions, clock domains, areas and states.
Widths retain expressions such as `width` from `UInt(width bits)`.
Explicit `new Child(...)` expressions are instance candidates. Only uniquely
resolved modules enter the hierarchy. Factory calls, aliases, generated
instances and implicit clock/reset ports require elaboration.

### Bidirectional SpinalHDL locations

Enable line comments in the [generator](fixtures/spinalhdl/Generate.scala)
and record the UTF-8 SHA-256 digests of each input and the output at build time.

```scala
SpinalConfig(targetDirectory = "rtl").withLineComment.generateVerilog(new Top)
```

Check both `experimental.OneHDLSourceMap == 1` and
`experimental.OneHDLSpinalHDLSourceMap == 1`. Send the same
[`OneHDL/sourceMap` request](#bidirectional-circt-locations) for each
Scala/RTL pair. For example, index the [SpinalHDL fixtures](fixtures/spinalhdl)
as a separate workspace at `/demo`. These parameters use the LF disk snapshots.

```json
{
  "scala": {
    "uri": "file:///demo/Counter.scala",
    "version": 0,
    "sha256": "524c3d1e69c46148eef3259a4afe5d0559117690f715b0ca6aa0268f36a8c75a"
  },
  "rtl": {
    "uri": "file:///demo/Top.v",
    "version": 0,
    "sha256": "7c014784131324b38acb8f6e610a86eebcf0772380b4b2355cfafc14fa334775"
  },
  "uri": "file:///demo/Counter.scala",
  "position": {"line": 12, "character": 4}
}
```

The result selects the assignment on zero-based line 50 of [Top.v](fixtures/spinalhdl/Top.v).
To go back, set the origin `uri` to `file:///demo/Top.v` and `position`
to `{"line":50,"character":8}`. SpinalHDL emits a one-based line number
without a column in `// @ Counter.scala l13`. The reverse range spans
the Scala line with surrounding whitespace removed. Multiple assignments
can map to one line. Unannotated lines return an empty list. Ambiguous
paths across files in one root and stale snapshots return invalid params.

The [RTL check](docs/development-plan.md#m9--spinalhdl-源码与生成-rtl-的双向映射)
tests ports, instances and both mapping directions. CI uses the checked-in
Verilog. Set `ONE_HDL_SPINAL_RTL` to a fresh annotated `Top.v` or `Top.sv` to repeat the
check locally. The server never runs a Scala generator.

## Scala hardware in VS Code and Zed

Use a Core build that advertises `experimental.OneHDLEditorMap == 1`.
The development clients use standard LSP document symbols, definitions,
module references, hover, completion and call hierarchy. **Go to Implementation**
(`textDocument/implementation`) opens generated RTL from a Scala line, or
the source of a generated assignment. **Go to Definition** continues to
resolve declarations. Metals handles Scala type checking and refactoring.

After a successful build, record the exact files in the workspace root.
For the [SpinalHDL example](fixtures/spinalhdl), run the following in a
separate workspace containing its three Scala files.

```sh
scala-cli run . --server=false --jvm system
one-hdl-lsp --source-map rtl/Top.v Counter.scala Top.scala > .onehdl-map.json.tmp &&
  mv .onehdl-map.json.tmp .onehdl-map.json
```

For Chisel, pass the CIRCT output first, for example
`one-hdl-lsp --source-map target/Counter.sv Counter.scala`. The CLI prints
JSON to stdout. Supply all output groups in one invocation to keep multiple
designs in the same manifest. Each group starts with one `.v` or `.sv`
followed by its `.scala` inputs. Always record the inputs used by the build.
Hashing unrelated files cannot establish their provenance.

For sbt subprojects with identically named files, record the complete
inputs for each output separately. If CIRCT splits a design, include
both the module and the top-level output. For example, from the build root:

```sh
one-hdl-lsp --source-map \
  chisel/rtl/Counter.sv chisel/src/main/scala/*.scala \
  chisel/rtl/Top.sv chisel/src/main/scala/*.scala \
  spinalhdl/rtl/Top.v spinalhdl/src/main/scala/Counter.scala \
    spinalhdl/src/main/scala/Top.scala spinalhdl/src/main/scala/Generate.scala \
  > .onehdl-map.json.tmp && mv .onehdl-map.json.tmp .onehdl-map.json
```

The editor resolves `// @ Counter.scala l13` within the verified Scala
inputs of that output. Repeated entries for one output share a single
input set. If two inputs still match, a longer path in the generator
annotation is required. Pair-only `OneHDL/sourceMap` requests lack this
build context and keep checking the entire workspace root.

Both directions require generator location comments. Every file in a
matching group must agree with its SHA-256 on disk and in any open buffer.
Missing, stale or ambiguous results produce no jumps. Paths are relative
to the same root. Absolute paths, parent traversal, symlinks and cross-root
targets are rejected. The manifest and each file are limited to 2 MiB,
with 256 file entries and 16 MiB of input/output text per record.
A jump can read a recorded file under `target/` without adding it to the
Verilog project. No path from an RTL comment is opened.

VS Code reuses the trusted Core process. It sets
`initializationOptions.scalaWithoutFileLists=true` to index Scala even when
`fileLists: []` leaves SV membership under the client's control.
`indexScala: false` still disables Scala disk indexing. Zed users can opt
in by including `one-hdl` alongside `metals` for Scala and keeping
`one-hdl` enabled for Verilog and SystemVerilog.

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

The response carries ordered sources, disk input SHA-256, open versions, declarations, typed edges with candidate locations, cycle detection, transitive affected files, completeness and issues. File origin and editor revisions are excluded from the digest. For live results pair the disk digest with open versions and the [snapshot digest](#checking-live-snapshots). A report describes source structure only. It cannot establish compiler semantics or authorize edits. Include edges point to indexed sources. Missing headers, unresolved vendor primitives, unrecognized options, scan limits, syntax errors and ambiguous candidates produce partial reports.

The server reuses unchanged documents, reverse caller lists and candidate bindings. It rebuilds the serialized view and checks cycles on each explicit report. A changed list, library, macro, compilation target or source order invalidates cached bindings. Run `python3 crates/hdl-lsp/tests/performance.py` with `ONE_HDL_LSP` pointing to the release executable for the 500-file timing and 5,000-file truncation probes.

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
