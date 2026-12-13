library ieee;
use ieee.std_logic_1164.all;
entity Bridge is
    generic (WIDTH : positive := 4);
    port (d : in std_logic_vector(WIDTH-1 downto 0);
          q : out std_logic_vector(WIDTH-1 downto 0));
end entity;

architecture rtl of Bridge is
    component leaf is
        generic (W : positive := 2);
        port (din : in std_logic_vector(W-1 downto 0);
              dout : out std_logic_vector(W-1 downto 0));
    end component;
begin
    u_leaf : leaf generic map (W => WIDTH) port map (din => d, dout => q);
end architecture;
