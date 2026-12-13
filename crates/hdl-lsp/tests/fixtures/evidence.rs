// Portable compiler double. The parent test supplies small, deterministic artifacts.
use std::{env, fs, path::Path, process};

fn main() {
    let args: Vec<_> = env::args().skip(1).map(|s| s.replace('\\', "/")).collect();
    if args == ["--version"] || args == ["-v"] {
        println!("compiler 12.0-test");
        return;
    }
    assert!(Path::new(".one-hdl").is_dir());
    if args[0] == "-a" {
        assert!(args.iter().any(|a| a == "--work=work"));
        return;
    }
    if args[0] == "--dir" {
        assert_eq!(args.last().unwrap(), "work");
        println!(
            "entity leaf\narchitecture body_rtl of leaf\nentity fabric\narchitecture rtl of fabric"
        );
        return;
    }
    if args[0] == "-u" {
        fs::write(".one-hdl/Example.bo", "compiled").unwrap();
        return;
    }
    for flag in [
        "--ast-json-source-info",
        "--ast-json-detailed-types",
        "--disable-instance-caching",
    ] {
        assert!(args.iter().any(|a| a == flag));
    }
    let out = |flag: &str| args[args.iter().position(|v| v == flag).unwrap() + 1].clone();
    let text = fs::read_to_string("top.sv").unwrap();
    if let Ok(path) = env::var("CHANGE_DURING_TEST") {
        fs::write(path, format!("{text}\n// changed")).unwrap();
    }
    for _ in 0..2 {
        eprintln!("top.sv:1:8: warning: test warning");
    }
    if text.contains("fail-test") {
        process::exit(1);
    }
    fs::write(
        out("--all-deps"),
        env::var("TEST_DEPS").unwrap_or("top.sv\n".into()),
    )
    .unwrap();
    fs::write(out("--ast-json"), env::var("TEST_AST").unwrap()).unwrap();
    println!("{}", args.join(" "));
    print!("{text}");
}
