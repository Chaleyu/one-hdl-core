# One HDL Core 1.x 开发计划

2026-12-13 · 基线为 1.0.0 预发布版 `6a817f8` · 下文按交付顺序排序，未排定发布日期。

**当前开发版已覆盖 SystemVerilog、BSV、VHDL、Chisel 和 SpinalHDL 的结构分析。** M1–M3 贯通 SV 声明、导航与生成，M4–M7 支持从 Scala 中的 Chisel 模块浏览到生成的 RTL，并按 CIRCT 位置注释反查源码。M8 让 Chisel 与 SpinalHDL 共用硬件模型和导航逻辑。M9 支持 SpinalHDL 源码与带位置注释的 Verilog / SystemVerilog 双向跳转。M10 支持 VHDL 实体、架构和直接实例化导航，同期在 VS Code 与 Zed 接入 Scala 硬件结构与 RTL 映射。M11 新增 Tcl 静态导航和 XDC 约束提取。M12 支持按需运行 Verilog / SystemVerilog 外部检查和格式化预览。M13 让工作区索引、工程图和编译器共用工程配置与源码快照。M14 将同一份编译诊断接入 VS Code 与 Zed。M15 增加 GHDL 和 BSC 工程检查。M16 统一三种语言的工程输入，增加 Vivado 静态导入和混合设计层次。M17 增加跨语言接口检查和 BSC 生成 RTL 核对。M18–M21 增加实例级展开、类型布局、预处理和统一语义查询。M22 接入 Slang 结构化语义核对、GHDL 库单元和 BSC 包验证。M22.1–M22.6 增加四态常量求值、宏展开来源、成员与重载查询，以及参数化递归和实例数组。M22.7–M22.10 扩充三种编译器的可核对信息，加入差异回归和语义快照缓存。M23.1–M23.6 增加实例级信号追踪。保留 Rust、Tree-sitter、`one-hdl-lsp` 和独立的 `bsv-lsp` 入口。

## 本轮进度

