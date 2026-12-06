defmodule Bench.RecTak do
  # Port of benchmarks/flux/rec_tak_direct.flx: sandmark's rec_seq_tak.
  def main(args \\ []) do
    n =
      case args do
        [size | _] -> String.to_integer(size)
        [] -> 40
      end

    IO.puts("#{tak(n, 20, 11)}")
  end

  defp tak(x, y, z) when y < x,
    do: tak(tak(x - 1, y, z), tak(y - 1, z, x), tak(z - 1, x, y))

  defp tak(_x, _y, z), do: z
end
