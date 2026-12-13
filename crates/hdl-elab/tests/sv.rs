use hdl_elab::{
    sv::{BitVector, Constants, Error, Function, Shape},
    Env,
};
use std::{fmt::Write, process::Command};
fn eval(s: &str) -> BitVector {
    Constants::default()
        .eval(s, &Env::new(), None)
        .unwrap_or_else(|e| panic!("{s}: {e:?}"))
}
#[test]
fn context_and_four_state() {
    for (expr, bits) in [
        ("8'hff + 8'd1", "00000000"),
        ("(8'hff + 8'd1) + 9'b0", "100000000"),
        ("4'b0x10 & 4'b1011", "0010"),
        ("4'bz000 | 4'b1001", "1001"),
        ("1'bx ? 4'bz010 : 4'bz011", "x01x"),
        ("'1 ^ 4'b10z0", "01x1"),
        ("4'b00xz == 4'd0", "x"),
        ("'z === 4'hz", "1"),
        ("8'sh80 >>> 3", "11110000"),
        ("1'b1 << 1'bx", "x"),
        ("{2{2'b1z,2'b0x}}", "1z0x1z0x"),
        ("~&4'b00xz", "1"),
        ("&4'b11zx", "x"),
        ("|4'b01zx", "1"),
        ("^4'b1001", "0"),
        ("'x || 1", "1"),
        ("1 / 0 === 'x", "1"),
    ] {
        assert_eq!(eval(expr).binary_digits(), bits, "{expr}")
    }
    for (s, n) in [
        ("$clog2(256'd1 << 200)", 200),
        ("$bits(257'h0)", 257),
        ("$bits(logic signed [7:0][0:3])", 32),
        ("$bits(longint)", 64),
        ("$high(64'h0)", 63),
        ("$right(16'b0)", 0),
        ("$low(64'h0)", 0),
        ("$left(64'h0)", 63),
        ("$size(8'h0)", 8),
        ("$isunknown(4'b10zx)", 1),
        ("$countones(8'b11xz0001)", 3),
        ("$signed(8'hff)", -1),
        ("$unsigned(-8'sd1)", 255),
        ("int'(4'bxz11)", 3),
        ("8'(511)", -1),
        ("(4'shf + 8'h1)", 16),
        ("2**3**2", 64),
        ("0 && MISSING", 0),
    ] {
        assert_eq!(eval(s).to_i64(), Some(n), "{s}")
    }
}
#[test]
fn named_constants_functions_and_limits() {
    let mut c = Constants::default();
    c.vectors.insert("A".into(), eval("128'h1 << 100"));
    c.functions.insert(
        "f".into(),
        Function {
            inputs: vec![("a".into(), Shape::INT)],
            result: Shape::INT,
            two_state: false,
            body: "a*2".into(),
        },
    );
    let run = |s: &str| c.eval(s, &Env::new(), None);
    assert_eq!(run("f(A[101:99])").unwrap().to_i64(), Some(4));
    assert_eq!(run("A[130:126]").unwrap().binary_digits(), "xxx00");
    assert_eq!(run("MISSING"), Err(Error::Unresolved));
    assert!(run("'x").is_ok());
    for s in [
        "9'hg",
        "{0{1'b0}}",
        "{2147483647{2'b0}}",
        "1[0:1]",
        "1++1",
        "3 +",
        "f()",
        "unhandled(1)",
        "9999999999'h0",
        "1/2 tail",
        &"~".repeat(100),
        &"1+".repeat(500),
    ] {
        assert!(run(s).is_err(), "{s}")
    }
    c.functions.get_mut("f").unwrap().body = "f(a)".into();
    assert_eq!(c.eval("f(1)", &Env::new(), None), Err(Error::Limit));
}

// Slang elaborates the original expression and a constant assertion generated
// from the native result. Case inequality compares X/Z positions exactly.
#[test]
#[ignore = "requires real Slang (ONE_HDL_SLANG or PATH)"]
fn slang_differential() {
    let mut cases: Vec<String> = [
        "4294967296",
        "'d4294967296",
        "$bits(logic [7:0][3:0])",
        "$bits(int)",
        "$clog2(4'b1x01)",
        "$clog2(4'bz001)",
        "$size(8'h00)",
        "$bits('1)",
        "128'h1 << 100",
        "256'hffffffffffffffffffffffffffffffff * 256'd7",
        "128'shffffffffffffffffffffffffffffffff / 8'sd2",
        "1<<64",
        "2147483647+1",
        "2**3**2",
        "2**999999",
        "8'sh80 >>> 10",
        "(8'hff + 8'd1) + 9'b0",
        "8'hff + 8'd1",
        "4'shf + 8'h1",
        "8'sh80 >> 3",
        "~4'bz1x0",
        "4'bz001 ^~ 4'b100x",
        "$signed(8'hfe)",
        "$unsigned(-8'sd2)",
        "$clog2(256'h1 << 200)",
        "$bits(257'h1)",
        "$countones(8'b11xz0001)",
        "$isunknown(4'b1xz0)",
        "int'(4'bxz11)",
        "1'bx ? 4'bzz10 : 4'bzx11",
        "1'bx ? 4'bzz10 : 4'bzz10",
        "'1 & 8'hfe",
        "{2{2'b1z,2'b0x}}",
        "1 / 0",
        "4'bx100 == 4'b0010",
        "8'(511)",
        "^4'b0111",
        "~&4'b00xz",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    for a in "01xz".chars() {
        for b in "01xz".chars() {
            for op in ["&", "|", "^", "==", "!=", "===", "!==", "&&", "||"] {
                cases.push(format!("1'b{a} {op} 1'b{b}"));
            }
        }
    }
    // Exercise the same operators across word boundaries and asymmetric
    // operands. Slang independently checks all three result properties.
    for w in [
        1, 7, 8, 15, 16, 31, 32, 33, 63, 64, 65, 127, 128, 129, 255, 256,
    ] {
        for expr in [
            format!("({w}'h1 << {}) + {w}'d3", w - 1),
            format!("$signed({w}'h1 << {}) >>> 1", w - 1),
            format!("({w}'h1 << {}) / {w}'d3", w - 1),
            format!("{w}'hx & {w}'d5"),
            format!("{w}'hz | {w}'h1"),
            format!("1'bx ? {w}'h0 : {w}'h1"),
            format!("{{{w}'h1, {w}'hz}}"),
            format!("$countones(~{w}'h0)"),
        ] {
            cases.push(expr);
        }
    }
    let mut source = String::from("module diff;\n");
    for (i, s) in cases.iter().enumerate() {
        let v = eval(s);
        let w = v.width();
        let bits = v.binary_digits();
        let signed = u8::from(v.signed());
        writeln!(source, "localparam P{i} = {s};").unwrap();
        writeln!(
            source,
            "if ($bits(P{i}) != {w} || P{i} !== {w}'b{bits} || (type(P{i})'('1) < 0) != {signed}) \
            $error(\"case {i} failed for {s}\");"
        )
        .unwrap();
    }
    source.push_str("endmodule\n");
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("diff.sv");
    std::fs::write(&input, source).unwrap();
    let compiler = std::env::var_os("ONE_HDL_SLANG").unwrap_or_else(|| "slang".into());
    let out = Command::new(compiler)
        .arg(&input)
        .output()
        .expect("cannot run Slang");
    assert!(
        out.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    println!("Slang matched {} cases", cases.len());
}
