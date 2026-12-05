defmodule Bench.RecMotzkin do
  # Port of benchmarks/flux/rec_motzkin_direct.flx: sandmark's rec_seq_motzkin.
  def main(args \\ []) do
    n =
      case args do
        [size | _] -> String.to_integer(size)
        [] -> 21
      end

    IO.puts("#{motz(n)}")
  end

  defp sum(_f, i, stop, acc) when i > stop, do: acc
  defp sum(f, i, stop, acc), do: sum(f, i + 1, stop, acc + f.(i))

  defp motz(n) when n <= 1, do: 1

  defp motz(n) do
    limit = n - 2
    product = fn i -> motz(i) * motz(limit - i) end
    motz(n - 1) + sum(product, 0, limit, 0)
  end
end
