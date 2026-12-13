# One HDL Core 1.x 开发计划

2026-12-13 · 基线为 1.0.0 预发布版 `6a817f8` · 下文按交付顺序排序，未排定发布日期。

**当前开发版已覆盖 SystemVerilog、BSV、VHDL、Chisel 和 SpinalHDL 的结构分析。** M1–M3 贯通 SV 声明、导航与生成，M4–M7 支持从 Scala 中的 Chisel 模块浏览到生成的 RTL，并按 CIRCT 位置注释反查源码。M8 让 Chisel 与 SpinalHDL 共用硬件模型和导航逻辑。M9 支持 SpinalHDL 源码与带位置注释的 Verilog / SystemVerilog 双向跳转。M10 支持 VHDL 实体、架构和直接实例化导航，同期在 VS Code 与 Zed 接入 Scala 硬件结构与 RTL 映射。M11 新增 Tcl 静态导航和 XDC 约束提取。保留 Rust、Tree-sitter、`one-hdl-lsp` 和独立的 `bsv-lsp` 入口。

## 本轮进度

按要求跳过 P0，M1–M11 已在 Core 工作区实现。下方勾选表示 Core 侧实现和本机测试通过。两个客户端的本地开发基线已包含 M1–M11。VS Code 与 Zed 开发版已接入 Scala 硬件服务，未发布。编辑器内的预览、确认和撤销仍须在各宿主单独验收。