已跳过 P0。Core 已完成 M1–M22（含 M22.1–M22.10）和 M23.1–M23.6。M23.7 等待侧边栏稳定后接入编辑器。下方勾选表示 Core 侧实现和本机测试通过。两个客户端的开发版使用本地 M22 Core `01a44e3`，保留 M10 同名文件修复。M10 的双端 Scala 硬件导航已在 macOS 与 Metals 共存时验证，尚未发布。编辑器内的预览、确认和撤销仍须在各宿主单独验收。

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
| M10 · 编辑器 | [Scala 硬件导航与映射](../README.md#scala-hardware-in-vs-code-and-zed) | VS Code 安装包测试、Zed 桌面双向跳转、Metals 共存及 [LSP 回归](../crates/hdl-lsp/tests/editor_map_smoke.py) |
| M11 | [OneHDL/tcl](../README.md#tcl-and-xdc-development)、Tcl 与 XDC 语言服务 | [Rust 测试](../crates/hdl-tcl/tests/scripts.rs) 和 [stdio 回放](../crates/hdl-lsp/tests/tcl_smoke.py) 覆盖命令与选项去重、过程跳转、端口约束、动态输入、根隔离和索引恢复 |
| M12 | [hdl-tools 与调用示例](../README.md#external-tools-development)、`--tools`、`--tool`、`OneHDL/tools` 与 `OneHDL/tool` | [CLI 和 stdio 测试](../crates/hdl-lsp/tests/tools_smoke.py) 覆盖路径、未保存内容、版本失效、根隔离和工具缺失。本机另测六个真实程序 |
| M13 | [工程级编译](../README.md#project-compilation-development)、`--project-tool` 和 `OneHDL/projectTool` | [工程样例](../fixtures/compilation/files.f)和[协议测试](../crates/hdl-lsp/tests/compile_smoke.py)验证清单顺序、头文件、宏、库、顶层、快照摘要与编译期间配置变更 |
| M14 | [两端工程诊断](../README.md#editor-project-diagnostics-development)、`OneHDLProjectDiagnostics = 1` | [诊断回归](../crates/hdl-lsp/tests/diagnostics_smoke.py)比对显式报告与保存通知，覆盖同名工程、并发编译器、未保存修改和旧任务取消 |
| M15 | [GHDL 与 BSC](../README.md#ghdl-and-bsc-projects)、`OneHDL/compilerProject` | [多语言编译回归](../crates/hdl-lsp/tests/compilers_smoke.py)覆盖跨库、包依赖、宏、清单、缓冲区与保存诊断 |
| M16 | [混合工程](../README.md#mixed-hdl-projects-development)、`--design`、`OneHDL/design` 与标准调用层次 | [XPR 样例](../fixtures/mixed/chip.xpr)和[协议回归](../crates/hdl-lsp/tests/design_smoke.py)覆盖三种语言、同名候选、循环、跨根隔离与未保存修改 |
| M17 | [接口检查](../README.md#cross-language-interface-checks-development)、`--check-interfaces` 与 `OneHDLInterfaces = 1` | [双向样例](../fixtures/interfaces)和[协议回归](../crates/hdl-lsp/tests/interfaces_smoke.py)覆盖映射、参数传播、端口冲突、BSC 生成物与基线失效 |
| M18 | [hdl-elab](../crates/hdl-elab) | 逐实例参数环境、静态 Generate、递归保护 |
| M19 | [hdl-types](../crates/hdl-types) | 跨语言类型布局与赋值转换提示 |
| M20 | [hdl-preprocessor](../crates/hdl-preprocessor) | 宏、条件编译、包含依赖、编译单元与 UTF-16 位置 |
| M21 | [hdl-semantic](../crates/hdl-semantic) | 快照内符号 ID、作用域、候选与 `OneHDL/semantic` |
| M22 | [编译器证据](../README.md#compiler-evidence-m22) | `--compiler-evidence` 和 `OneHDL/compilerEvidence` 核对实例、类型、绑定、库单元及包 |
| M22.1–M22.3 | [hdl-value](../crates/hdl-value) 与 [SV 求值器](../crates/hdl-elab/src/sv) | 宽整数、四态位向量、常量表达式及 Slang 对照 |
| M22.4–M22.6 | [进阶语义回归](../crates/hdl-lsp/tests/advanced_smoke.py) | 宏来源、字段布局、重载候选、实例特化、Generate 与实例数组 |
| M22.7–M22.10 | [编译器对照](../crates/hdl-lsp/tests/differential_smoke.py) 与 [快照缓存](../crates/hdl-lsp/src/design/cache.rs) | 四态参数、字段、生成变量、VHDL 接口、BSV 调度、差异测试和基准 |
| M23.1–M23.6 | [hdl-trace](../crates/hdl-trace) | `--signal-trace`、驱动与负载、Slang 连接核对及三项 LSP 查询 |

局部查找覆盖模块和块内的直接信号引用，成员引用限于显式命名连接。复杂层次、任务和函数内部的语义尚未覆盖。Testbench 预留时钟、复位和激励，接口和必填参数可能需要手工补齐。声明头带预处理标记时，生成请求保守拒绝。支持 `documentChanges` 的客户端可按文档版本应用编辑，旧客户端需自行复核。

## LSP 包名与兼容性

- [x] 内部分析和服务包统一采用 `hdl-*` 命名。[hdl-lsp](../crates/hdl-lsp/Cargo.toml) 的 Rust 库名为 `hdl_lsp`。Cargo 工作区、锁文件、两个入口、CI 和打包脚本均使用新包名或路径。
- [x] 对外保留默认命令 `one-hdl-lsp` 和独立命令 `bsv-lsp`。服务标识、诊断来源、`OneHDL/*` 方法名及分发文件名不变。用 `cargo run --locked -p hdl-lsp -- --capabilities` 检查默认入口。
- [x] 2026-12-13 在 macOS arm64 上通过格式检查、Clippy、工作区 Rust 测试、8 组 stdio 测试和归档摘要检查。打包后版本仍为 1.0.0，迁移前记录的六项实验能力均保留原名称和版本。
- [x] 升级前，Zed 和 VS Code 的开发脚本按 Core 目录布局选择测试路径。Zed 固定版通过 `cargo xtask check`，新布局通过清单检查和 `xtask bench`。VS Code 工程一致性脚本在两种布局下均通过。
- [x] M10 验收时两端子模块统一到 `a7ba293`，验证脚本直接使用 `core/crates/hdl-lsp`。VS Code 工程一致性检查和 Zed 的 `cargo xtask check` 均通过。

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
| [hdl-project](../crates/hdl-project/src/lib.rs) | 三种语言共用有序工程输入、Vivado 导入、文件依赖和实例层次 | 与执行工具、编辑器界面分离 |
| [hdl-tools](../crates/hdl-tools/src/lib.rs) | 可执行文件发现、有序快照、[进程管理](../crates/hdl-tools/src/runner.rs)、[诊断解析](../crates/hdl-tools/src/diagnostics.rs)和格式化预览 | 复用[有序工程配置](../crates/hdl-project/src/lib.rs)，支持 GHDL 与 BSC 分步编译 |
| 两个编辑器仓库 | 语言配置、高亮、项目设置、工具管理、编辑预览与撤销 | 同一组夹具验收，分别验证宿主能力 |

Core 用 Tree-sitter 提取结构和生成候选文本。[hdl-tools](../crates/hdl-tools) 统一调用本机命令行工具，[hdl-lsp](../crates/hdl-lsp/src/tools.rs) 校验请求、版本和工作区。宿主负责工具安装、工作区信任、启用策略、诊断展示和编辑确认。已有客户端直接调用工具的路径继续保留，切换时按语言与任务选择一个诊断来源。

## 优先级与发布条件

| 优先级 | 范围 | 完成条件 |
| --- | --- | --- |
| P0 正式发布验收 | 按[已有发布约定](https://github.com/Chaleyu/vscode-one-hdl/blob/4a7eaaf59dce9c1c126cd06e699928593147e263/docs/release-1.0.0.md)分别验证真实 Remote SSH 和 WSL | 两种宿主均记录架构、包摘要、远端路径、启动、跨文件导航、退出清理及回滚结果。契约测试不能替代宿主记录 |
| P1 核心开发 | M10 已完成双端版本对齐与 macOS 宿主复测，M12–M14 已完成本机工程检查，Zed 保存后的界面标注待实测 | 每一批独立通过下文的回归检查。P0 限制转正式版，开发可继续 |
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
- [x] VS Code、Zed 的 Core 子模块及 Zed 的 BSV 语法引用从 `8fb55d6` 同步到 `a7ba29357038403efa28eb8d698463ba2bdc841f`。本地分支为 `m10/scala-editors`。两端测试使用相同的原生服务，能力标志为 `OneHDLEditorMap = 1`。

**2026-12-13 本机验收**　macOS arm64、JDK 17、Metals 1.6.9。Core 通过格式检查、Clippy、40 项 Rust 测试和 11 组 stdio 测试。以下行号从 1 开始。

| 宿主 | 验证方法 | 结果 |
| --- | --- | --- |
| VS Code 1.150.0 | 隔离安装 darwin-arm64 VSIX，分别单独运行和同时加载 Scala 0.5.10、Metals 扩展 1.73.0 | 两个同名 Counter 工作区均通过硬件实例、定义、引用、补全、悬停、双向映射及未保存修改失效检查。普通 Scala 对象只有一个同名大纲条目，检查时无诊断。 |
| Zed 1.32.0 | 由 Scala 扩展 0.2.5 启动 Metals，One HDL 加载本地 WASM 与原生服务。在桌面执行 Go to Implementation，核对活动文件和下一次请求的光标位置 | SpinalHDL 的 `Counter.scala:13 ↔ Top.v:51` 和 Chisel 的 `Counter.scala:19 ↔ Counter.sv:11` 都能原地往返。普通 Scala 的 `val msg: String` 由 Metals 提供悬停，Core 返回空。 |
| Zed 多位置 | 在 Chisel 的 `Counter.scala:15` 连续执行转到实现 | 服务返回 RTL 第 7、10 行，实际落到第 10 行。反查返回源码第 15、17 行，落到第 17 行。另从 RTL 第 7 行跳回源码第 15 行。同一片段可容纳多条匹配。 |
| Zed 跨文件选择 | 在独立夹具和已导入的 sbt 工程中，将 `Top.v` 复制成第二个测试输出 `Other.sv`，一起记录到映射 | 从源码第 13 行打开多缓冲区，⌘↓ / ⌘↑ 切换片段，将光标移至赋值行，⌥Enter 打开所选文件。两个文件的第 51 行均反跳到正确子项目第 13 行。 |

**sbt 工程导入**　2026-12-13 在隔离工作区验证 sbt 1.10.11、Scala 2.13.18、Chisel 7.17.0 和 SpinalHDL 1.15.1。VS Code 和 Zed 的 Metals 均通过 Bloop 2.1.2 完成索引，编译两个子项目。VS Code 验证 `config: SpinalConfig` 类型推断，Zed 验证 `Module` 和 `Component` 基类悬停。两个编辑器在导入后均通过两种框架的双向跳转。

**VS Code 调用层次**　启用 Metals 时，内置调用层次由 Metals 处理。独立命令 `OneHDL.scala.hierarchy` 查询 Core 的父子模块及实例位置。两种框架均验证 Top 的两处实例指向同一 Counter，并从 Counter 反查 Top。未启用 Metals 时，内置入口也可查看硬件层次。

**多子项目真实生成**　同一 sbt 根下运行 `sbt compile 'chisel/runMain Generate' 'spinalhdl/runMain demo.Generate'`。Chisel 7.17.0 与 firtool 1.162.0 分别输出 `Counter.sv` 和 `Top.sv`，SpinalHDL 1.15.1 通过 `withLineComment` 输出 `Top.v`。三个文件分别记录输入，保留生成器原始注释。两套设计都通过 Verilator 5.054 的 `--lint-only --top-module Top`。按源码和 RTL 的注释行检查两种客户端索引配置，每种 45 次查询。基线 `8fb55d6` 各漏掉 8 次 SpinalHDL 查询，修复后均为 45/45，包含外部 `Data.scala` 无结果检查。

| 子项目 | VS Code 安装包与 Zed 桌面验证结果（行号从 1 开始） |
| --- | --- |
| Chisel | VS Code 从 `Counter.scala:15` 查到 `Counter.sv` 第 52、55、57、70、77 行。两端从第 57 行查到源码第 15、17 行。Zed 从第 17 行出发并返回第 17 行，另验证 `Top.scala:6 ↔ Top.sv:5`。VS Code 验证 `Top.scala:4 ↔ Top.sv:8,12`。 |
| SpinalHDL | 两端均验证 `Counter.scala:13 ↔ Top.v:51`、`Top.scala:14 ↔ Top.v:30`，无需改写文件名注释。 |

**带 Metals 复测**　两个隔离工程均由 Metals 1.6.9 通过 Bloop 2.1.2 索引并编译两个子项目。VS Code 安装包和 Zed 桌面均在导入后完成上表往返。冷缓存下载 SemanticDB 时发生连接超时，缓存补齐后重试通过。Metals 索引依赖中的 `Data.scala` 时报告解析警告，未影响这两个目标。宿主使用 M10 版本 `a7ba293`。后续两端固定的 `c5110f0` 包含该修复，已单独回放两种配置，各通过 45/45，并通过编辑器映射冒烟测试。

**使用边界**　以上行号来自本次生成。重新生成后须同步重建记录。构建方负责列全每个输出的输入，摘要只能验证已登记文件。旧版固定夹具的行号与上述输出不同。

**后续验收**　当前 Core 提交仅在本地可用。远端可获取后再用干净检出验证子模块、Zed 语法下载及发布包。Linux、Windows、SSH、WSL 待测。

## M11 · Tcl 与 XDC 静态分析

- [x] 建立 `hdl-tcl`，与 Zed 复用 MIT 许可的 `tree-sitter-tcl` 提交 `90e87ed495a04fd0bf18db4be12b7033cd7402f6`。语言 ID 支持 `tcl`、`xdc`，扩展名忽略大小写。复用增量解析、语法诊断、UTF-16 坐标和文档版本。
- [x] 协商 `OneHDLTcl = 1`，用 `OneHDL/tcl` 查询过程、命令、参数、文件位置与约束。标准 LSP 提供符号、悬停、补全、过程定义和引用。直接调用只关联同一根内唯一的过程声明。
- [x] 按 [命令表来源](../crates/hdl-tcl/data/README.md) 提取 VS Code 仓库 Vivado 2024.2 目录中的 730 个命令及选项，其中 105 个属于 XDC。补充 Zed 已高亮的 `synth_design` 和常用属性名。支持方括号内的命令、反斜杠续行及分号分隔的语句，过滤重复补全和已用选项。
- [x] 提取顶层 `set_property` 的 `PACKAGE_PIN`、`IOSTANDARD`、两者的 `-dict` 写法及 `create_clock` 的周期与可选名称。仅接受单个字面量 `get_ports` 目标。保留总线位、重复约束和各自的源范围，可按端口查找引用。
- [x] 两种文件共用独立磁盘索引，限制为单文件 2 MiB、总计 16 MiB 和 4,096 个文件。打开缓冲区优先，关闭恢复磁盘版本。`indexTcl: false` 或 `fileLists: []` 限制为打开文档。Tcl 和 XDC 文件不进入 SV 输入摘要。

**验收样例**　从 [build.tcl](../fixtures/tcl/build.tcl) 的 `add_design` 跳到 [helpers.tcl](../fixtures/tcl/helpers.tcl) 的声明。对 [pins.xdc](../fixtures/tcl/pins.xdc) 的 `clk` 查找引用可见时钟、引脚和 IO 标准三条来源。输入 `create_clock -p` 得到 `-period`，修改为动态周期后不生成静态时钟记录。

**本机复测**　2026-12-13 在 macOS arm64 上通过格式检查、Clippy、40 项 Rust 测试（含 8 项 Tcl/XDC 用例）、11 组 stdio 测试和 VS Code 工程一致性检查。打包后核对归档 SHA-256、Tcl 语法及命令表许可。用打包服务解析 Zed 的 `test.tcl`、`test.xdc` 和 VS Code 的 4 份 pincheck 脚本，均未报告语法错误。为 `catch {…} message options` 增加回归，缺少右括号仍报错。未运行 Vivado，也未验证真实编辑器、Linux 或 Windows。

**边界**　分析过程不执行脚本，不展开变量、循环或任意命令替换。字面量 `source` 和 `read_xdc` 路径按脚本所在目录与同根已索引文件匹配，结果仅供导航。运行目录、命名空间、跨设计端口绑定和约束有效性仍需工程或工具证据。

## M12 · 外部工具集成

- [x] 为 Verilog / SystemVerilog 接入四套工具的六个命令。Slang 检查编译语义和设计展开，Icarus Verilog 以 `-g2012 -tnull` 检查编译，Verilator 以 `--lint-only` 检查设计。Verible 分别提供语法检查、规则检查和单文件格式化预览。
- [x] [CLI](../crates/hdl-lsp/src/main.rs) 的 `--tools` 只查询本机可用性。`--tool` 按传入顺序检查当前目录内的源码。报告记录文件 SHA-256、工具、状态、退出码和原生行列号。格式化失败时丢弃工具回显的源码。
- [x] 统一服务声明 `OneHDLTools = 1`。宿主通过 `ONE_HDL_LSP_TOOLS` 显式启用，默认关闭。`OneHDL/tools` 列出已启用项，`OneHDL/tool` 接收同根、带版本的文档快照，执行前后复核，支持未保存编辑。保持独立 BSV 入口和现有诊断发布行为。
- [x] 使用固定参数、临时副本和执行限额。单次最多 4096 个文件、单文件 2 MiB、合计 16 MiB，执行限时 30 秒，标准输出和错误各限 4 MiB。服务最多并行执行两项。详见[配置与协议](../README.md#external-tools-development)。

**使用边界**　只对可信源码和工具启用。临时目录保留源文件相对位置，工具仍有宿主进程权限，可能读取外部包含文件。M12 的文件级命令按显式文件列表运行。需要宏、包含路径、库或顶层配置时使用 M13 工程入口。检查结果仅供参考，不能据此授权重命名。Tcl 和 XDC 继续静态分析，不执行工程脚本。

**本机复测**　2026-12-13 在 macOS arm64 上通过格式检查、Clippy、43 项 Rust 测试和 12 组协议测试。归档 SHA-256、许可清单与 VS Code 工程一致性检查通过。对打包服务设置 `ONE_HDL_TEST_TOOLS=1`，用 Slang 12.2.0、Icarus Verilog 13.0、Verilator 5.054、Verible v0.0-4298-g085eef05 验证正确与错误输入，六个命令都定位到样例第 2 行。另测 Slang 未定义模块和 Verible 格式化预览。尚未在真实编辑器、Linux 或 Windows 上验证本轮集成。

## M13 · 工程级编译配置

- [x] [工程发现](../crates/hdl-lsp/src/project.rs)、Workspace Index、[Project Graph](../crates/hdl-lsp/src/graph.rs) 和 [hdl-tools](../crates/hdl-tools/src/project.rs) 共享 `ProjectInput`。CLI 复用 `--project` 的磁盘发现，LSP 复用当前根的活动配置，包括客户端覆盖的设计或仿真目标。查询工程图不会触发编译。
- [x] 保留嵌套 `-f` / `-F` 文件顺序、宏和包含目录，支持 `-top` / `--top`、`-work` 和 `-v`。索引递归收集磁盘上字面量引用的 `.vh` 和 `.svh`，把头文件放入临时工程，避免重复编译。Icarus 遇到交错的库文件时生成内部清单以保留顺序。
- [x] [编译入口](../crates/hdl-lsp/src/compile.rs)提供 `one-hdl-lsp --project-tool <id>` 和 `OneHDL/projectTool`。Slang、Icarus Verilog 和 Verilator 支持单库检查。多库检查要求 Slang 和唯一显式顶层，使用顶层所属库作为默认库，为其余库生成映射。Verible 继续使用文件级入口。
- [x] 保留 `inputDigest` 标识磁盘输入，增加 `snapshotDigest` 标识实际编译内容。LSP 请求携带根、修订号和两个摘要。工具报告附带配置、每个文件的实际 SHA-256、磁盘 SHA-256 和打开版本。配置过期、输入缺失或运行期间文档被替换时拒绝结果。
- [x] [协议回归](../crates/hdl-lsp/tests/compile_smoke.py)加入三平台 CI。默认使用测试程序校验参数和临时文件，设置 `ONE_HDL_TEST_TOOLS=1` 可复测三种真实编译器。详见[运行示例](../README.md#project-compilation-development)。

**本机复测**　2026-12-13 在 macOS arm64 上通过格式检查、Clippy、45 项 Rust 测试、13 组协议测试、归档 SHA-256、许可清单和 VS Code 工程一致性检查。用打包服务验证三种编译器均能通过同一工程。Slang 在两个库都有 `leaf` 时使用顶层所在库的定义。将未保存的头文件改成引用未声明名称后，Slang 报错，关闭缓冲区后恢复通过。

**使用边界**　工具继续由可信宿主显式启用。宏动态拼接的包含路径和仅存在于未保存修改中的新依赖需显式列入清单。磁盘变更依赖客户端文件通知。摘要只涵盖索引内输入，外部工具仍有宿主访问权限。工程模式只检查编译，不运行仿真，也不授权跨文件改写。尚未在真实编辑器、Linux 或 Windows 上验收 M13。

## M14 · VS Code 与 Zed 工程诊断

- [x] [工程编译](../crates/hdl-lsp/src/compile.rs)继续使用 M13 的 `ProjectInput`、输入摘要和实际文档版本。[统一转换](../crates/hdl-lsp/src/publish.rs)在报告中增加 `editorDiagnostics`，按已索引 URI 归组、去重，保留编译器来源、级别与规则号。Slang 字节列号换算为 UTF-16，Icarus 和 Verilator 使用源码行范围。
- [x] VS Code 复用已有的 Core 进程和设计工程查询。用户级 `OneHDL.core.projectDiagnostics` 选择多个工具，保存或执行 `OneHDL.core.checkProject` 后更新问题面板。对应的直接校验后端停用，其他后端不受影响。等待文件监视和索引更新，源码解析失败仍可请求编译器定位。
- [x] Zed 的 `lsp.one-hdl.settings.projectDiagnostics` 与服务端 `ONE_HDL_LSP_TOOLS` 取交集。保存时通过标准 LSP 发布编译结果与现有语法诊断。两个入口默认关闭，均不自动安装工具。
- [x] 两端按工作区根清理过期结果。编辑、关闭、清单变化和后续保存会使相关结果失效。保留编辑器 URI 拼写，兼容 macOS 的 `/var` 与 `/private/var` 路径别名。编译证据不授权重命名。
- [ ] 验证 Zed 界面中保存后的标注、Linux、Windows 与远程宿主。对照真实多库与 Vivado 工程，核实两个客户端提供的清单、目标和包含目录是否一致。

**本机复测**　2026-12-13，macOS arm64。Core 通过格式、Clippy、46 项 Rust 测试、14 组协议测试、归档校验和 VS Code 工程一致性检查。打包服务用真实 Slang 比对显式请求和保存发布结果。隔离安装 VSIX，在两个同名工程同时检查 Slang 和 Icarus Verilog，验证 UTF-16、手动命令、修改后清除和保存后重查。Zed 通过 8 项 Rust 测试与 WASM 构建，隔离启动 Zed 1.32.0 确认 Slang 选项、保存能力和文档打开消息。保存发布行为由协议回放验证。

**适用范围**　VS Code 使用现有工程管理器提供的设计输入，Zed 使用 Core 的文件清单或扫描结果。两端在输入相同时共用编译与位置转换。独立语言服务器可能另发诊断，需按项目选择。只为可信工程启用。详见[设置与边界](../README.md#editor-project-diagnostics-development)。

## M15 · VHDL 与 Bluespec 工程诊断

- [x] [编译适配器](../crates/hdl-tools/src/project.rs)支持 GHDL 的 VHDL-2008 有序分析和 BSC 的包依赖检查。单独设置 `ONE_HDL_GHDL`、`ONE_HDL_BSC` 或使用 PATH。工具缺失返回 `unavailable`，不自动安装。
- [x] [工程输入](../crates/hdl-lsp/src/compile/packages.rs)沿用 `ProjectInput`。根目录的 `vhdl.f` 用 `-work 库名` 分配后续文件，`bsv.f` 用 `-D NAME=value` 提供宏，按源码父目录首次出现顺序查包。没有对应清单时按路径排序扫描。跨库依赖请显式列出分析顺序。
- [x] `OneHDL/compilerProject` 返回输入和快照标识。`OneHDL/projectTool`、CLI 与保存诊断复用现有报告和位置转换。按根与语言取消旧任务、清除陈旧诊断，保留独立的语法诊断。工具分步共享 30 秒和输出上限，编译产物只写入临时目录。
- [x] VS Code 在可信工作区按当前文件选择工具，Zed 允许为 VHDL 和 Bluespec 显式选择统一服务器。沿用 M14 的用户授权，两个编译器均默认关闭。
- [ ] 补测 Linux、Windows、远程宿主、Zed 界面标注和大型多库工程。评估从厂商工程导入库映射、VHDL 其他标准和额外 BSV 包目录。当前不执行仿真、综合、混合语言展开或基于编译结果的重命名。

**本机复测**　macOS arm64 通过 47 项 Rust 测试、15 组协议回归、归档校验和 VS Code 工程一致性检查。打包服务使用 GHDL 6.1.0 和 BSC 2026.07.1。跨库引用和跨目录包正常编译，未保存的未定义标识符产生定位诊断，修改源码或清单后旧请求被拒绝。回归同时检查工具缺失、错误语言、目录越界、重复文件和源码目录无新增产物。

## M16 · 统一工程模型与混合语言层次

- [x] 将 `ProjectInput`、`Unit`、语言分类和输入限额迁至 `hdl-project`。旧版 SV 图和编译报告保持兼容。未显式设置的库保留原摘要表示，查找时按 `work` 处理。
- [x] [Vivado 导入](../crates/hdl-project/src/vivado.rs)静态读取 XPR，区分设计与仿真文件集、顶层、逻辑库、宏和包含目录。只读取当前工程内的常规文件。根目录唯一 XPR 优先，无 XPR 时合并三种文件清单或扫描结果。XPR 未列 BSV 时支持额外的 `bsv.f`。
- [x] 扩展 [BSV 语法](../grammars/tree-sitter-bsv/grammar.js)，从语法树提取 `synthesize` 属性、直接构造器绑定、BVI 外部模块名与默认时钟复位声明。样例同时经过 BSC 和语法树回归检查。复杂 BVI 方法映射与调度声明仍需扩展。
- [x] [层次图](../crates/hdl-project/src/hierarchy.rs)记录源码位置、包依赖、实体和架构、组件、构造器、综合模块和 BVI。区分已找到的唯一结构候选、歧义和未解析引用，报告环路，包导入不进入实例树。
- [x] [统一服务](../crates/hdl-lsp/src/design.rs)提供 `--design`、`--xpr`、`--target` 和 `OneHDL/design`。结合磁盘与打开的缓冲区计算摘要。标准 LSP 调用层次检查快照。VS Code 提供混合层次浏览命令，Zed 复用统一服务的调用层次。
- [ ] 用实际厂商工程核对 Vivado 编译顺序、多个运行配置、IP、Block Design 和网表。M17 已补充静态接口与生成物对照。完整参数展开、类型兼容和多平台验收仍待完成。

**本机复测**　2026-12-13，macOS arm64。48 项 Rust 测试、16 组协议测试、格式、Clippy、归档和许可校验通过。原生 XPR、文件清单与 VS Code 输入一致性检查通过。用 GHDL 6.1.0 和 BSC 2026.07.1 复测打包服务。本机未安装 Vivado。

**验证范围**　[混合工程样例](../fixtures/mixed)包含两条通向同一 Verilog 叶模块的路径，一条经过 VHDL 实体、架构和组件，另一条经过 BSV 综合模块、构造器和 BVI。回归检查设计与仿真切换、跨库、重名、递归、嵌套工作区、清单越界、快照失效和关闭恢复。GHDL 与 BSC 各自检查投影后的源码。当前结果仅表示静态结构，不证明混合语言设计已完成展开、综合或仿真。

## M17 · 跨语言接口一致性与 BSV 生成 RTL

- [x] [公共检查器](../crates/hdl-core/src/interface.rs)区分调用端和目标端，检查命名、位置、隐式连接、重复与缺失映射，比较组件声明与实现的方向、位宽。识别输入接到输出驱动、必填 Generic 缺失和部分类型冲突。
- [x] [设计报告](../crates/hdl-lsp/src/design/interfaces.rs)沿已解析实例传递参数，合并多处调用的共同值。无法求值时保留提示。CLI 和 LSP 共用工程、打开缓冲区、快照和 UTF-16 位置。VS Code 混合层次显示问题入口，标准调用层次附带接口摘要。
- [x] 对照 BVI 显式时钟与复位、综合模块、BSC 文件头端口表和解析后的 RTL。可选 `bsv-rtl.lock.json` 固定配对路径和两份文件的 SHA-256。默认只验证结构。编译器由用户或测试显式执行。
- [x] 2026-12-13 在 macOS arm64 上通过格式、Clippy、49 项 Rust 测试、17 组协议测试、打包摘要和工程一致性验证。用 BSC 2026.07.1 重新生成 `mkWrapper.v`，回归端口表冲突、手写同名文件、重复候选、编辑覆盖和磁盘基线失效。
- [ ] 后续扩展逐实例参数展开、复杂表达式、包级组件、BSV 方法握手和传递依赖摘要。继续用厂商工程、Linux、Windows 和远程宿主交叉验证。当前检查无法判定完整综合或仿真等价性。

## M18–M21 · 语义分析基础

本轮基于已推送的 M17 工作区整理提交 `794f897`。四个 crate 共用工程输入和快照，保持原有 `OneHDL/design`、`--design`、`--check-interfaces` 以及外部编译器检查入口。[接口约定和示例](../README.md#instance-elaboration-and-semantic-queries-development)。

### M18 · 实例参数与静态展开

- [x] 支持常见进制、带符号常量、算术、比较、移位、逻辑、条件表达式和 `$clog2`。按调用位置传递 Parameter、Localparam 和 Generic。SV 和 VHDL 的静态 if、case 与有界循环生成独立路径，M17 按路径检查接口。
- [x] [SV 示例](../fixtures/semantics)展开 4 位和 8 位两个实例，分支、局部参数和类型各自独立。[VHDL 示例](../fixtures/semantics-vhdl)验证 4、8、16 位三路 Generic 和 case 的 others 分支。
- [x] M22.1–M22.3 已为 SV 接入宽整数、四态值和单表达式常量函数，详见下方验证范围。
- [ ] 继续覆盖多语句常量函数和非标准下标方向。可终止的参数递归见 M22.6。

### M19 · 类型与位宽

- [x] 支持常见 SV 标量、向量、整数、符号位、数组、简单 Typedef、Packed Struct / Union、Enum，VHDL 向量、Record、Array、Subtype 及 BSV Bit、UInt、Int。对简单表达式、切片和拼接推导位宽，报告截断、扩展、符号变化及数组形状。
- [ ] 后续与编译器对照复杂上下文定宽、嵌套数组、强制转换和重载转换规则。类型提示独立于 M17 检查的退出码。

### M20 · 预处理与编译上下文

- [x] 按工程顺序处理项目宏、define、undef、条件编译、嵌套宏、参数宏和包含关系。默认文件独立，可通过 `--single-unit` 共享宏环境，`--define` 切换只读分析配置。报告保留展开前后的 UTF-16 列范围、宏定义位置和依赖文件。
- [ ] 仅处理当前快照中的头文件。后续覆盖跨行宏调用、任意语句片段插入和更多厂商指令。预处理失败会记录问题并保留原文进行结构恢复。

### M21 · 符号与作用域

- [x] SV、VHDL 和 BSV 共用快照内的作用域、声明和引用候选。覆盖模块、包、函数、任务、生成块、类、接口、Modport、架构、规则和方法等常见作用域。处理声明遮蔽、跨文件导入、实体与架构关联和多候选歧义。
- [x] `OneHDL/semantic` 按 URI 和 UTF-16 位置返回定义候选和确定引用。拒绝过期快照。VS Code 的混合层次接入路径、参数、类型和赋值提示，Zed 使用标准调用层次摘要。
- [ ] 带下标的成员路径、继承、复杂重载和语言特定可见性仍需编译器核对。只读查询不授权改写源码。

**验收**　[协议回归](../crates/hdl-lsp/tests/semantics_smoke.py)覆盖 SV、VHDL、[BSV 规则遮蔽](../fixtures/semantics-bsv)、头文件未保存修改、编译单元隔离、候选歧义、循环与过期快照。Slang、GHDL、BSC 分别验证对应样例。当前平台为 macOS arm64，其他宿主尚待验证。

## M22 · 编译器语义结果交叉验证

- [x] 增加 [Slang JSON 导入](../crates/hdl-tools/src/evidence/slang.rs)。按实际循环索引和实例路径还原 Generate，核对模块声明位置、参数与局部常量、位宽、可用符号位和非打包数组形状。类型别名和引用地址只在当次导入时解析。
- [x] [交叉验证](../crates/hdl-lsp/src/design/evidence.rs)复用 M18–M21 的同一份源码快照。按源文件和 UTF-16 位置关联声明，按位置及名称区分共享宏调用位置的引用。候选不唯一、类型信息缺失或无法定位的引用保留为未知，不改变原有定义跳转和重命名行为。
- [x] 通过 [CLI 与 LSP](../README.md#compiler-evidence-m22) 显式选择编译器。记录版本、分语言工程配置、文件哈希、Slang 传递依赖和原生诊断，单次报告内去重。沿用私有临时目录、超时、进程取消和工具白名单。每次重新采集，调用前后校验配置、磁盘及编辑器快照。普通设计查询和保存流程不自动采集。
- [x] GHDL 通过分析后的库目录核对库、实体、包、架构和所属实体。BSC 通过本次生成的非空 `.bo` 核对包名。两者单独报告覆盖范围。
- [x] [协议与编译器回归](../crates/hdl-lsp/tests/evidence_smoke.py)覆盖实例目标错误、参数、位宽与符号位偏差、同名遮蔽、Unicode 列、未保存编辑、运行中失效、缺失工具、重复诊断、越界依赖、损坏产物及编译失败。CI 默认使用可移植替身，设置 `ONE_HDL_TEST_COMPILERS=1` 追加真实工具。
- [ ] 后续核对 Slang 未导出的符号位、GHDL 约束与实际 Generic 覆盖值，以及 BSC 内联或改名后的规则。保留编译器原生诊断。

**初版验收**　macOS arm64，Slang 12.2.0 在 [SV 样例](../fixtures/semantics)上确认 5 个实例、6 个参数、6 项类型、22 项声明和 9 项引用绑定，未发现确定差异。两个 packed struct 的宽度分别为 5 和 9，导出缺少符号位，另有两处循环引用无法解析，报告为 `partial`。GHDL 6.1.0 核对 4 个库单元，BSC 2026.07.1 核对 1 个包。另用混合项目验证 SV 重复实例、GHDL 非默认库及 BSC 双包依赖。BSV 类型别名的语法恢复提示仅影响 BSV 报告，保留两个已核对的包。其他平台和编辑器内可视化复核待验收。

### M22.1–M22.3 · SystemVerilog 常量求值

- [x] M22.1 新建 [hdl-value](../crates/hdl-value)，通过大整数实现按位宽定长的整数。单个值最多 65,536 位，超出表达式、深度或求值预算时保留未解析状态。
- [x] M22.2 保留独立的 X/Z 掩码，支持定宽运算、符号扩展、截断、二态转换、普通和全等比较、归约、条件合并、拼接、重复和常量选择。未解析名称与 HDL 四态值分开处理。
- [x] M22.3 [表达式求值](../crates/hdl-elab/src/sv)接入实例参数、局部常量、位宽及 Generate。支持常用系统函数，以及模块内同类型 `int` 或 `integer` 入参与返回值的单个 return 自动函数。VHDL 保持原整数路径。
- [x] [Slang 差异测试](../crates/hdl-elab/tests/sv.rs)在本机 Slang 12.2 上核对 182 个表达式的位模式、位宽和符号性。运行方式见 [README](../README.md#sv-constant-evaluation)。默认 Rust 测试不依赖外部工具。
- [x] [工程样例](../fixtures/semantics-values)验证 128 位值和 X/Z 掩码跨实例传递、100 位总线、未保存修改切换分支及关闭恢复。Schema 1 仅列出可精确表示的 SV 整数。M22.7 通过独立的 `packedParameter` 核对宽值和含 X/Z 的值。
- [ ] 扩展多维和非零起点的范围查询、复杂用户函数与更多声明上下文。跨平台和真实编辑器窗口内验收待完成。

### M22.4–M22.6 · 宏来源、类型解析与实例展开

- [x] M22.4 [按词法单元展开宏](../crates/hdl-preprocessor/src/expand.rs)，支持默认参数、嵌套实参、拼接、字符串化和展开后再扫描。保留 UTF-16 调用与输出区间，`preprocessing[].expansions[].frames` 记录各层定义位置与父帧。实参可能被省略或重复使用，此时不推测唯一输出范围。调用限于单行，包含文件限于工程快照。
- [x] M22.5 [类型布局](../crates/hdl-types/src/layout.rs)记录嵌套字段及 SV 打包偏移。实例保留 `types`，新增 `typeIds` 指向本次报告的 `elaboration.typeCatalog`。[语义查询](../crates/hdl-semantic/src/resolve.rs)支持简单 SV 与 VHDL 成员链，按位置实参数量、字面量和已知标识符类型筛选 VHDL 函数重载。证据不足时保留候选。
- [x] M22.6 [实例特化](../crates/hdl-elab/src/specialization.rs)按定义、架构、整数与完整四态常量环境分配快照内的 `specializationId`。同一祖先路径重复特化时停止，兄弟实例可以复用。结构图的 `cycles` 可能包含可终止递归，实际展开问题见 `elaboration.issues`。递归深度上限为 64，达到上限后继续处理其他分支。
- [x] [静态展开](../crates/hdl-elab/src/generate.rs)支持 SV 未命名生成块编号与有界多维实例数组。[Slang 导入](../crates/hdl-tools/src/evidence/slang.rs)核对数组范围与成员数量。信号追踪使用实例的四态常量，遇到实例数组端口时标记 `instance-array-port`，避免推测端口位分配。
- [x] [新增协议回归](../crates/hdl-lsp/tests/advanced_smoke.py)已加入 CI。[样例](../fixtures/semantics-advanced)覆盖含非 BMP 字符的宏调用定位、字段跳转、赋值截断、未保存修改导致的重载歧义、递归终止、兄弟实例和无效数组。执行方式见 [README](../README.md#reading-the-design-report)。

**M22.6 验收记录**　macOS arm64 的基线提交 `ab40d6d` 已包含 hdl-trace 借用冲突修复。开发前通过 67 项 Rust 测试和 20 组协议回归。完成后通过 74 项 Rust 测试、21 组协议回归、格式与 Clippy 检查、发布打包、Zed 双服务检查、VS Code 混合层次适配检查和 66 项导航与悬停测试。真实工具覆盖 Slang 12.2、GHDL 6.1 和 BSC 2026.07.1。Slang 的 182 个表达式全部一致，递归样例的 9 条实例路径全部匹配，合计 24 项匹配、0 项差异、2 项跳过，报告保留 `partial`。尚未在编辑器窗口及其他平台验收。

### M22.7–M22.10 · 编译器对照与语义缓存

- [x] **M22.7**　[Slang 导入](../crates/hdl-tools/src/evidence/slang.rs)与[参数及字段比较](../crates/hdl-lsp/src/design/evidence/packed.rs)核对实例四态常量、位宽、可用符号位、嵌套字段顺序与位偏移，接入成员引用和生成循环变量。循环求值句柄只关联本生成块中唯一同名的 Genvar。保留旧整数行，缺少符号位的十进制整数另报 `parameterWidth`。超过 512 位的值在报告中显示位串摘要，内部使用完整位向量比较。
- [x] **M22.8**　[编译器产物导入](../crates/hdl-tools/src/evidence/packages.rs)与[接口检查](../crates/hdl-lsp/src/design/evidence/packages.rs)在原有库和包核对上增加两类证据。GHDL 按库导出 XML，按文件、实体和声明顺序核对 Generic、端口、基础类型、方向与简单整数默认值。BSC 读取本次编译产生的调度表并检查同名非空 `.ba`，按综合模块作用域核对方法和规则名。导出失败保留已验证的单元，记录 `detailError` 和覆盖限制。
- [x] **M22.9**　[表达式对照](../crates/hdl-elab/tests/sv.rs)从 182 个扩展至 310 个，增加 1 至 256 位的移位、除法、拼接及四态运算。[差异测试](../crates/hdl-lsp/tests/differential_smoke.py)已接入 CI，注入 X/Z 互换、符号位错误、错误端口方向、默认值差异、损坏 XML 和调度表等情况。真实工具模式允许按编译器传入多个本机版本，逐个校验最低覆盖及确定差异。
- [x] **M22.10**　[缓存与基准](../crates/hdl-lsp/src/design/cache.rs)在每个 LSP 服务中保留最近一份不可变设计报告。设计、语义、信号追踪和编译器核对复用同一份原生分析。每次读取工程输入及文件内容，核对根目录、工程修订、XPR、宏、编译单元、BSV RTL 基线、磁盘与编辑器摘要和打开版本。键变化后全量重建。编译器产物不缓存，返回前继续校验快照。

**真实编译器矩阵**　2026-12-13，macOS arm64。每种工具本机各验证一个实际版本。[运行方式](../README.md#differential-tests-and-semantic-cache)。

| 工具与样例 | 匹配 | 确定差异 | 跳过 | 核对范围 |
|---|---:|---:|---:|---|
| Slang 12.2.0 · [宽常量](../fixtures/semantics-values) | 53 | 0 | 0 | 14 项四态参数与局部常量，含 128 位值和 X/Z |
| Slang 12.2.0 · [嵌套类型](../fixtures/semantics-advanced/types) | 26 | 0 | 4 | 10 项字段和 3 项绑定。两处打包结构缺符号位，字符串没有对应布局，宏生成的 bus3 声明列为 0，无法核对引用 |
| Slang 12.2.0 · [递归](../fixtures/semantics-advanced/recursive) | 29 | 0 | 0 | 9 条实例路径及循环条件和迭代式中的两处变量绑定 |
| GHDL 6.1.0 · [实体接口](../fixtures/semantics-evidence/probe.vhd) | 6 | 0 | 0 | 两个库单元、一个 Generic 和三个端口 |
| BSC 2026.07.1 · [综合模块](../fixtures/semantics-evidence/Probe.bsv) | 4 | 0 | 0 | 包、模块 mkProbe、方法 read 及规则 tick |

**回归与基准**　通过 77 项常规 Rust 测试、22 组协议回归、单独运行的 310 个 Slang 表达式对照、格式、Clippy、Release 打包与归档、Zed 双服务检查、VS Code 混合层次适配及 66 项导航与悬停测试。Release 下用 129 个实例分别采样 51 次，先验证缓存命中和直接构建返回相同的完整设计报告。未缓存时中位数为 646 µs，P95 为 819 µs。命中时中位数为 131 µs，P95 为 189 µs。计时包含读取文件，不含 JSON 传输、外部编译器与编辑器界面。

**待验证**　补充其他编译器版本、Linux 与 Windows 实测和真实编辑器窗口验收。后续评估逐文件依赖失效及大工程内存占用，保留外部编译器负责完整设计展开与调度语义。

## M23 · 实例级信号追踪

本轮只交付 Core。复用 M18 的实际实例与父子关系、M19 位宽、M20 活跃源码、M21 作用域和 M22 编译器快照。普通设计查询不建信号图，不自动运行编译器。

| 阶段 | 状态 | 能力和验收依据 |
| --- | --- | --- |
| M23.1 | 已完成 | [hdl-trace](../crates/hdl-trace) 提供只读图和有界查询。节点保留实例、符号、源码位置及可用位宽 |
| M23.2 | 已完成 | 按驱动到负载的方向建图。覆盖 SV 命名、隐式同名和位置端口，直接连续赋值、网线声明赋值，以及 VHDL 直接实体映射和简单并发赋值 |
| M23.3 | 已完成 | 分开遍历上游与下游。多驱动、反馈环、查询截断和无法继续的连接分别报告。分叉汇合不误判为环 |
| M23.4 | 已完成 | 跨层次保留重复实例和 Generate 实际路径，区分同名局部符号，跳过未启用分支，标记悬空端口及不确定映射 |
| M23.5 | 已完成 | 显式请求 Slang 独立导出和核对。校验模块定义位置与有向连接，分别报告单侧连接、定义差异和证据不足。保留原始追踪结果 |
| M23.6 | 已完成 | [CLI 和 LSP](../README.md#signal-tracing-m23) 支持双向、仅驱动、仅负载查询。支持未保存缓冲区，拒绝过期快照和未获宿主许可的编译器请求 |
| M23.7 | 暂缓 | 待侧边栏开发稳定后，复用现有追踪入口，接入 VS Code 与 Zed，再更新编辑器的 Core 引用并分别验收 |

**验收**　[回归测试](../crates/hdl-lsp/tests/trace_smoke.py)在 [SV 样例](../fixtures/trace)中从 `top.mid` 查到 4 个上游信号、10 个下游信号。Slang 12.2.0 逐项核对 14 条连接，两个悬空输出保留为终点。另覆盖反向差异、运行中失效、循环、多驱动、局部遮蔽、通配符、VHDL 端口和深度限制。当前实测平台为 macOS arm64，CI 默认使用可移植编译器替身。

**边界**　按完整信号追踪。位选、拼接、复杂运算、过程赋值、双向端口、生成块内部局部网线、VHDL Component 绑定和 BSV 规则调度仍需单独扩展。遇到不确定连接不猜测驱动关系。后续再评估位级数据流与大型工程的增量建图。

## 后续工作与启动条件

| 工作 | 启动条件与实施顺序 | 验收 |
| --- | --- | --- |
| 客户端验收 | 在干净检出及其他平台复测，补充多项目实际生成 RTL 的验收 | 两个客户端能获取同一 Core，生成器提供可消歧的位置注释，重新生成后仍可导航 |
| 增量分析 | 先分别测量行索引、解析、全树提取、工程报告序列化。若提取占主要耗时，按编辑区间与语法树变化范围重算受影响声明，处理未变节点的位置偏移。边界不确定时全量回退 | 同长度改名、文件头插行、跨模块删除、错误恢复后，符号、范围、诊断和依赖边与全量结果一致。相同环境复测确认收益 |
| BSV | 已提取 `hdl-bsv`，双入口共享声明、补全、悬停和定义查询。M21 已建立基础词法作用域，后续补包、模块、规则和方法内同名用例及双入口对照 | 统一与独立入口对同一文件给出一致的符号、诊断和定义。歧义时不选首项 |
| VHDL 后续 | 扩展 GHDL 多库工程样例和组件声明验证 | 多库同名实体、配置和组件实例均有独立证据，无法确认绑定时保留未解析状态 |
| Tcl / XDC 后续 | 验证两端补全来源选择，结合明确的顶层与库信息关联 HDL 端口 | 宿主无重复建议，多个顶层、总线位和动态目标不误跳转 |
| 外部工具后续 | 复测 Zed 保存后的界面标注，使用多库实际工程复核搜索顺序和现有校验结果。扩展 GHDL 与 BSC 的厂商工程样例 | 已安装与缺失两种情况均可复测。两个宿主不重复发布诊断，格式化可预览、确认、撤销，构建产物不进入源码目录 |
| 编译证据与重命名 | 用 M13 快照摘要和编译报告对照 VS Code 的 Slang 校验，补齐工具版本、外部依赖和符号语义绑定证据 | 编译失败、输入过期、候选不唯一或证据缺失时拒绝跨文件改写。静态图和 `referenceCandidates` 只读 |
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
