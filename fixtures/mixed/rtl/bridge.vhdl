library util;
use util.defs.all;
entity Bridge is
    port (clk : in bit);
end entity;

architecture rtl of Bridge is
    component leaf is
        port (clk : in bit);
    end component;
begin
    u_leaf : leaf port map (clk => clk);
end architecture;
