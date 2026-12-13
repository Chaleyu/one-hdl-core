library ieee;
use ieee.std_logic_1164.all;
use ieee.numeric_std.all;

entity Top is
  port (clk, reset_n : in std_logic;
        result : out unsigned(7 downto 0));
end Top;

architecture structural of Top is
begin
  u_counter : entity work.COUNTER(rtl)
    generic map (width => 8)
    port map (clk => clk, rst_n => reset_n, count => result);
end structural;
