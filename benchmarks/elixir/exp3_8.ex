defmodule Bench.Exp38 do
  # Port of benchmarks/flux/exp3_8.flx: 3^8 in Peano naturals, n times.
  # Z is :z and S(p) is {:s, p}.
  def main(args \\ []) do
    n =
      case args do
        [size | _] -> String.to_integer(size)
        [] -> 100
      end

    IO.puts("#{run(n, 0)}")
  end

  defp add(:z, y), do: y
  defp add({:s, p}, y), do: {:s, add(p, y)}

  # x * y + acc
  defp mul(_x, :z, acc), do: acc
  defp mul(x, {:s, p}, acc), do: mul(x, p, add(x, acc))

  # x ^ y * acc
  defp pow(_x, :z, acc), do: acc
  defp pow(x, {:s, p}, acc), do: pow(x, p, mul(x, acc, :z))

  defp from_int(n) when n < 1, do: :z
  defp from_int(n), do: {:s, from_int(n - 1)}

  defp to_int(:z, acc), do: acc
  defp to_int({:s, p}, acc), do: to_int(p, acc + 1)

  defp run(0, acc), do: acc

  defp run(i, acc) do
    n = pow(from_int(3), from_int(8), from_int(1 + rem(i, 2)))
    run(i - 1, rem(acc + to_int(n, 0), 1_000_000_007))
  end
end
