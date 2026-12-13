// Generator : SpinalHDL v1.15.1    git head : 29acb00d94a438b959655fc7db981ac734c2d27c
// Component : Top

`timescale 1ns/1ps

module Top (
  input  wire          io_enable,
  output wire [7:0]    io_total,
  input  wire          clk,
  input  wire          reset
);

  wire                second_io_enable;
  wire       [7:0]    first_io_count;
  wire       [7:0]    second_io_count;

  Counter first (
    .io_enable (io_enable          ), //i
    .io_count  (first_io_count[7:0]), //o
    .clk       (clk                ), //i
    .reset     (reset              )  //i
  );
  Counter second (
    .io_enable (second_io_enable    ), //i
    .io_count  (second_io_count[7:0]), //o
    .clk       (clk                 ), //i
    .reset     (reset               )  //i
  );
  assign second_io_enable = first_io_count[7]; // @ Top.scala l13
  assign io_total = second_io_count; // @ Top.scala l14

endmodule

//Counter_1 replaced by Counter

module Counter (
  input  wire          io_enable,
  output wire [7:0]    io_count,
  input  wire          clk,
  input  wire          reset
);

  reg        [7:0]    count;

  assign io_count = count; // @ Counter.scala l15
  always @(posedge clk or posedge reset) begin
    if(reset) begin
      count <= 8'h0; // @ Data.scala l435
    end else begin
      if(io_enable) begin
        count <= (count + 8'h01); // @ Counter.scala l13
      end
    end
  end


endmodule
