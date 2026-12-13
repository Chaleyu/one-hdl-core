fn main() {
    if std::env::args().nth(1).as_deref() == Some("--source-map") {
        let paths = std::env::args_os()
            .skip(2)
            .map(std::path::PathBuf::from)
            .collect::<Vec<_>>();
        match std::env::current_dir().and_then(|dir| hdl_lsp::record_source_map(&dir, &paths)) {
            Ok(record) => println!("{record}"),
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(1);
            }
        }
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("--project") {
        let changes = std::env::args_os()
            .skip(2)
            .map(std::path::PathBuf::from)
            .collect::<Vec<_>>();
        match std::env::current_dir().and_then(|root| hdl_lsp::inspect(&root, &changes)) {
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
            serde_json::json!({"version":env!("CARGO_PKG_VERSION"),"experimental":hdl_lsp::capabilities()})
        );
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("one-hdl-lsp {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    hdl_lsp::serve(hdl_lsp::Mode::Unified);
}
