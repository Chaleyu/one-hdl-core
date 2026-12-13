fn main() {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("one-verilog-lsp {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    one_verilog_lsp::serve(one_verilog_lsp::Mode::Unified);
}
