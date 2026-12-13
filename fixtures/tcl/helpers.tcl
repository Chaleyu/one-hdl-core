proc add_design {path {top top}} {
    read_verilog -sv $path
    synth_design -top $top
}
