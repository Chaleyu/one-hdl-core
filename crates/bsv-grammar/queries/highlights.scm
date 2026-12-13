; Keywords
[
  "package" "endpackage" "module" "endmodule" "interface" "endinterface"
  "typeclass" "endtypeclass" "instance" "endinstance"
  "import" "export" "typedef" "function" "endfunction"
  "method" "endmethod" "rule" "endrule"
  "if" "else" "case" "endcase" "default" "for" "while" "begin" "end"
  "return" "let" "parameter"
] @keyword

[(number) (string) (char) (boolean)] @constant
[(system_identifier)] @function.builtin
[(identifier)] @variable
(type_name (identifier) @type)
[
  "bit" "int" "Integer" "Bool" "String" "void"
  "Action" "ActionValue" "UInt" "Int" "Bit" "Reg" "Wire"
  "Vector" "Maybe" "Tuple2"
] @type.builtin
(type_name) @type
(type_application (type_name) @type)
(call_expression (identifier) @function.call)
(method_call_expression method: (identifier) @function.method)
(field_expression field: (identifier) @property)
(static_expression member: (identifier) @property)
(line_comment) @comment
(block_comment) @comment

[
  "=" "<=" "<-" "==" "!=" "<" ">" "<=" ">="
  "+" "-" "*" "/" "%" "&&" "||" "!" "~" "&" "|" "^"
] @operator
