module top;
  localparam BIG = 128'h1 << 100;
  localparam WIDTH = $clog2(BIG);
  localparam MASK = 8'bxz001011;
  localparam SAFE = MASK & 8'h0f;
  localparam logic [127:0] WIDE = 1 << 100;
  function automatic int twice(input int x); return x*2; endfunction
  localparam F = twice(5);
  localparam WIDE_N = $clog2(WIDE);
  localparam logic [15:0] FULL = '1;
  localparam REDUCED = &FULL;
  localparam bit [7:0] CLEAN = MASK;
  if ((MASK === 8'bxz001011) && BIG[100]) begin : chosen
    child #(.P(BIG),.MASK(MASK)) u();
  end
endmodule
module child #(parameter logic [127:0] P='0, parameter logic [7:0] MASK='0);
  localparam N = $clog2(P);
  localparam M = $isunknown(MASK);
  logic [N-1:0] bus_data;
endmodule
