package Probe;
interface Counter;
    method Bit#(8) read();
endinterface
(* synthesize *)
module mkProbe(Counter);
    Reg#(Bit#(8)) x <- mkReg(0);
    rule tick;
        x <= x + 1;
    endrule
    method Bit#(8) read();
        return x;
    endmethod
endmodule
endpackage
