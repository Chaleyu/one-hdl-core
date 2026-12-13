module top(input logic [3:0] src, output logic [3:0] dst);
    wire [3:0] mid;
    leaf first(.din(src), .dout(mid));
    leaf second(mid, dst);
    for (genvar i = 0; i < 2; ++i) begin : taps
        leaf probe(.din(mid), .dout());
    end
endmodule
