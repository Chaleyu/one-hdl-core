entity leaf is
    generic(W : positive);
end entity;
architecture body_rtl of leaf is begin end;

entity fabric is
    generic(COUNT : positive := 3);
end entity;
architecture rtl of fabric is
    constant LAST : integer := COUNT - 1;
    type payload is record
        flag : bit;
        data : bit_vector(7 downto 0);
    end record;
    signal bus_data : payload;
begin
    lanes : for i in 0 to LAST generate
        select_width : if i = 0 generate
            first : entity work.leaf generic map(W => 4);
        elsif i = 1 generate
            middle : entity work.leaf generic map(W => 8);
        else generate
            final_lane : entity work.leaf generic map(W => 16);
        end generate;
    end generate;
    config_sel : case COUNT generate
        when 1 | 2 => small : entity work.leaf generic map(W => 1);
        when others => big : entity work.leaf generic map(W => 2);
    end generate;
end architecture;
