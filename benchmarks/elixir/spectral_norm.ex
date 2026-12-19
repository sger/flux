defmodule Bench.SpectralNorm do
  @moduledoc """
  Port of benchmarks/flux/spectral_norm.flx (after the Benchmarks Game's
  spectral-norm): ten rounds of the power method on A^T A, printing
  round(norm * 1e9). Vectors are lists walked in index order; the Flux
  program's Float copies of the indices are the integers converted.
  """

  def main(args \\ []) do
    n =
      case args do
        [size | _] -> String.to_integer(size)
        [] -> 100
      end

    IO.puts("#{round(power(List.duplicate(1.0, n), 10, n) * 1.0e9)}")
  end

  defp a(fi, fj), do: 1.0 / ((fi + fj) * (fi + fj + 1.0) / 2.0 + fi + 1.0)

  # sum over j of A(i, j) * u[j]
  defp row([], _fi, _j, sum), do: sum
  defp row([x | u], fi, j, sum), do: row(u, fi, j + 1, sum + a(fi, :erlang.float(j)) * x)

  # sum over j of A(j, i) * u[j]
  defp col([], _fi, _j, sum), do: sum
  defp col([x | u], fi, j, sum), do: col(u, fi, j + 1, sum + a(:erlang.float(j), fi) * x)

  defp times(_u, n, n, acc), do: :lists.reverse(acc)
  defp times(u, i, n, acc), do: times(u, i + 1, n, [row(u, :erlang.float(i), 0, 0.0) | acc])

  defp times_t(_u, n, n, acc), do: :lists.reverse(acc)
  defp times_t(u, i, n, acc), do: times_t(u, i + 1, n, [col(u, :erlang.float(i), 0, 0.0) | acc])

  defp times_at_a(u, n), do: times_t(times(u, 0, n, []), 0, n, [])

  defp dot([], [], sum), do: sum
  defp dot([x | u], [y | v], sum), do: dot(u, v, sum + x * y)

  defp power(u, round, n) do
    v = times_at_a(u, n)
    u2 = times_at_a(v, n)

    if round == 1 do
      :math.sqrt(dot(u2, v, 0.0) / dot(v, v, 0.0))
    else
      power(u2, round - 1, n)
    end
  end
end
