//> using scala "2.13.18"
//> using dep "org.chipsalliance::chisel:7.17.0"
//> using plugin "org.chipsalliance:::chisel-plugin:7.17.0"
//> using option "-language:reflectiveCalls"

import chisel3._
import circt.stage.ChiselStage

class Counter(width: Int = 8) extends Module {
  val io = IO(new Bundle {
    val enable = Input(Bool())
    val count = Output(UInt(width.W))
  })

  val count = RegInit(0.U(width.W))
  when(io.enable) {
    count := count + 1.U
  }
  io.count := count
}

object EmitCounter extends App {
  ChiselStage.emitSystemVerilogFile(new Counter(), args)
}
