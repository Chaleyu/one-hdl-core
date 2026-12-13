entity Probe is
    generic (W : positive := 4);
    port (
        clk : in bit;
        ready : out bit;
        a : in bit_vector(W-1 downto 0)
    );
end entity;
architecture rtl of Probe is
begin
    ready <= clk;
end architecture;
