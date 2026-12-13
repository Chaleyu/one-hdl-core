`include "defs.svh"
module top;
    typedef struct packed {
        logic [3:0] code;
        logic valid;
    } elem_t;
    typedef struct packed {
        elem_t header;
        logic ready, last;
    } packet_t;
    packet_t packet;
    packet_t other;
    /*🚀*/ wire [2:0] `FIELD(bus,);
    assign bus3 = packet.header.code;
    string label_text = `LABEL(bus3);
endmodule
