defmodule Bench.RecSudan do
  # Port of benchmarks/flux/rec_sudan_direct.flx: sandmark's rec_seq_sudan.
  def main(args \\ []) do
    n =
      case args do
        [size | _] -> String.to_integer(size)
        [] -> 10_000_000
      end

    IO.puts("#{repeat(n, 0)}")
  end

  defp repeat(0, last), do: last
  defp repeat(k, _last), do: repeat(k - 1, sudan(2, 2, 2))

  defp sudan(0, x, y), do: x + y
  defp sudan(_n, x, 0), do: x

  defp sudan(n, x, y) do
    inner = sudan(n, x, y - 1)
    sudan(n - 1, inner, inner + y)
  end
end
