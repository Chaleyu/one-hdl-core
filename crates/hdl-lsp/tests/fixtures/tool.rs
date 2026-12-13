// Stand-in for the fixed syntax checker and formatter. Only modifies scratch copies.
use std::{env, fs, path::Path, thread, time::Duration};

fn main() {
    let marker = env::var_os("TEST_TOOL_STARTED").unwrap();
    let mut args = env::args().skip(1).peekable();
    if env::var_os("TEST_EDITOR_DIAGNOSTICS").is_some() {
        let text = fs::read_to_string("chip.sv").unwrap();
        if text.contains("bad") {
            if text.contains("wait_for_edit") {
                wait_for_edit(Path::new(&marker));
            }
            if args.peek().unwrap() == "--color-diagnostics=false" {
                eprintln!("./chip.sv:1:8: error: bad name");
                eprintln!("../outside.sv:1:1: error: outside");
            } else {
                eprintln!("./chip.sv:1: error: invalid name");
            }
            std::process::exit(1);
        }
        return;
    }
    if args.peek().unwrap() == "--color-diagnostics=false" {
        for arg in args {
            println!("{}", arg.replace('\\', "/"));
        }
        println!("{}", fs::read_to_string("include dir/value.vh").unwrap());
        if Path::new("one-hdl.lib").exists() {
            println!("{}", fs::read_to_string("one-hdl.lib").unwrap());
        }
        if !fs::read_to_string("chip.sv")
            .unwrap()
            .contains("wait_for_edit")
        {
            return;
        }
        wait_for_edit(Path::new(&marker));
        return;
    }
    if args.peek().unwrap() == "--failsafe_success=false" {
        args.next();
        assert_eq!(args.len(), 1);
    }
    for arg in args {
        let path = Path::new(&arg);
        assert!(path.starts_with("."));
        let text = fs::read_to_string(path).unwrap();
        fs::write(path, "changed").unwrap();
        if text.contains("wait_for_edit") {
            wait_for_edit(Path::new(&marker));
        }
        println!("{}={text}", path.file_name().unwrap().to_str().unwrap());
    }
}

fn wait_for_edit(marker: &Path) {
    fs::write(marker, "").unwrap();
    for _ in 0..500 {
        if !marker.exists() {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
}
