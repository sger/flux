defmodule Bench.Pyth do
  # Port of benchmarks/flux/pyth.flx.
  def main(args \\ []) do
    n =
      case args do
        [size | _] -> String.to_integer(size)
        [] -> 4000
      end

    IO.puts("#{pyth(n)}")
  end

  defp fold_int(lo, hi, acc, _) when lo > hi, do: acc
  defp fold_int(lo, hi, acc, f), do: fold_int(lo + 1, hi, f.(lo, acc), f)

  defp fold_while(lo, hi, acc, _) when lo > hi, do: acc

  defp fold_while(lo, hi, acc, f) do
    case f.(lo, acc) do
      {:some, next} -> fold_while(lo + 1, hi, next, f)
      :none -> acc
    end
  end

  defp pyth(n) do
    fold_int(1, div(n, 3), 0, fn x, xcount ->
      xx = x * x

      fold_int(x + 1, div(n, 2), xcount, fn y, ycount ->
        yy = y * y

        fold_while(y + 1, div(n, 2), ycount, fn z, zcount ->
          zz = z * z

          cond do
            xx + yy == zz -> {:some, zcount + 1}
            xx + yy >= zz and x + y + z <= n -> {:some, zcount}
            true -> :none
          end
        end)
      end)
    end)
  end
end
