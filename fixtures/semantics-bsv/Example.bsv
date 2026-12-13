package Example;
module mkExample(Empty);
    Bit#(8) value = 4;
    rule show;
        Bit#(4) value = 2;
        $display("%d", value);
    endrule
endmodule
endpackage
