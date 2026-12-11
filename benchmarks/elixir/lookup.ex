defmodule Bench.Lookup do
  # Port of benchmarks/flux/lookup.flx.
  def main(args \\ []) do
    n =
      case args do
        [size | _] -> String.to_integer(size)
        [] -> 1000
      end

    IO.puts("#{run(n, range(1, 1_000_000, []), 0)}")
  end

  defp range(lo, hi, acc) when hi < lo, do: acc
  defp range(lo, hi, acc), do: range(lo, hi - 1, [hi | acc])

  defp lookup([x | xx], pred) do
    if pred.(x), do: {:some, x}, else: lookup(xx, pred)
  end

  defp lookup([], _), do: :none

  defp run(0, _, found), do: found

  defp run(i, xs, found) do
    case lookup(xs, fn x -> x + i == 0 end) do
      {:some, _} -> run(i - 1, xs, found + 1)
      :none -> run(i - 1, xs, found)
    end
  end
end
