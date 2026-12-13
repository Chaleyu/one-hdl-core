fn main() {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("bsv-lsp {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    one_hdl_lsp::serve(one_hdl_lsp::Mode::Bsv);
}
