// Focused fixture for named and compressed CIRCT locations.
module Counter( // Counter.scala:9:7
  input clock,
  input io_enable, // Counter.scala:10:14
  output [7:0] io_count // Counter.scala:10:14
);
  reg [7:0] count; // Counter.scala:15:22
  always @(posedge clock)
    if (io_enable)
      count <= count + 8'h1; // Counter.scala:15:22, :17:20
  assign io_count = count; // Counter.scala:19:12
endmodule
