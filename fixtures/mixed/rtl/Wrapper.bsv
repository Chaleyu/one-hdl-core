package Wrapper;
import "BVI" leaf = module mkLeaf(Empty);
    default_clock clk(clk);
    default_reset no_reset;
endmodule

(* synthesize *)
module mkWrapper(Empty);
    Empty child <- mkLeaf();
endmodule
endpackage
