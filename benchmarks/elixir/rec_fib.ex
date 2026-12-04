defmodule Bench.RecFib do
  # Port of benchmarks/flux/rec_fib_direct.flx: sandmark's rec_seq_fib.
  def main(args \\ []) do
    n =
      case args do
        [size | _] -> String.to_integer(size)
        [] -> 40
      end

    IO.puts("#{fib(n)}")
  end

  defp fib(n) when n < 2, do: n
  defp fib(n), do: fib(n - 1) + fib(n - 2)
end
