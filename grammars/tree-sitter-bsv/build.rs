fn main() {
    let src = std::path::PathBuf::from("src");
    let mut build = cc::Build::new();
    build.include(&src);
    build.file(src.join("parser.c"));
    if src.join("scanner.c").exists() {
        build.file(src.join("scanner.c"));
    }
    build.compile("tree-sitter-bsv");
    println!("cargo:rerun-if-changed=src/parser.c");
    println!("cargo:rerun-if-changed=src/scanner.c");
}
