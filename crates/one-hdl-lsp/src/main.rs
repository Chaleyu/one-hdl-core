fn main() {
    if std::env::args().nth(1).as_deref() == Some("--capabilities") {
        println!(
            "{}",
            serde_json::json!({"version":env!("CARGO_PKG_VERSION"),"experimental":one_hdl_lsp::capabilities()})
        );
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("one-hdl-lsp {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    one_hdl_lsp::serve(one_hdl_lsp::Mode::Unified);
}
