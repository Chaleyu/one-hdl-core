use hdl_tools::{Status, Tool, TOOLS};
use hdl_trace::{Direction, Limits};
use std::{env, io, path::PathBuf};

fn run_tool(project: bool) -> io::Result<i32> {
    let mut args = env::args_os().skip(2);
    let id = args
        .next()
        .and_then(|id| id.into_string().ok())
        .ok_or_else(|| {
            io::Error::other("Expected --tool <id> <source>... or --project-tool <id>")
        })?;
    let tool = serde_json::from_value::<Tool>(serde_json::Value::String(id))
        .map_err(|_| io::Error::other("Unknown tool. Use --tools to list supported IDs."))?;
    let root = env::current_dir()?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let status = if project {
        if args.next().is_some() {
            return Err(io::Error::other("Usage: --project-tool <id>"));
        }
        let report = runtime.block_on(hdl_lsp::compile_project(&root, tool))?;
        println!("{}", serde_json::to_string(&report)?);
        report.report.status
    } else {
        let sources = hdl_tools::read_files(&root, &args.map(PathBuf::from).collect::<Vec<_>>())?;
        let report = runtime.block_on(hdl_tools::run(tool, sources))?;
        println!("{}", serde_json::to_string(&report)?);
        report.status
    };
    Ok(match status {
        Status::Success => 0,
        Status::Failed => 1,
        _ => 2,
    })
}

fn main() {
    match env::args_os().nth(1).as_deref().and_then(|a| a.to_str()) {
        Some(
            mode @ ("--design"
            | "--check-interfaces"
            | "--compiler-evidence"
            | "--signal-trace"
            | "--signal-drivers"
            | "--signal-loads"),
        ) => {
            let mut args = env::args().skip(2);
            let evidence = if mode == "--compiler-evidence" {
                match args.next().as_deref() {
                    Some("slang") => Some(Tool::Slang),
                    Some("ghdl") => Some(Tool::Ghdl),
                    Some("bsc") => Some(Tool::Bsc),
                    _ => {
                        eprintln!("Expected --compiler-evidence slang|ghdl|bsc");
                        std::process::exit(2);
                    }
                }
            } else {
                None
            };
            let trace = match mode {
                "--signal-trace" => Some(Direction::Both),
                "--signal-drivers" => Some(Direction::Drivers),
                "--signal-loads" => Some(Direction::Loads),
                _ => None,
            }
            .map(|direction| {
                let Some(signal) = args.next().filter(|s| !s.starts_with('-')) else {
                    eprintln!("Expected instance.signal path");
                    std::process::exit(2)
                };
                (direction, signal)
            });
            let mut verify_slang = false;
            let mut limits = Limits::default();
            let mut target = "design".to_owned();
            let mut xpr = None;
            let mut defines = vec![];
            let mut single_unit = false;
            while let Some(flag) = args.next() {
                if flag == "--verify-slang" && trace.is_some() {
                    verify_slang = true;
                    continue;
                }
                if flag == "--single-unit" {
                    single_unit = true;
                    continue;
                }
                match (flag.as_str(), args.next()) {
                    ("--max-depth", Some(value)) if trace.is_some() => {
                        limits.max_depth = value.parse().unwrap_or(0)
                    }
                    ("--max-links", Some(value)) if trace.is_some() => {
                        limits.max_links = value.parse().unwrap_or(0)
                    }
                    ("--define", Some(value)) => defines.push(value),
                    ("--target", Some(value)) => target = value,
                    ("--xpr", Some(value)) => xpr = Some(PathBuf::from(value)),
                    _ => {
                        if trace.is_some() {
                            eprintln!("Usage: {mode} instance.signal [--max-depth N] [--max-links N] [--verify-slang] [design options]");
                            std::process::exit(2);
                        }
                        eprintln!("Usage: --design|--check-interfaces|--compiler-evidence <id> [--xpr path] [--target design|simulation] [--define NAME=VALUE] [--single-unit]");
                        std::process::exit(2);
                    }
                }
            }
            match env::current_dir().and_then(|root| {
                let inspect = || {
                    hdl_lsp::inspect_configured_design(
                        &root,
                        xpr.clone(),
                        &target,
                        defines.clone(),
                        single_unit,
                    )
                };
                let report = inspect()?;
                if let Some((direction, signal)) = trace {
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()?;
                    let result = runtime.block_on(report.signal_trace(
                        &signal,
                        direction,
                        limits,
                        verify_slang,
                    ))?;
                    report.check_snapshot(&inspect()?)?;
                    println!("{}", serde_json::to_string(&result)?);
                    std::process::exit(match result.status {
                        "complete" => 0,
                        "mismatch" => 1,
                        _ => 2,
                    });
                }
                if let Some(tool) = evidence {
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()?;
                    let result = runtime.block_on(report.compiler_evidence(tool))?;
                    report.check_snapshot(&inspect()?)?;
                    println!("{}", serde_json::to_string(&result)?);
                    std::process::exit(match result.status {
                        "matched" => 0,
                        "mismatch" => 1,
                        _ => 2,
                    });
                }
                Ok::<_, io::Error>(report)
            }) {
                Ok(report) => {
                    println!("{}", serde_json::to_string(&report).unwrap());
                    if mode == "--check-interfaces" {
                        std::process::exit(match report.interfaces.interface_status {
                            "mismatch" => 1,
                            "matched" => 0,
                            _ => 2,
                        });
                    }
                }
                Err(e) => {
                    eprintln!("{e}");
                    std::process::exit(2);
                }
            }
            return;
        }
        Some("--tools") => {
            println!(
                "{}",
                serde_json::json!({"schema":1,"tools":TOOLS.map(Tool::info)})
            );
            return;
        }
        Some(mode @ ("--tool" | "--project-tool")) => match run_tool(mode == "--project-tool") {
            Ok(code) => std::process::exit(code),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(2);
            }
        },
        _ => {}
    }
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
