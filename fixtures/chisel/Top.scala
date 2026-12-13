import chisel3.*

class Top extends Module:
  val counter = Module(new Counter(8))
  val another = Module(new Counter(4))
  val data = IO(Output(UInt(8.W)))
  counter.io.enable := true.B
  another.io.enable := false.B
  data := counter.io.count
