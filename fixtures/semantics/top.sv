`include "width.svh"
module top;
    import bus_types::*;
    octet_t octet;
    logic [15:0] wide;
    assign octet = wide;
`ifdef ENABLE_LANES
    for (genvar i = 0; i < `LANES; i++) begin : lanes
        lane #(.WIDTH(`SCALE(BASE, (i+1)))) u_lane();
    end
`else
    lane #(.WIDTH(1)) fallback();
`endif
endmodule
