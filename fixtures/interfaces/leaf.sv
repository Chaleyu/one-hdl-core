module leaf #(parameter int W = 8) (input logic [W-1:0] din, output logic [W-1:0] dout);
    assign dout = din;
endmodule
