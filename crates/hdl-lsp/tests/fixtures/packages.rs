// Portable compiler stand-in. Observe ordered argv and private artifact placement.
use std::{env, fs, path::Path};

fn main() {
    let args: Vec<_> = env::args().skip(1).map(|s| s.replace('\\', "/")).collect();
    let file = args.last().unwrap();
    let text = fs::read_to_string(file).unwrap();
    assert!(Path::new(".one-hdl").is_dir());
    assert!(!Path::new("unlisted.bsv").exists());
    println!("{}", args.join(" "));
    if args[0] == "-a" {
        assert!(args.iter().any(|v| v == "--workdir=./.one-hdl"));
        if file.ends_with("defs.vhd") {
            assert!(args.iter().any(|v| v == "--work=util"));
            fs::write(".one-hdl/util-obj08.cf", "ok").unwrap();
        } else if text.contains("library util") {
            assert!(Path::new(".one-hdl/util-obj08.cf").exists());
        }
    } else {
        for option in ["-bdir", "-simdir", "-info-dir"] {
            assert!(args.windows(2).any(|w| w == [option, "./.one-hdl"]));
        }
        fs::write(".one-hdl/Types.bo", "ok").unwrap();
    }
    if text.contains("missing") {
        if args[0] == "-a" {
            eprintln!("{file}:3:51: no declaration for missing");
        } else {
            eprintln!("Error: \"{file}\", line 3, column 27: (T0004)\n  Unbound variable missing");
        }
        std::process::exit(1);
    }
}
