package demo

import spinal.core._

class Top extends Component {
  val io = new Bundle {
    val enable = in Bool()
    val total = out UInt(8 bits)
  }
  val first = new Counter(8)
  val second = new Counter(8)
  first.io.enable := io.enable
  second.io.enable := first.io.count.msb
  io.total := second.io.count
}
