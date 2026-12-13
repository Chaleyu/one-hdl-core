module chip(output wire [settings::WIDTH-1:0] q);
  `include "defs.svh"
  leaf u_leaf(.d(VALUE), .q(q));
endmodule
