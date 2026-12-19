defmodule Bench.FannkuchRedux do
  @moduledoc """
  Port of benchmarks/flux/fannkuch_redux.flx (after the Benchmarks Game's
  fannkuch-redux). Prints the checksum and the most flips. The permutation and
  the counters are tuples updated with put_elem; the flips reverse a copy of
  the permutation, as Flux's do. As in the Flux program, the counters start as
  the identity and are reset before each permutation.
  """

  def main(args \\ []) do
    n =
      case args do
        [size | _] -> String.to_integer(size)
        [] -> 7
      end

    ids = List.to_tuple(Enum.to_list(0..(n - 1)))
    {sum, best} = run(ids, ids, n, n, false, 0, 0)
    IO.puts("#{sum}")
    IO.puts("#{best}")
  end

  # Reverses xs[i..j], both ends included.
  defp reverse(xs, i, j) when i < j do
    a = elem(xs, i)
    b = elem(xs, j)
    reverse(put_elem(put_elem(xs, i, b), j, a), i + 1, j - 1)
  end

  defp reverse(xs, _i, _j), do: xs

  defp flips(perm, n) do
    case elem(perm, 0) do
      0 -> n
      k -> flips(reverse(perm, 0, k), n + 1)
    end
  end

  # count[i] = i + 1 for i < r - 1.
  defp reset(count, 1), do: count
  defp reset(count, r), do: reset(put_elem(count, r - 1, r), r - 1)

  # Moves perm[0] to position r, shifting perm[1..r] down by one.
  defp rotate(perm, i, r, first) when i < r do
    rotate(put_elem(perm, i, elem(perm, i + 1)), i + 1, r, first)
  end

  defp rotate(perm, _i, r, first), do: put_elem(perm, r, first)

  defp advance(_perm, _count, n, n), do: :done

  defp advance(perm, count, r, n) do
    rotated = rotate(perm, 0, r, elem(perm, 0))
    left = elem(count, r) - 1
    count2 = put_elem(count, r, left)

    if left > 0 do
      {:next, rotated, count2, r}
    else
      advance(rotated, count2, r + 1, n)
    end
  end

  defp run(perm, count, r, n, odd, checksum, most) do
    count2 = reset(count, r)
    f = flips(perm, 0)
    sum = if odd, do: checksum - f, else: checksum + f
    best = if f > most, do: f, else: most

    case advance(perm, count2, 1, n) do
      :done -> {sum, best}
      {:next, p, c, r2} -> run(p, c, r2, n, not odd, sum, best)
    end
  end
end
