module lane #(parameter int WIDTH = 8) ();
    localparam int ADDR = $clog2(WIDTH);
    logic [WIDTH-1:0] data;
    typedef struct packed { logic [WIDTH-1:0] payload; bit valid; } packet_t;
    packet_t packet;
    function automatic logic pick(input logic data);
        return data;
    endfunction
    if (WIDTH > 4) begin : large_width
        sink #(.N(WIDTH)) high();
    end else begin : small_width
        sink #(.N(WIDTH)) low();
    end
endmodule

module sink #(parameter int N = 1) ();
    logic [N-1:0] word_data;
endmodule
