fn main() {
    if std::env::args().nth(1).as_deref() == Some("--project") {
        let changes = std::env::args_os()
            .skip(2)
            .map(std::path::PathBuf::from)
            .collect::<Vec<_>>();
        match std::env::current_dir().and_then(|root| one_hdl_lsp::inspect(&root, &changes)) {
            Ok(report) => println!("{}", serde_json::to_string_pretty(&report).unwrap()),
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(1);
            }
        }
        return;
    }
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
