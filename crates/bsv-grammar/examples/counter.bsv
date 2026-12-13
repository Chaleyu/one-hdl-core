package Counter;

interface CounterIfc;
  method Action incr();
  method UInt#(8) value();
endinterface

module mkCounter(CounterIfc);
  Reg#(UInt#(8)) count <- mkReg(0);
  method Action incr() if (count < 255);
    count <= count + 1;
  endmethod
  method UInt#(8) value();
    return count;
  endmethod
endmodule

endpackage
