package demo

import spinal.core._

class Counter(width: Int = 8) extends Component {
  val io = new Bundle {
    val enable = in Bool()
    val count  = out UInt(width bits)
  }

  val count = Reg(UInt(width bits)) init(0)
  when(io.enable) {
    count := count + 1
  }
  io.count := count
}
