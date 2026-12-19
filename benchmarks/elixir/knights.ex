defmodule Bench.Knights do
  # Port of benchmarks/flux/knights.flx: Warnsdorff knight's tours of an 8 x 8
  # board, with the visited squares kept in a list.
  def main(args \\ []) do
    n =
      case args do
        [size | _] -> String.to_integer(size)
        [] -> 10
      end

    IO.puts("#{run(n, 0)}")
  end

  @moves [
    {:move, 1, 2},
    {:move, 2, 1},
    {:move, 2, -1},
    {:move, 1, -2},
    {:move, -1, -2},
    {:move, -2, -1},
    {:move, -2, 1},
    {:move, -1, 2}
  ]

  defp member(_x, []), do: false
  defp member(x, [y | ys]), do: x == y or member(x, ys)

  defp free(r, c, n, path) do
    r >= 0 and r < n and c >= 0 and c < n and not member(r * n + c, path)
  end

  defp degree(_r, _c, _n, _path, [], acc), do: acc

  defp degree(r, c, n, path, [{:move, dr, dc} | rest], acc) do
    degree(r, c, n, path, rest, if(free(r + dr, c + dc, n, path), do: acc + 1, else: acc))
  end

  # The free square with the fewest onward moves, or -1 if there is none.
  defp best(_r, _c, _n, _path, [], sq, _deg), do: sq

  defp best(r, c, n, path, [{:move, dr, dc} | rest], sq, deg) do
    if free(r + dr, c + dc, n, path) do
      cand = (r + dr) * n + c + dc
      pick(r, c, n, path, rest, sq, deg, cand, degree(r + dr, c + dc, n, path, @moves, 0))
    else
      best(r, c, n, path, rest, sq, deg)
    end
  end

  defp pick(r, c, n, path, ms, sq, deg, cand, d) do
    if d < deg, do: best(r, c, n, path, ms, cand, d), else: best(r, c, n, path, ms, sq, deg)
  end

  defp tour(sq, n, path) do
    next = best(div(sq, n), rem(sq, n), n, path, @moves, -1, 9)
    if next < 0, do: path, else: tour(next, n, [next | path])
  end

  defp hash([], acc), do: acc
  defp hash([sq | rest], acc), do: hash(rest, rem(acc * 67 + sq + 1, 1_000_000_007))

  defp run(0, acc), do: acc

  defp run(i, acc) do
    start = rem(i, 64)
    run(i - 1, rem(acc + hash(tour(start, 8, [start]), 0), 1_000_000_007))
  end
end
