defmodule Bench.Hamming do
  # Port of benchmarks/flux/hamming.flx. 10^17 is below 2^59, where the
  # BEAM's integers stop being machine words.
  def main(args \\ []) do
    n =
      case args do
        [size | _] -> String.to_integer(size)
        [] -> 100
      end

    IO.puts("#{run(n, 0)}")
  end

  defp merge([x | xt], [y | _] = ys) when x <= y, do: [x | merge(xt, ys)]
  defp merge([_ | _] = xs, [y | yt]), do: [y | merge(xs, yt)]
  defp merge(xs, []), do: xs
  defp merge([], ys), do: ys

  # The elements of xs times p that stay within the limit.
  defp scale([x | xt], p, limit) when x <= div(limit, p), do: [x * p | scale(xt, p, limit)]
  defp scale(_, _, _), do: []

  # xs, and every product of an element with a power of p.
  defp close([], _, _), do: []
  defp close(xs, p, limit), do: merge(xs, close(scale(xs, p, limit), p, limit))

  defp hamming(limit) do
    [1] |> close(2, limit) |> close(3, limit) |> close(5, limit)
  end

  defp sum_mod([x | xt], acc), do: sum_mod(xt, rem(acc * 31 + x, 1_000_000_007))
  defp sum_mod([], acc), do: acc

  defp run(0, acc), do: acc

  defp run(i, acc) do
    sum = sum_mod(hamming(100_000_000_000_000_000 - i), 0)
    run(i - 1, rem(acc + sum, 1_000_000_007))
  end
end
