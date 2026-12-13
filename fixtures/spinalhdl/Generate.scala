//> using scala "2.13.18"
//> using dep "com.github.spinalhdl::spinalhdl-core:1.15.1"
//> using plugin "com.github.spinalhdl::spinalhdl-idsl-plugin:1.15.1"
package demo

import spinal.core._

object Generate extends App {
  SpinalConfig(targetDirectory = "rtl").withLineComment.generateVerilog(new Top)
}
