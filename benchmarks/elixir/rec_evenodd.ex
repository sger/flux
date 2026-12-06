defmodule Bench.RecEvenodd do
  # Port of benchmarks/flux/rec_evenodd_direct.flx: sandmark's rec_seq_evenodd.
  def main(args \\ []) do
    n =
      case args do
        [size | _] -> String.to_integer(size)
        [] -> 500_000_000
      end

    IO.puts("#{even(n) and not odd(n)}")
  end

  defp even(0), do: true
  defp even(n), do: odd(n - 1)

  defp odd(0), do: false
  defp odd(n), do: even(n - 1)
end
