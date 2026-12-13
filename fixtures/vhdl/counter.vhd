library ieee;
use ieee.std_logic_1164.all;
use ieee.numeric_std.all;

entity Counter is
  generic (WIDTH : positive := 8);
  port (
    clk, rst_n : in std_logic;
    count : out unsigned(WIDTH - 1 downto 0)
  );
end entity Counter;

architecture rtl of Counter is
  signal value : unsigned(WIDTH - 1 downto 0);
begin
  process (clk) is
  begin
    if rising_edge(clk) then
      if rst_n = '0' then
        value <= (others => '0');
      else
        value <= value + 1;
      end if;
    end if;
  end process;
  count <= value;
end architecture rtl;
