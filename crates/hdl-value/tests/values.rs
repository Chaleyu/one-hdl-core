use hdl_value::{BitVector as V, Error, Logic, MAX_BITS};

fn v(s: &str) -> V {
    V::literal(s).unwrap()
}
#[test]
fn bounded_wide_values() {
    let n = v("256'h8000_0000_0000_0000_0000_0000_0000_0000");
    assert_eq!(n.to_i64(), None);
    assert_eq!(n.clog2().unwrap().to_i64(), Some(127));
    assert_eq!(n.binary("*", &n).unwrap().bit(254), Logic::One);
    assert_eq!(
        v("128'shffff_ffff_ffff_ffff_ffff_ffff_ffff_ffff").to_i64(),
        Some(-1)
    );
    assert_eq!(v("4'sh8").resize(8, false).unwrap().to_i64(), Some(248));
    assert_eq!(
        v("4'sh8").binary("+", &v("8'h1")).unwrap().to_i64(),
        Some(9)
    );
    assert_eq!(
        v("4'sh8").binary(">>>", &v("2")).unwrap().to_i64(),
        Some(-2)
    );
    assert_eq!(
        v("8'hff").binary("+", &v("8'b1")).unwrap().to_i64(),
        Some(0)
    );
    assert_eq!(v("1'b1").repeat(MAX_BITS).unwrap().width(), MAX_BITS);
    assert_eq!(v("2'h3").repeat(usize::MAX), Err(Error::Limit));
    for s in [
        "0'hf",
        "999999999'hf",
        "4'b2",
        "3'dxz",
        "1'",
        "'h",
        "'d+1",
        "1'ß",
    ] {
        assert!(V::literal(s).is_err(), "{s}");
    }
}
#[test]
fn truth_tables() {
    for (op, table) in [
        ("&", "000001xx0xxx0xxx"),
        ("|", "01xx1111x1xxx1xx"),
        ("^", "01xx10xxxxxxxxxx"),
        ("==", "10xx01xxxxxxxxxx"),
        ("===", "1000010000100001"),
        ("?:", "0xxxx1xxxxxxxxxz"),
    ] {
        let mut digits = String::new();
        for a in "01xz".chars() {
            for b in "01xz".chars() {
                let a = v(&format!("1'b{a}"));
                let b = v(&format!("1'b{b}"));
                let r = if op == "?:" {
                    a.merge(&b)
                } else {
                    a.binary(op, &b)
                };
                digits.push_str(&r.unwrap().binary_digits());
            }
        }
        assert_eq!(digits, table, "{op}");
    }
}
#[test]
fn unknowns_and_selection() {
    assert_eq!(v("8'bz10").binary_digits(), "zzzzzz10");
    assert_eq!(v("4'b1x0z").two_state().to_i64(), Some(8));
    assert_eq!(
        v("4'sbz10x").resize(6, true).unwrap().binary_digits(),
        "zzz10x"
    );
    assert_eq!(v("8'bz10").slice(6, 4).unwrap().binary_digits(), "xxzz");
    assert_eq!(
        V::concat(&[v("2'b?0"), v("2'bx1")])
            .unwrap()
            .repeat(2)
            .unwrap()
            .binary_digits(),
        "z0x1z0x1"
    );
    assert_eq!(
        v("4'bx100").binary("==", &v("4'b0010")).unwrap().to_i64(),
        Some(0)
    );
    assert_eq!(
        v("4'hx").binary("+", &v("4'h1")).unwrap().binary_digits(),
        "xxxx"
    );
    assert_eq!(
        v("4'h3").binary("/", &v("4'h0")).unwrap().binary_digits(),
        "xxxx"
    );
}

#[test]
fn small_unsigned_modular_arithmetic() {
    for width in 1..=5 {
        let mask = (1i64 << width) - 1;
        for x in 0..=mask {
            for y in 0..=mask {
                let a = V::from_int(x, width, false).unwrap();
                let b = V::from_int(y, width, false).unwrap();
                for (op, expected) in [
                    ("+", x + y),
                    ("-", x - y),
                    ("*", x * y),
                    ("<<", x << y),
                    (">>", x >> y),
                ] {
                    let result = a.binary(op, &b).unwrap();
                    assert_eq!(
                        result.to_i64(),
                        Some(expected & mask),
                        "{width} bits {x} {op} {y}"
                    );
                }
            }
        }
    }
}
