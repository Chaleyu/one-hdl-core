module top(input logic clk);
    Bridge u_bridge(.clk(clk));
    mkWrapper u_wrapper();
endmodule
