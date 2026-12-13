module leaf; endmodule
module rec #(parameter int N=2);
  if (N>0) begin : down
    rec #(.N(N-1)) next_rec();
  end else begin : stop
    leaf u[2:1]();
  end
endmodule
module top;
  rec r();
  for (genvar i=1;i<=2;i++) begin
    leaf probe();
  end
  if (1) begin leaf extra(); end
endmodule
