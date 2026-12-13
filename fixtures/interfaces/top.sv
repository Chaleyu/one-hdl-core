module top #(parameter N = 4) (input logic [N*2-1:0] data, output logic [7:0] result);
    Bridge #(.WIDTH(N*2)) u_bridge(.D(data), .Q(result));
endmodule
