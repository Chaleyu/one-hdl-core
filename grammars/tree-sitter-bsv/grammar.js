module.exports = grammar({
  name: 'bsv',

  extras: $ => [
    /\s/,
    $.line_comment,
    $.block_comment,
  ],

  word: $ => $.identifier,

  conflicts: $ => [
    [$._type, $.type_application],
    [$._expression, $.type_name],
    [$.method_declaration],
  ],

  rules: {
    source_file: $ => repeat($._item),

    _item: $ => choice(
      $.package_declaration,
      $.module_declaration,
      $.interface_declaration,
      $.typeclass_declaration,
      $.typeclass_instance_declaration,
      $.import_declaration,
      $.export_declaration,
      $.typedef_declaration,
      $.function_declaration,
      $.method_declaration,
      $.rule_declaration,
      $.var_declaration,
      $.let_declaration,
      $._statement,
    ),

    package_declaration: $ => seq(
      'package', field('name', $.identifier), ';',
      repeat($._item),
      'endpackage',
      optional(seq(':', field('package_name', $.identifier))),
    ),

    module_declaration: $ => seq(
      choice(
        seq(optional($.synthesize_attribute), $._module_header, repeat($._item)),
        seq($.bvi_import, $._module_header, repeat($.bvi_clock_declaration)),
      ),
      'endmodule',
      optional(seq(':', field('module_name', $.identifier))),
    ),

    _module_header: $ => seq(
      'module', field('name', $.identifier),
      optional($.module_parameters),
      optional($.port_list), ';',
    ),
    synthesize_attribute: $ => seq('(*', 'synthesize', '*)'),
    bvi_import: $ => seq('import', '"BVI"', optional(seq(field('foreign', $.identifier), '='))),
    bvi_clock_declaration: $ => seq(
      choice('default_clock', 'default_reset'), $.identifier,
      optional(seq('(', $.identifier, ')')), ';',
    ),

    interface_declaration: $ => seq(
      'interface', field('name', $.identifier),
      optional($.module_parameters), ';',
      repeat($._item),
      'endinterface',
      optional(seq(':', field('interface_name', $.identifier))),
    ),

    typeclass_declaration: $ => seq(
      'typeclass', field('name', $.identifier),
      optional($.type_parameters),
      optional(seq('provos', '(', repeat(seq($.type, ',')), ')')),
      ';', repeat($._item), 'endtypeclass',
    ),

    typeclass_instance_declaration: $ => seq(
      'instance', field('name', $.identifier),
      optional($.type_parameters), ';',
      repeat($._item), 'endinstance',
    ),

    import_declaration: $ => seq('import', $.identifier, optional(seq('::', '*')), ';'),
    export_declaration: $ => seq('export', $.identifier, optional(seq('::', '*')), ';'),

    typedef_declaration: $ => seq(
      'typedef', field('name', $.identifier),
      optional($.type_parameters),
      '=', $.type, ';',
    ),

    var_declaration: $ => seq(
      $.type, field('name', $.identifier),
      optional(seq(field('binding', choice('=', '<-')), field('value', $._expression))),
      ';',
    ),
    let_declaration: $ => seq(
      'let', field('name', $.identifier), optional(seq(':', $.type)),
      field('binding', choice('=', '<-')), field('value', $._expression), ';',
    ),

    function_declaration: $ => seq(
      'function', $.type, field('name', $.identifier),
      $.parameter_list, ';',
      repeat($._item), 'endfunction',
    ),

    method_declaration: $ => seq(
      'method', $.type, field('name', $.identifier),
      optional($.parameter_list),
      optional(seq('if', $._expression)), ';',
      optional(seq(repeat($._item), 'endmethod')),
    ),

    rule_declaration: $ => seq(
      'rule', field('name', $.identifier),
      optional($.parameter_list), optional(seq('if', $._expression)),
      ';', repeat($._item), 'endrule',
    ),

    module_parameters: $ => seq('#', '(', commaSep1(choice($.parameter, $.type_parameter)), ')'),
    type_parameters: $ => seq('#', '(', commaSep1($.type_parameter), ')'),
    type_parameter: $ => seq($.type, optional(field('name', $.identifier))),
    port_list: $ => seq('(', optional(commaSep1($.port)), ')'),
    port: $ => seq(
      optional('(*'),
      $.type,
      optional(field('name', $.identifier)),
    ),
    parameter_list: $ => seq('(', commaSep($.parameter), ')'),
    parameter: $ => seq(
      'parameter', $.type, field('name', $.identifier),
      optional(seq('=', $._expression)),
    ),

    _statement: $ => choice(
      $.begin_block,
      $.if_statement,
      $.case_statement,
      $.for_statement,
      $.while_statement,
      $.return_statement,
      $.assignment_statement,
      $.expression_statement,
    ),

    begin_block: $ => seq('begin', optional(seq(':', $.identifier)), repeat($._item), 'end'),
    if_statement: $ => prec.right(seq(
      'if', '(', $._expression, ')', $._item,
      optional(seq('else', $._item)),
    )),
    case_statement: $ => seq(
      'case', '(', $._expression, ')',
      repeat($.case_item), 'endcase',
    ),
    case_item: $ => seq(
      optional('default'), $._expression, ':', $._item,
    ),
    for_statement: $ => seq(
      'for', '(', optional($.assignment_statement), optional($._expression), ';', optional($._expression), ')', $._item,
    ),
    while_statement: $ => seq('while', '(', $._expression, ')', $._item),
    return_statement: $ => seq('return', optional($._expression), ';'),
    assignment_statement: $ => prec.right(seq(
      $._expression, choice('=', '<='), $._expression, ';',
    )),
    expression_statement: $ => seq($._expression, ';'),

    _expression: $ => choice(
      $.identifier,
      $.system_identifier,
      $.number,
      $.string,
      $.char,
      $.boolean,
      $.parenthesized_expression,
      $.unary_expression,
      $.binary_expression,
      $.ternary_expression,
      $.call_expression,
      $.method_call_expression,
      $.field_expression,
      $.index_expression,
      $.static_expression,
      $.concatenation_expression,
      $.cast_expression,
    ),

    parenthesized_expression: $ => seq('(', $._expression, ')'),
    unary_expression: $ => prec(11, seq(choice('!', '~', '-', '+', '&', '|', '^'), $._expression)),
    binary_expression: $ => choice(
      ...[
        ['||', 1], ['&&', 2], ['|', 3], ['^', 4], ['&', 5],
        ['==', 6], ['!=', 6], ['<', 7], ['>', 7], ['<=', 7], ['>=', 7],
        ['<<', 8], ['>>', 8], ['+', 9], ['-', 9], ['*', 10], ['/', 10], ['%', 10],
      ].map(([op, p]) => prec.left(p, seq($._expression, op, $._expression))),
    ),
    ternary_expression: $ => prec.right(0, seq($._expression, '?', $._expression, ':', $._expression)),
    call_expression: $ => prec(12, seq($._expression, $.argument_list)),
    method_call_expression: $ => prec(13, seq($._expression, '.', field('method', $.identifier), $.argument_list)),
    field_expression: $ => prec(12, seq($._expression, '.', field('field', $.identifier))),
    index_expression: $ => prec(12, seq($._expression, '[', $._expression, ']')),
    static_expression: $ => prec(12, seq($._expression, '::', field('member', $.identifier))),
    concatenation_expression: $ => seq('{', commaSep1($._expression), '}'),
    cast_expression: $ => prec(10, seq($._expression, "'", '(', $.type, ')')),
    argument_list: $ => seq('(', commaSep($._expression), ')'),

    _type: $ => choice(
      $.type_application,
      $.type_name,
    ),
    type: $ => $._type,
    type_name: $ => choice(
      $.identifier,
      'bit', 'int', 'Integer', 'Bool', 'String', 'void',
      'Action', 'ActionValue', 'UInt', 'Int', 'Bit', 'Reg', 'Wire',
      'Vector', 'Maybe', 'Tuple2',
    ),
    type_application: $ => prec(2, seq(
      $.type_name,
      '#', '(', commaSep1(choice($.type, $._expression)), ')',
    )),

    identifier: $ => /[a-zA-Z_][a-zA-Z0-9_$]*/,
    system_identifier: $ => /\$[a-zA-Z_][a-zA-Z0-9_$]*/,
    number: $ => token(choice(
      /[0-9][0-9_]*/,
      /'[sS]?[bBoOdDhH][0-9a-fA-F_xXzZ?]+/,
      /[0-9][0-9_]*\.[0-9][0-9_]*([eE][+-]?[0-9]+)?/,
    )),
    string: $ => /"([^"\\]|\\.)*"/,
    char: $ => /'([^'\\]|\\.)'/,
    boolean: $ => choice('True', 'False'),

    line_comment: $ => token(seq('//', /.*/)),
    block_comment: $ => token(seq('/*', /[^*]*\*+([^/*][^*]*\*+)*/, '/')),
  },
});

function commaSep(rule) {
  return optional(commaSep1(rule));
}

function commaSep1(rule) {
  return seq(rule, repeat(seq(',', rule)));
}
