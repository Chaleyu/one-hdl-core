entity consumer is end;
architecture rtl of consumer is
    type packet is record
        d : bit_vector(2 downto 0);
        flag : bit;
    end record;
    signal v : packet;
    signal enabled : boolean;
    signal x, y, z : integer;
    function pick(a : integer) return integer is
    begin return a; end;
    function pick(a : boolean) return integer is
    begin return boolean'pos(a); end;
begin
    x <= pick(true);
    y <= pick(1);
    z <= pick(enabled);
    v.flag <= v.d(0);
end;
