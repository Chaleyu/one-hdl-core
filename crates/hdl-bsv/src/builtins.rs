pub(crate) fn keyword_docs(word: &str) -> Option<&'static str> {
    match word {
        "package" | "endpackage" => {
            Some("BSV package declaration. A package groups types, functions and modules.")
        }
        "module" | "endmodule" => {
            Some("BSV module: a hardware module with an interface and rules/methods.")
        }
        "interface" | "endinterface" => {
            Some("BSV interface: a collection of methods exposed by a module.")
        }
        "method" | "endmethod" => Some("BSV method definition or interface method declaration."),
        "rule" | "endrule" => Some("BSV rule: an atomic state transition guarded by a condition."),
        "typeclass" | "endtypeclass" => Some("BSV typeclass declaration."),
        "instance" | "endinstance" => Some("BSV typeclass instance."),
        "typedef" => Some("BSV type synonym declaration."),
        "function" | "endfunction" => Some("BSV function."),
        "if" | "else" => Some("BSV conditional statement."),
        "case" | "endcase" => Some("BSV case statement."),
        "for" | "while" => Some("BSV loop statement."),
        "begin" | "end" => Some("BSV begin/end block."),
        "return" => Some("Return from a BSV function or method."),
        "let" => Some("Local binding."),
        "parameter" => Some("Module parameter or type parameter."),
        "UInt" | "Int" | "Bit" | "Integer" => Some("BSV numeric type."),
        "Action" => Some("BSV Action type: a method with no return value."),
        "ActionValue" => {
            Some("BSV ActionValue#(t): a method returning a value and performing an action.")
        }
        "Reg" | "Wire" => Some("BSV state element type."),
        "Bool" => Some("BSV boolean type."),
        "String" => Some("BSV string type."),
        "void" => Some("No return value."),
        _ => None,
    }
}

pub(crate) const KEYWORDS: &[&str] = &[
    "package",
    "endpackage",
    "module",
    "endmodule",
    "interface",
    "endinterface",
    "typeclass",
    "endtypeclass",
    "instance",
    "endinstance",
    "import",
    "export",
    "typedef",
    "function",
    "endfunction",
    "method",
    "endmethod",
    "rule",
    "endrule",
    "if",
    "else",
    "case",
    "endcase",
    "default",
    "for",
    "while",
    "begin",
    "end",
    "return",
    "let",
    "parameter",
];

pub(crate) const TYPES: &[&str] = &[
    "bit",
    "int",
    "Integer",
    "Bool",
    "String",
    "void",
    "Action",
    "ActionValue",
    "UInt",
    "Int",
    "Bit",
    "Reg",
    "Wire",
    "Vector",
    "Maybe",
    "Tuple2",
];
