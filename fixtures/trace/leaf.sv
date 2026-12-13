module leaf #(parameter int W = 4) (
    input logic [W-1:0] din,
    output logic [W-1:0] dout
);
    wire [W-1:0] link;
    assign link = din;
    assign dout = link;
    function automatic logic pick(input logic link);
        return link;
    endfunction
endmodule