| 里程碑 | 可用入口 | 验收证据 |
| --- | --- | --- |
| M1 | `OneHDL/structure` 可选详情、标准悬停和补全 | [原响应](../fixtures/structure/responses.json) 与[新增详情](../fixtures/structure/details.json) 分开比对。[Rust 用例](../crates/hdl-verilog/tests/declarations.rs) 覆盖 ANSI、非 ANSI、类型参数及数组 |
| M2 | `textDocument/definition`、`textDocument/references` | [stdio 测试](../crates/hdl-lsp/tests/members_smoke.py) 覆盖同名遮蔽、多根歧义、参数共享、未保存改名、关闭恢复、库和清单切换 |
| M3 | [生成请求](../README.md#generation-previews-development) 与连接端口 Code Action | 同名映射和字面量两种模式分别编译父模块及 Testbench，Slang 12.2.0+1130e4d42 共 4 次通过，零错误、零警告。测试在内存中应用和撤销编辑，未执行仿真 |
| M4 | [hdl-scala](../crates/hdl-scala) 与统一 LSP 语言分发 | Scala 2、Scala 3、Unicode、CRLF、增量编辑，普通 Scala 和未知语言无 BSV 误诊 |
| M5 | [OneHDL/chisel](../README.md#chisel-in-scala-2-and-3-development) | [提取测试](../crates/hdl-scala/tests/chisel.rs) 覆盖构造参数、Bundle、IO、寄存器、线网、连接与子模块 |
| M6 | 标准 LSP 符号、层次、定义、引用、补全和悬停 | [跨文件测试](../crates/hdl-lsp/tests/chisel_smoke.py) 覆盖两根同名、同根歧义、重复实例、打开缓冲区和磁盘切换 |
| M7 | [OneHDL/sourceMap](../README.md#bidirectional-circt-locations) | 固定夹具和本机新生成的 Counter.sv 均完成双向查询，验证版本、摘要、根与同名冲突 |
| M8 | [OneHDL/spinalhdl](../README.md#spinalhdl-in-scala-development) 与 [公共模型](../crates/hdl-scala/src/model.rs) | [跨框架测试](../crates/hdl-lsp/tests/spinalhdl_smoke.py) 验证同名隔离、跨文件导航与增量编辑。实测生成的 Top.v 与 Scala 中显式声明的端口、实例一致 |
| M9 | [OneHDL/sourceMap · SpinalHDL](../README.md#bidirectional-spinalhdl-locations) | [固定 Top.v](../fixtures/spinalhdl/Top.v) 和本机新生成的 RTL 均通过四组双向定位。验证多源文件、同名冲突、增量编辑和快照失效 |
| M10 | [OneHDL/vhdl](../README.md#vhdl-development)、标准 LSP 导航与语法诊断 | [解析测试](../crates/hdl-vhdl/tests/design.rs) 与 [stdio 测试](../crates/hdl-lsp/tests/vhdl_smoke.py) 覆盖大小写、同名冲突、多架构、命名映射、缓冲区恢复与 SV 摘要隔离 |
| M10 · 编辑器 | [Scala 硬件导航与映射](../README.md#scala-hardware-in-vs-code-and-zed) | VS Code 安装包宿主测试、Zed 真实文档同步与 [LSP 验证](../crates/hdl-lsp/tests/editor_map_smoke.py) |
| M11 | [OneHDL/tcl](../README.md#tcl-and-xdc-development)、Tcl 与 XDC 语言服务 | [Rust 测试](../crates/hdl-tcl/tests/scripts.rs) 和 [stdio 回放](../crates/hdl-lsp/tests/tcl_smoke.py) 覆盖命令与选项去重、过程跳转、端口约束、动态输入、根隔离和索引恢复 |

局部查找覆盖模块和块内的直接信号引用，成员引用限于显式命名连接。复杂层次、任务和函数内部的语义尚未覆盖。Testbench 预留时钟、复位和激励，接口和必填参数可能需要手工补齐。声明头带预处理标记时，生成请求保守拒绝。支持 `documentChanges` 的客户端可按文档版本应用编辑，旧客户端需自行复核。

## LSP 包名与兼容性

- [x] 内部分析和服务包统一采用 `hdl-*` 命名。[hdl-lsp](../crates/hdl-lsp/Cargo.toml) 的 Rust 库名为 `hdl_lsp`。Cargo 工作区、锁文件、两个入口、CI 和打包脚本均使用新包名或路径。
- [x] 对外保留默认命令 `one-hdl-lsp` 和独立命令 `bsv-lsp`。服务标识、诊断来源、`OneHDL/*` 方法名及分发文件名不变。用 `cargo run --locked -p hdl-lsp -- --capabilities` 检查默认入口。
- [x] 2026-12-13 在 macOS arm64 上通过格式检查、Clippy、工作区 Rust 测试、8 组 stdio 测试和归档摘要检查。打包后版本仍为 1.0.0，迁移前记录的六项实验能力均保留原名称和版本。
- [x] Zed 和 VS Code 的开发脚本按 Core 目录布局选择测试路径。Zed 固定版通过 `cargo xtask check`，新布局通过清单检查和 `xtask bench`。VS Code 工程一致性脚本在两种布局下均通过。
- [ ] 下次升级客户端 Core 子模块时复测真实编辑器，待两个客户端都使用新目录后删除旧路径回退。本轮未改动子模块固定版本。

## 起点与分工

[VS Code](https://github.com/Chaleyu/vscode-one-hdl/tree/4a7eaaf59dce9c1c126cd06e699928593147e263) 和 [Zed](https://github.com/Chaleyu/zed-one-hdl/tree/a7fa8a5d81d5991eb0c6c6f42ad1134d025b1feb) 在 1.0.0 基线的 `core` 子模块均指向 `6a817f8`。参考架构中的公共核心、SV 接入和统一服务已经落地。

| 位置 | 当前可复用能力 | 下一步 |
| --- | --- | --- |
| [hdl-core](../crates/hdl-core/src/lib.rs) | 文档快照、增量解析、UTF-16 坐标、语法诊断、按根和库查找候选 | 随修改拆分坐标、文档和工作区模块，保持现有导出。先测量全树遍历成本 |
| [hdl-verilog](../crates/hdl-verilog/src/lib.rs) | 模块、接口、参数名、端口名、实例、包及依赖，按同名信号生成实例 | 保存声明详情与来源范围，区分声明、连接和局部符号 |
| [hdl-lsp](../crates/hdl-lsp/src/lib.rs) 与 [sv.rs](../crates/hdl-lsp/src/sv.rs) | 符号、模块定义和引用、调用层次、悬停、补全、连接空端口列表 | 将结构响应与分析模型解耦，补齐端口和参数级导航 |
| [project.rs](../crates/hdl-lsp/src/project.rs) 与 [graph.rs](../crates/hdl-lsp/src/graph.rs) | 文件清单、打开缓冲区、依赖图、摘要、候选、测试影响路径、CLI 报告 | 复用根和版本校验，验证缓存失效及大工程退化行为 |
| [tree-sitter-bsv](../grammars/tree-sitter-bsv) 与 [hdl-bsv](../crates/hdl-bsv) | 独立语法、文档符号、打开文件中的名称查找 | 补作用域与歧义用例，双入口回归 |
| [hdl-tcl](../crates/hdl-tcl/src/lib.rs) | Tcl 过程和命令、[XDC 约束](../crates/hdl-tcl/src/xdc.rs)、[上下文补全](../crates/hdl-tcl/src/completion.rs) 与来源定位 | 在宿主中协调现有 Vivado 补全，核对顶层端口来源 |
| [hdl-vhdl](../crates/hdl-vhdl/src/lib.rs) | VHDL 增量解析、接口声明、直接实体实例、[跨文件导航](../crates/hdl-vhdl/src/navigation.rs) | 补充多库配置、组件绑定和编译器证据 |
| [hdl-scala](../crates/hdl-scala/src/lib.rs) | Scala 增量语法树、Chisel 与 SpinalHDL 公共模型、层次索引、CIRCT 与 SpinalHDL 位置解析 | 保留硬件声明原文，逐步扩充真实设计样例 |
| 两个编辑器仓库 | 语言配置、高亮、项目设置、工具管理、编辑预览与撤销 | 同一组夹具验收，分别验证宿主能力 |

Core 负责从源码中提取结构和生成候选文本。Slang 负责宏展开、类型、位宽和设计展开等编译语义，Verible 负责格式化和规则检查，BSC 负责 BSV 编译。Icarus Verilog 与 Verilator 仍由宿主按项目选择。仅当两端需要同一段可独立测试的适配逻辑时，再考虑提取 `hdl-tools`。

## 优先级与发布条件

| 优先级 | 范围 | 完成条件 |
| --- | --- | --- |
| P0 正式发布验收 | 按[已有发布约定](https://github.com/Chaleyu/vscode-one-hdl/blob/4a7eaaf59dce9c1c126cd06e699928593147e263/docs/release-1.0.0.md)分别验证真实 Remote SSH 和 WSL | 两种宿主均记录架构、包摘要、远端路径、启动、跨文件导航、退出清理及回滚结果。契约测试不能替代宿主记录 |
| P1 核心开发 | M1–M11 已在本地验证，下一项是双端宿主复测和子模块升级 | 每一批独立通过下文的回归检查。P0 限制转正式版，开发可继续 |
| P2 扩展 | 性能优化、多语言与验证工具 | 性能采样从 M1 开始。各项按后文的触发条件单独立项 |

保留 1.0.0 的标签与附件。候选版由两个客户端固定同一条经过验证的 Core 提交，Zed 同步核对 BSV grammar 修订。回滚时恢复配套客户端和服务端。

## M1 · 端口与参数声明

在 1.0.0 上打开以下文件，`OneHDL/structure` 实测返回 `parameters: ["WIDTH"]` 和 `ports: ["clk", "rst_n", "count"]`。当前悬停示例使用 `.WIDTH(WIDTH)`。用户还无法从该响应得知默认值是 `8`，也看不到 `count` 的声明维度。

```systemverilog
module counter #(
    parameter WIDTH = 8
)(
    input  logic             clk,
    input  logic             rst_n,
    output logic [WIDTH-1:0] count
);
endmodule
```

按以下顺序提交，每一批都保留可用的旧路径。

- [x] **M1.1 固定兼容样例。** 在 [结构夹具](../fixtures/structure) 增加上述声明、一个实例和非 ANSI 等价声明。先记录 1.0.0 的响应，覆盖同一行多端口、转义标识符、Unicode、CRLF 和输入到一半的声明。
- [x] **M1.2 提取详情。** 在 `hdl-verilog` 内为端口和参数增加有类型的记录。保留名称、名称范围、声明范围及原文片段。端口区分方向、类型、打包与非打包维度，参数区分值参数、类型参数和默认表达式。按头部顺序合并非 ANSI 声明，排除 `localparam`、函数形参和 generate 局部声明。无法确定的字段留空。
- [x] **M1.3 扩展只读协议。** 在 LSP 层显式构建响应。建议在模块和接口上增加可选的 `portDetails`、`parameterDetails`，保留 `ports`、`parameters` 字符串数组的类型、顺序和含义。详情按原数组顺序逐项对应，无法对应时省略该详情数组。缺失表示未提供，空数组表示已知为空。
- [x] **M1.4 接入悬停与补全。** 提取命名端口连接的名称范围。在已解析到唯一模块的端口名上显示声明，补全排除已连接端口。旧服务缺少详情时沿用名称列表。保留原有模块悬停中的实例示例。

**验收**　`count` 显示 `output logic [WIDTH-1:0]`，`WIDTH` 的默认表达式为 `8`。把默认值改成 `16` 后，增量结果与全量重解析一致，维度仍保留原文。先比较去掉新增字段后的旧响应，再完整比较新版夹具，避免更新快照时掩盖兼容性变化。

## M2 · 从实例跳到声明，再找回引用

依赖 M1 的名称范围。在另一个文件中用 `counter #(.WIDTH(16)) u_counter(.clk(clk), .count(q));` 验收。

- [x] 在 `hdl-verilog` 复用端口连接范围，补充命名参数覆盖的名称范围，区分 `.clk` 与括号内的 `clk`。只在实例目标唯一时关联声明，沿用现有根、工程成员、同文件和库筛选规则。
- [x] 在 `sv.rs` 接通定义和引用。`.count` 跳到端口，`.WIDTH` 跳到参数，`q` 不跳到端口。从声明反查时只包含绑定到该声明的命名引用，遵守 `includeDeclaration`。
- [x] 再扩展模块内信号与具名块的作用域，覆盖同名遮蔽。对位置连接、`.*`、宏和条件生成中无法证明的关联，返回未知或候选。层次树保留 `generated` 标记。

**验收**　两个工作区根目录含同名模块时，跳转和引用互不干扰。同根多候选无法消歧时不跳转。未保存的端口改名、撤销、关闭、切换文件清单和库后，旧引用均按当前快照重新解析。原模块引用和调用层次测试继续通过。

## M3 · 实例与 Testbench 生成

依赖 M1 的声明详情和 M2 的连接识别。生成逻辑放在 `hdl-verilog`，LSP 返回候选文本或编辑范围，宿主负责预览、确认、版本复核和撤销。

- [x] **实例模板。** 保留默认的同名映射 `.WIDTH(WIDTH)`。新增显式选项，可将简单字面量写为 `.WIDTH(8)`。遇到依赖声明环境的表达式，省略相应覆盖以沿用模块默认值，并解释原因。没有默认值的必填参数提示用户补齐。
- [x] **连接端口。** 继续支持空列表。对已有命名连接先展示缺失项，保护注释、参数覆盖和已有表达式。遇到歧义、通配连接、位置混用或目标区域语法错误时不提供自动改写。
- [x] **Testbench 骨架。** 按声明生成参数、信号和 DUT 实例。缺少类型或接口信息时列出待补项。时钟周期、复位极性与激励由用户提供。生成过程不写文件、不运行仿真。

**验收**　`counter` 的两种实例模板分别放入声明齐全的父模块，重解析后连接名称与顺序正确。用 Slang 编译完整示例，单独记录工具版本和结果。重复补全不产生重复连接。预览后修改文档应使旧编辑失效，确认后的编辑可撤销。Zed 未验证的跨文件写入继续保持只读。

## M4 · 接入 Scala 2 和 Scala 3

- [x] 新增 `hdl-scala`，锁定官方 `tree-sitter-scala 0.26.14`，与 Core 的 Tree-sitter 0.25.10 配合使用。复用 `Document<Scala>` 快照、UTF-16 坐标和增量编辑。
- [x] `one-hdl-lsp` 显式分发 Scala、Verilog/SV、BSV，忽略未知语言。保留 `bsv-lsp` 独立入口。Scala 常规诊断、类型检查和重构继续由 Metals 提供。

## M5 · 从 Scala 语法树提取 Chisel 硬件

- [x] [声明提取](../crates/hdl-scala/src/chisel.rs) 识别常见 Chisel 模块和 Bundle 基类，提取构造参数、具名与匿名 Bundle、直接 IO、寄存器、线网、实例、`when` 条件及连接表达式。
- [x] 返回名称、选择范围、声明范围、方向、类型与宽度原文。例如 `io.count` 是 `Output(UInt(width.W))`，宽度表达式保留为 `width`。不依据默认值推断实际展开位宽。
- [x] 独立协商 `OneHDLChisel = 1`，按 URI 查询版本化结构及实例目标。SV 的 `OneHDL/structure`、`OneHDL/project` 保持 schema 1，Scala 文件不计入 SV 编译输入和摘要。

## M6 · 浏览 Chisel 模块层次

- [x] [导航库](../crates/hdl-scala/src/navigation.rs) 支持文档和工作区符号、模块调用层次、模块引用、定义、悬停、构造器及成员补全。按根、限定名、常见 import 和包筛选目标，无法唯一解析时保留空目标。
- [x] 单独限制 Scala 磁盘索引为每文件 2 MiB、总计 16 MiB 和 4,096 个文件。支持文件监视、未保存修改和关闭恢复。`indexScala: false` 可关闭 Scala 磁盘扫描，`fileLists: []` 仅处理打开的文档。
- [x] [Top.scala](../fixtures/chisel/Top.scala) 中两个实例指向同一个 [Counter.scala](../fixtures/chisel/Counter.scala)，层次边保留两处调用范围。输入 `counter.io.` 能补全 `enable` 和 `count`，从 `count` 跳到 IO 字段。

**边界**　按源码识别常见直接声明。复杂继承、别名、工厂、循环展开和完整 Scala 作用域仍需编译器或 Metals 证据。Scala 3 样例用于解析和导航测试，未编译为独立工程。

## M7 · Scala 与生成的 RTL 双向映射

- [x] [位置解析](../crates/hdl-scala/src/mapping.rs) 支持 `// Counter.scala:15:22, :17:20` 一类 CIRCT 单行注释。只读取 SV 语法树识别的注释。按源行查询，返回去重后的全部候选，允许一对多和多对一。
- [x] [只读查询](../crates/hdl-lsp/src/source_map.rs) 独立协商 `OneHDLSourceMap = 1`。调用方提交生成时记录的两份 SHA-256、当前文档版本和起点。拒绝版本或内容过期、跨根和同名路径歧义。注释路径只与已索引 URI 比对。
- [x] 本地用 Scala CLI、Scala 2.13.18、Chisel 7.17.0 与 CIRCT firtool 1.162.0 重新生成 Counter.sv，通过 Verilator 5.054 lint。Scala 第 15 行对应 RTL 第 53、56、58、71、78 行，RTL 第 58 行反查到 Scala 第 15 和 17 行。以上行号从 1 起算。

**复测**　[固定 RTL 夹具](../fixtures/chisel/Counter.sv) 仅保留代表性位置，CI 无需 JVM。使用已有 Scala CLI 和 Chisel 编译环境时，可把源码复制到临时目录生成 RTL，再用下列命令验证。摘要可校验快照一致性，生成来源仍由构建过程记录。

```sh
mkdir -p target/chisel-live
cp fixtures/chisel/Counter.scala target/chisel-live/
(cd target/chisel-live && scala-cli run Counter.scala --server=false -- --target-dir rtl)
verilator --lint-only target/chisel-live/rtl/Counter.sv
ONE_HDL_CHISEL_RTL=target/chisel-live/rtl/Counter.sv python3 crates/hdl-lsp/tests/chisel_smoke.py
```

## M8 · Chisel 与 SpinalHDL 共用硬件模型

- [x] [公共模型](../crates/hdl-scala/src/model.rs) 用 `Dialect` 区分框架，`Component`、`Member` 和 `Statement` 保存声明、类型、位宽表达式、连接及 UTF-16 位置。两种框架共用 Scala 语法树、工作区索引和导航。
- [x] [SpinalHDL 提取器](../crates/hdl-scala/src/spinalhdl.rs) 识别 Component、BlackBox、命名与匿名 Bundle、方向、寄存器、存储器、Stream / Flow、时钟域、Area 和状态声明。[Rust 测试](../crates/hdl-scala/tests/spinalhdl.rs) 覆盖 Scala 2 和 3、同文件局部导入、歧义、位宽与增量修改。
- [x] 协商 `experimental.OneHDLSpinalHDL = 1` 后可按 URI 调用只读的 `OneHDL/spinalhdl`。保留 `OneHDL/chisel`，两者均使用 schema 1，按框架过滤组件与实例边。定义、悬停、补全、模块引用和调用层次按框架与工作区根隔离。同优先级有多个候选时不跳转。
- [x] 本机通过 24 项 Rust 测试、8 组 stdio 测试、格式检查和 Clippy。用 Scala 2.13.18、SpinalHDL 1.15.1 生成 [Top](../fixtures/spinalhdl/Top.scala) 的 Verilog，通过 Verilator 5.054 lint。用 `OneHDL/structure` 核对 Top 和 Counter 的 4 个显式 IO 端口名称及方向，以及 `first`、`second` 两个实例的名称和目标模块。

**边界**　`new Child(...)` 先作为候选，只有唯一解析到模块时才进入调用层次。源码分析不执行 Scala，不展开工厂和循环，不推导隐式时钟或复位。

## M9 · SpinalHDL 源码与生成 RTL 的双向映射

- [x] 在[生成入口](../fixtures/spinalhdl/Generate.scala)启用 `withLineComment`。从 Verilog / SystemVerilog 语法树的行尾注释提取 `// @ Counter.scala l13`，与 [CIRCT 位置解析](../crates/hdl-scala/src/mapping.rs)共用零基坐标模型。SpinalHDL 只记录行号，反查选中该行去掉首尾空白后的文本，正向返回注释前的 RTL 代码范围。
- [x] [只读映射服务](../crates/hdl-lsp/src/source_map.rs)复用 `OneHDL/sourceMap` schema 1。客户端同时检查 `experimental.OneHDLSourceMap` 和 `experimental.OneHDLSpinalHDLSourceMap` 均为 1，按每对 Scala 和 RTL 文档提交生成时记录的 SHA-256、当前版本和查询起点。按行去重并排序，保留一对多结果。
- [x] [协议回归](../crates/hdl-lsp/tests/spinalhdl_smoke.py)覆盖同一 RTL 中的两份 Scala 源码、同根重名、跨根请求、摘要和版本失效、注释增量修改、CRLF 与 UTF-16 范围。忽略字符串、块注释、独立注释、越界行、空白行和含 `..` 的路径。仅匹配已索引文档。
- [x] 本机通过 26 项 Rust 测试、8 组 stdio 测试、格式检查与 Clippy。Scala 2.13.18 和 SpinalHDL 1.15.1 重新生成的 [Top.v](../fixtures/spinalhdl/Top.v) 与固定夹具逐字节一致。另用 `generateSystemVerilog` 生成 Top.sv。两种输出均通过 Verilator 5.054 lint 和双向查询。已用磁盘快照复测 [README 双向请求](../README.md#bidirectional-spinalhdl-locations)。

| Scala 源文件 | Scala 行号 | Top.v 行号 | 双向核对的赋值目标 |
| --- | ---: | ---: | --- |
| Top.scala | 13 | 29 | `second_io_enable` |
| Top.scala | 14 | 30 | `io_total` |
| Counter.scala | 13 | 51 | `count` |
| Counter.scala | 15 | 45 | `io_count` |

**边界**　表中行号从 1 开始，LSP 坐标从 0 开始。生成器未标注的语句、已被优化掉的赋值以及不属于所选源码的库位置返回空列表。同一行有多条语句时无法进一步区分。摘要可检查快照是否失效，构建过程仍需记录输入和输出之间的对应关系。

**复测**　CI 默认使用 Scala 源码和带位置注释的 Verilog 夹具，无需 JVM。安装 Scala CLI、JDK 和 Verilator 后，在已构建的 Core 工作区执行以下命令可同时复测 M8 结构与 M9 映射。

```sh
mkdir -p target/spinalhdl-live
cp fixtures/spinalhdl/*.scala target/spinalhdl-live/
(cd target/spinalhdl-live && scala-cli run . --server=false --jvm system)
verilator --lint-only --top-module Top target/spinalhdl-live/rtl/Top.v
ONE_HDL_SPINAL_RTL=target/spinalhdl-live/rtl/Top.v python3 crates/hdl-lsp/tests/spinalhdl_smoke.py
```

## M10 · VHDL 结构与跨文件导航

- [x] 新增 `hdl-vhdl`，使用提供 Rust 绑定的 MIT 许可 `tree-sitter-vhdl 1.4.0`。复用 Core 增量文档、语法诊断和 UTF-16 坐标。Zed 保留现有高亮语法。
- [x] `one-hdl-lsp` 识别 `vhdl` 语言 ID 和大小写不敏感的 `.vhd`、`.vhdl`。提取实体、架构、值泛型、端口、直接实体实例和命名映射。合写的端口逐个记录选择范围，保留子类型、约束和默认表达式。
- [x] 协商 `OneHDLVhdl = 1`，用 `OneHDL/vhdl` 按 URI 读取带版本的结构。标准 LSP 提供大纲、工作区符号、定义、引用、悬停及 `entity work.` 补全。
- [x] 每个工作区根单独解析本地 work 库。基本标识符忽略大小写，扩展标识符保留大小写。同名实体歧义时定义为空。指定架构时按名称筛选，省略时返回所有候选。命名映射仅解析形式参数一侧。
- [x] 磁盘索引独立限制为每文件 2 MiB、总计 16 MiB、最多 4,096 个文件。支持文件变更、打开缓冲区优先及关闭恢复。`indexVhdl: false` 仅索引打开的 VHDL 文档。`fileLists: []` 关闭全部磁盘发现。SV 工程输入与摘要保持独立。

**验收样例**　在 [top.vhdl](../fixtures/vhdl/top.vhdl) 的 `entity work.COUNTER(rtl)` 上分别跳转到 [counter.vhd](../fixtures/vhdl/counter.vhd) 中的实体和架构。泛型 `width` 与端口 `rst_n` 可分别跳到各自声明。测试同时覆盖另一个根中的同名实体、同根重复声明、两个架构及 UTF-16 增量编辑。

**本机复测**　2026-12-13 在 macOS arm64 上通过格式检查、Clippy、32 项 Rust 测试（含 6 项 VHDL 用例）、9 组 stdio 测试、归档 SHA-256 和许可清单检查。VS Code 工程一致性脚本通过。使用打包后的服务读取 Zed 的 `test.vhdl` 及 VS Code 的 `sample.vhd`、`features.vhd`、`invalid.vhd`。普通实例和 generate 内的实例均可匹配 `architecture rtl of work.Child`，缺少分号的样例返回语法错误。

**当前边界**　解析范围限于静态声明和显式引用。组件默认绑定、配置、多库依赖、局部信号引用、类型检查及设计展开待后续验证。本机未找到 GHDL，未编译 VHDL 示例。本轮未验证 Linux、Windows 或实际编辑器宿主，两个扩展仍使用各自固定的 Core 版本。

## M10 · 编辑器接入 Chisel 与 SpinalHDL

沿用既有 M10 的 VHDL 记录，本节单独跟踪 Scala 硬件的客户端交付。

- [x] [Core](../crates/hdl-lsp/src/editor_map.rs) 通过 `OneHDLEditorMap = 1` 与标准 `textDocument/implementation` 提供双向映射。保留 M7 和 M9 的 `OneHDL/sourceMap` 接口及原有定义跳转。生成后用 `one-hdl-lsp --source-map` 记录分组、相对路径和 SHA-256，见[构建记录示例](../README.md#scala-hardware-in-vs-code-and-zed)。
- [x] 两端共用文档符号、定义、模块引用、补全、悬停和调用层次。VS Code 复用已校验的 Core 进程，另提供结构筛选和 RTL 跳转命令。独立扫描 Scala 时保留客户端对 SV 文件清单的控制。修正 macOS 根目录别名导致的跨文件定义丢失。
- [x] Zed 将 Scala 注册到现有的 `one-hdl` 服务。考虑旧 Core 会将未知语言交给 BSV，Scala 需要在项目设置中显式加入 `one-hdl`。保留 Scala 扩展的语法、文件关联和 Metals。Verilog 与 SystemVerilog 的默认服务保持原样。
- [x] [协议测试](../crates/hdl-lsp/tests/editor_map_smoke.py) 覆盖两种客户端索引方式、多根同名、多个生成文件、压缩位置、重复结果、目标目录、过期缓冲区、磁盘改动和越界路径。未记录、过期或有歧义时不跳转。映射查询不把生成文件加入编译清单。
- [x] 按 RTL 输出合并构建记录，在该输出通过 SHA-256 校验的输入中解析位置注释。同一根下不同子项目可以各自拥有 `Counter.scala` 和 `Top.scala`。同一输出仍有多个候选时拒绝跳转，路径足够明确时才放行。仅提交文件对的 `OneHDL/sourceMap` 继续检查整个根目录。

**本机验收**　2026-12-13 在 macOS arm64 上通过格式检查、Clippy、40 项 Rust 测试和 11 组 stdio 测试。隔离安装开发 VSIX 后，使用两个同名 Counter 工程验证两种框架的大纲、定义、引用、调用层次、补全、悬停、双向跳转和未保存编辑失效。Zed 1.32.0 通过 WASM 构建和扩展清单检查，隔离宿主实测 Scala 与 Verilog 的打开事件，回放其初始化与打开消息后验证 SpinalHDL 双向查询。

**多子项目真实生成**　同一 sbt 根下运行 `sbt compile 'chisel/runMain Generate' 'spinalhdl/runMain demo.Generate'`。Chisel 7.17.0 与 firtool 1.162.0 分别输出 `Counter.sv` 和 `Top.sv`，SpinalHDL 1.15.1 通过 `withLineComment` 输出 `Top.v`。三个文件分别记录输入，保留生成器原始注释。两套设计都通过 Verilator 5.054 的 `--lint-only --top-module Top`。按源码和 RTL 的注释行检查两种客户端索引配置，每种 45 次查询。基线 `8fb55d6` 各漏掉 8 次 SpinalHDL 查询，修复后均为 45/45，包含外部 `Data.scala` 无结果检查。

| 子项目 | VS Code 安装包与 Zed 桌面验证结果（行号从 1 开始） |
| --- | --- |
| Chisel | VS Code 从 `Counter.scala:15` 查到 `Counter.sv` 第 52、55、57、70、77 行。两端从第 57 行查到源码第 15、17 行。Zed 从第 17 行出发并返回第 17 行，另验证 `Top.scala:6 ↔ Top.sv:5`。VS Code 验证 `Top.scala:4 ↔ Top.sv:8,12`。 |
| SpinalHDL | 两端均验证 `Counter.scala:13 ↔ Top.v:51`、`Top.scala:14 ↔ Top.v:30`，无需改写文件名注释。 |

**使用边界**　以上行号来自本次生成。重新生成后须同步重建记录。构建方负责列全每个输出的输入，摘要只能验证已登记文件。旧版固定夹具的行号与上述输出不同。

**后续验收**　远端可获取后验证干净检出和发布包。Linux、Windows、SSH 与 WSL 待测。

## M11 · Tcl 与 XDC 静态分析

- [x] 建立 `hdl-tcl`，与 Zed 复用 MIT 许可的 `tree-sitter-tcl` 提交 `90e87ed495a04fd0bf18db4be12b7033cd7402f6`。语言 ID 支持 `tcl`、`xdc`，扩展名忽略大小写。复用增量解析、语法诊断、UTF-16 坐标和文档版本。
- [x] 协商 `OneHDLTcl = 1`，用 `OneHDL/tcl` 查询过程、命令、参数、文件位置与约束。标准 LSP 提供符号、悬停、补全、过程定义和引用。直接调用只关联同一根内唯一的过程声明。
- [x] 按 [命令表来源](../crates/hdl-tcl/data/README.md) 提取 VS Code 仓库 Vivado 2024.2 目录中的 730 个命令及选项，其中 105 个属于 XDC。补充 Zed 已高亮的 `synth_design` 和常用属性名。支持方括号内的命令、反斜杠续行及分号分隔的语句，过滤重复补全和已用选项。
- [x] 提取顶层 `set_property` 的 `PACKAGE_PIN`、`IOSTANDARD`、两者的 `-dict` 写法及 `create_clock` 的周期与可选名称。仅接受单个字面量 `get_ports` 目标。保留总线位、重复约束和各自的源范围，可按端口查找引用。
- [x] 两种文件共用独立磁盘索引，限制为单文件 2 MiB、总计 16 MiB 和 4,096 个文件。打开缓冲区优先，关闭恢复磁盘版本。`indexTcl: false` 或 `fileLists: []` 限制为打开文档。Tcl 和 XDC 文件不进入 SV 输入摘要。

**验收样例**　从 [build.tcl](../fixtures/tcl/build.tcl) 的 `add_design` 跳到 [helpers.tcl](../fixtures/tcl/helpers.tcl) 的声明。对 [pins.xdc](../fixtures/tcl/pins.xdc) 的 `clk` 查找引用可见时钟、引脚和 IO 标准三条来源。输入 `create_clock -p` 得到 `-period`，修改为动态周期后不生成静态时钟记录。

**本机复测**　2026-12-13 在 macOS arm64 上通过格式检查、Clippy、40 项 Rust 测试（含 8 项 Tcl/XDC 用例）、11 组 stdio 测试和 VS Code 工程一致性检查。打包后核对归档 SHA-256、Tcl 语法及命令表许可。用打包服务解析 Zed 的 `test.tcl`、`test.xdc` 和 VS Code 的 4 份 pincheck 脚本，均未报告语法错误。为 `catch {…} message options` 增加回归，缺少右括号仍报错。未运行 Vivado，也未验证真实编辑器、Linux 或 Windows。

**边界**　分析过程不执行脚本，不展开变量、循环或任意命令替换。字面量 `source` 和 `read_xdc` 路径按脚本所在目录与同根已索引文件匹配，结果仅供导航。运行目录、命名空间、跨设计端口绑定和约束有效性仍需工程或工具证据。

## 后续工作与启动条件

| 工作 | 启动条件与实施顺序 | 验收 |
| --- | --- | --- |
| 客户端验收 | 验证 Metals 共存、Zed 多位置选择，并在共享 Core 提交可用后固定两端版本 | 真实宿主可选择多个映射位置，旧结果失效，普通 Scala 文件无重复诊断 |
| 增量分析 | 先分别测量行索引、解析、全树提取、工程报告序列化。若提取占主要耗时，按编辑区间与语法树变化范围重算受影响声明，处理未变节点的位置偏移。边界不确定时全量回退 | 同长度改名、文件头插行、跨模块删除、错误恢复后，符号、范围、诊断和依赖边与全量结果一致。相同环境复测确认收益 |
| BSV | 已提取 `hdl-bsv`，双入口共享声明、补全、悬停和定义查询。后续补包、模块、规则和方法内同名用例，再引入词法作用域 | 统一与独立入口对同一文件给出一致的符号、诊断和定义。歧义时不选首项 |
| VHDL 后续 | 接入编辑器并评估 GHDL 编译验证、多库和组件声明 | 多库同名实体、配置和组件实例均有独立证据，无法确认绑定时保留未解析状态 |
| Tcl / XDC 后续 | 验证两端补全来源选择，结合明确的顶层与库信息关联 HDL 端口 | 宿主无重复建议，多个顶层、总线位和动态目标不误跳转 |
| 编译证据与重命名 | 先复用 VS Code 已有的 Slang 校验。跨端共享前对齐有序输入、宏、库、磁盘摘要和打开文档对应的实际编译内容 | 编译失败、输入过期、候选不唯一或证据缺失时拒绝跨文件改写。静态图和 `referenceCandidates` 只读 |
| Rust 验证入口 | 当本地与 CI 的验证步骤出现重复维护时，用 `xtask` 先编排现有 Python 脚本，再逐项迁移，保留独立进程的协议测试 | 三平台退出码、失败信息、清单、许可证和 SHA-256 验证等价后再移除旧入口 |

## 每批变更的回归检查

1. 按 [README](../README.md#build-and-verify) 构建并运行 Rust 测试和 CI 中的全部 stdio 测试，另跑 `cargo fmt --all --check`。包含协议变更时，对照 [v1 响应](../fixtures/structure/responses.json) 和 [graph_smoke.py](../crates/hdl-lsp/tests/graph_smoke.py) 校验全量与增量结果。
2. `OneHDL/structure` 与 `OneHDL/project` 分别协商 schema 1。1.x 仅增加可忽略字段，破坏性变化另开 schema 和主版本。位置从零起算，列使用 UTF-16。核对 URI、文档版本、根及工程修订，丢弃过期响应。
3. 改动工程发现或图缓存时，对比 CLI 与 LSP 的同一份已保存输入。验证清单顺序、宏、库和目标变化会使相关缓存失效。图不完整时保留原因和扩大测试范围的提示，空匹配不能证明无需测试。
4. 改动客户端可见行为时，覆盖旧客户端读新响应、新客户端连旧服务及缺少实验能力三种情况。复跑 VS Code 仓库的 [工程一致性检查](https://github.com/Chaleyu/vscode-one-hdl/blob/4a7eaaf59dce9c1c126cd06e699928593147e263/scripts/check-core-parity.py)，另记实际 VS Code 与 Zed 宿主结果。按 [CI](../.github/workflows/check.yml) 核对 macOS、Linux、Windows 产物。

### 1.0.0 本机基线

2026-12-13 在 macOS arm64、Rust 1.100.1、Python 3.15.3 上验证 `6a817f8`。格式检查、8 项 Rust 测试、5 组冒烟测试通过，包含 100 次增量与冷启动工程图对比。首次 release 构建时 `rust-objcopy` 找不到 `libLLVM.dylib`。仅为复测进程将 `$(rustc --print sysroot)/lib` 加入 `DYLD_FALLBACK_LIBRARY_PATH`，在临时目录全新构建通过。以下数据由 [performance.py](../crates/hdl-lsp/tests/performance.py) 测得。

| 场景 | 观测结果 |
| --- | --- |
| 500 文件，10 轮 | 冷启动到取得工作区符号的中位数 83.09 ms，最大值 95.92 ms，末轮工程报告 10.39 ms |
| 500 文件，末轮各 100 次有效采样 | 定义 P95 0.043 ms，引用 P95 0.039 ms，增量编辑到结构响应 P95 0.344 ms |
| 5,000 文件，1 轮 | 索引 4,096，跳过 904，报告标明不完整。此样例用于验证截断行为 |

复测时使用相同机器与构建配置，记录各轮数据和响应大小。合成样例用于比较改动前后表现，真实项目和远端耗时另测。

```sh
cargo build --locked --release --bins
ONE_HDL_LSP="$PWD/target/release/one-hdl-lsp" python3 crates/hdl-lsp/tests/performance.py --rounds 10
```


### M1–M3 本机复测

同机执行格式检查、Clippy（警告视为错误）、12 项 Rust 测试和 6 组 stdio 测试，全部通过。使用本轮 release 服务核对 VS Code XPR 输入与文件清单的一致性，重复定义及工程大小限制用例通过。macOS arm64 本地归档和摘要检查通过。未测试 Linux、Windows、真实编辑器、SSH 或 WSL。

| 500 文件，每次 10 轮 | 冷启动中位数 / 最大值 | 末轮报告 | 末轮定义 / 引用 / 增量结构 P95 |
| --- | --- | --- | --- |
| 第一次 | 89.36 / 653.83 ms | 12.32 ms | 0.048 / 0.057 / 0.556 ms |
| 第二次 | 85.00 / 94.35 ms | 10.81 ms | 0.038 / 0.038 / 0.342 ms |

两次 5,000 文件探针均索引 4,096 个文件，跳过 904 个并标记不完整。第一次冷启动最大值在第二次未复现，原因未确定。

### M4–M7 本机复测

2026-12-13 在同一台 macOS arm64 主机上通过格式检查、Clippy（警告视为错误）、19 项 Rust 测试和 7 组 stdio 测试。VS Code 的工程一致性脚本通过，macOS arm64 归档的 SHA-256 和 Scala grammar 许可清单已核对。用打包后的服务复测 README 的映射示例和新生成的 RTL。未验证真实编辑器、Linux、Windows、SSH 或 WSL。

使用相同的 500 个合成 SV 文件交替运行两个版本。每版 4 组，每组 2 轮。下表取各组冷启动中位数、末轮工程报告耗时和末轮查询 P95 的组间中位数，单位为 ms。

| 版本 | 冷启动 | 工程报告 | 定义 P95 | 引用 P95 | 增量结构 P95 |
| --- | ---: | ---: | ---: | ---: | ---: |
| M1–M3 | 96.15 | 12.98 | 0.097 | 0.084 | 0.493 |
| M4–M7 | 95.42 | 13.05 | 0.087 | 0.085 | 0.512 |

此前单次对比中 M4–M7 的末轮工程报告曾耗时 78.57 ms，交替复测未重现，原因未确定。5,000 文件探针仍索引 4,096 个、跳过 904 个并报告不完整。打包后的 `one-hdl-lsp` 由 25,795,544 字节增至 30,607,576 字节，增加约 4.59 MiB。

另用 500 个合成 Scala 文件构成逐级实例化的 Chisel 模块链。5 次启动至返回全部工作区符号的中位数为 22.79 ms。每次预热 10 次，再查询末端模块 100 次，校验实例指向上一级模块。500 次 `OneHDL/chisel` 查询的 P95 为 0.100 ms。该样例只度量本地静态索引与单模块查询，未计入 Scala 编译、硬件展开或编辑器渲染。
