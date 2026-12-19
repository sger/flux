defmodule Bench.Constraints do
  # Port of benchmarks/flux/constraints.flx: nofib's five n-queens solvers
  # (bt, bm, bjbt, bjbt', fc) as strict searches. Asg(v, x) is {:asg, v, x},
  # Conflict is :unknown or {:known, cs}, and Res(cs, count) is {:res, cs, count}.
  def main(args \\ []) do
    n =
      case args do
        [size | _] -> String.to_integer(size)
        [] -> 10
      end

    IO.puts("#{run(n, 0)}")
  end

  defp abs_(x) when x < 0, do: -x
  defp abs_(x), do: x

  # Whether two queens don't attack each other.
  defp rel(i, m, j, k), do: m != k and abs_(i - j) != abs_(m - k)

  defp max_level([{:asg, v, _} | _]), do: v
  defp max_level(_), do: 0

  defp reverse([], acc), do: acc
  defp reverse([x | rest], acc), do: reverse(rest, [x | acc])

  # elem in the Flux program; Kernel.elem/2 takes the name here.
  defp elem_(_x, []), do: false
  defp elem_(x, [y | ys]), do: x == y or elem_(x, ys)

  defp append([], ys), do: ys
  defp append([x | rest], ys), do: [x | append(rest, ys)]

  # ys without the elements of xs.
  defp without([], _xs), do: []

  defp without([y | rest], xs) do
    if elem_(y, xs), do: without(rest, xs), else: [y | without(rest, xs)]
  end

  defp union(xs, ys), do: append(xs, without(ys, xs))

  defp is_conflict({:known, [_ | _]}), do: true
  defp is_conflict(_), do: false

  defp is_solution({:known, []}), do: true
  defp is_solution(_), do: false

  defp check_complete(s, n), do: if(max_level(s) == n, do: {:known, []}, else: :unknown)

  # The first earlier assignment, oldest first, that a conflicts with.
  defp first_conflict(_i, _m, []), do: []

  defp first_conflict(i, m, [{:asg, j, k} | rest]) do
    if rel(i, m, j, k), do: first_conflict(i, m, rest), else: [i, j]
  end

  defp bt_label([], _n), do: :unknown

  defp bt_label([{:asg, i, m} | rest] = s, n) do
    case first_conflict(i, m, reverse(rest, [])) do
      [] -> check_complete(s, n)
      c -> {:known, c}
    end
  end

  # Backtracking: the solutions below s, whose label is lab.
  defp bt(s, n, lab) do
    if max_level(s) == n do
      if is_solution(lab), do: 1, else: 0
    else
      bt_kids(s, n, 1, 0)
    end
  end

  defp bt_kids(_s, n, j, acc) when j > n, do: acc

  defp bt_kids(s, n, j, acc),
    do: bt_kids(s, n, j + 1, acc + bt_child([{:asg, max_level(s) + 1, j} | s], n))

  defp bt_child(c, n) do
    lab = bt_label(c, n)
    if is_conflict(lab), do: 0, else: bt(c, n, lab)
  end

  # The table of conflicts: a row per variable, an entry per value.
  defp unknowns(0), do: []
  defp unknowns(k), do: [:unknown | unknowns(k - 1)]

  defp empty_rows(0, _n), do: []
  defp empty_rows(k, n), do: [unknowns(n) | empty_rows(k - 1, n)]

  defp empty_table(n), do: [[] | empty_rows(n, n)]

  defp mark(:unknown, v, x, var, val) do
    if rel(v, x, var, val), do: :unknown, else: {:known, [v, var]}
  end

  defp mark(c, _v, _x, _var, _val), do: c

  defp fill_row(_v, _x, [], _var, _val), do: []

  defp fill_row(v, x, [c | rest], var, val),
    do: [mark(c, v, x, var, val) | fill_row(v, x, rest, var, val + 1)]

  defp fill_rows(_v, _x, [], _var), do: []

  defp fill_rows(v, x, [row | rest], var),
    do: [fill_row(v, x, row, var, 1) | fill_rows(v, x, rest, var + 1)]

  # The table for s's children.
  defp fill([], rows), do: rows
  defp fill([{:asg, v, x} | _], rows), do: fill_rows(v, x, rows, v + 1)

  defp tail([_ | rest]), do: rest
  defp tail(_), do: []

  defp nth([], _i), do: :unknown
  defp nth([c | _], 0), do: c
  defp nth([_ | rest], i), do: nth(rest, i - 1)

  # bm's label.
  defp cached([], _tbl, _n), do: :unknown

  defp cached([{:asg, _, x} | _] = s, [row | _], n) do
    case nth(row, x - 1) do
      :unknown -> check_complete(s, n)
      c -> c
    end
  end

  defp cached(s, _tbl, n), do: check_complete(s, n)

  defp all_conflicts([]), do: true
  defp all_conflicts([c | rest]), do: is_conflict(c) and all_conflicts(rest)

  defp collect([{:known, cs} | rest]), do: union(cs, collect(rest))
  defp collect(_), do: []

  # fc's label.
  defp wiped([], c), do: c

  defp wiped([row | rest], c) do
    if all_conflicts(row), do: {:known, collect(row)}, else: wiped(rest, c)
  end

  defp tab_label(s, tbl, n, fc) do
    if fc, do: wiped(tbl, cached(s, tbl, n)), else: cached(s, tbl, n)
  end

  # Backmarking, or with fc forward checking: the solutions below s.
  defp tab(s, tbl, n, fc, lab) do
    if max_level(s) == n do
      if is_solution(lab), do: 1, else: 0
    else
      tab_kids(s, fill(s, tail(tbl)), n, fc, 1, 0)
    end
  end

  defp tab_kids(_s, _ctbl, n, _fc, j, acc) when j > n, do: acc

  defp tab_kids(s, ctbl, n, fc, j, acc) do
    tab_kids(
      s,
      ctbl,
      n,
      fc,
      j + 1,
      acc + tab_child([{:asg, max_level(s) + 1, j} | s], ctbl, n, fc)
    )
  end

  defp tab_child(c, ctbl, n, fc) do
    lab = tab_label(c, ctbl, n, fc)
    if is_conflict(lab), do: 0, else: tab(c, ctbl, n, fc, lab)
  end

  # Backjumping: s's label, and if it is no conflict, the solutions below s.
  defp bj(s, n) do
    case bt_label(s, n) do
      {:known, cs} -> {:res, cs, if(max_level(s) == n and cs == [], do: 1, else: 0)}
      :unknown -> combine(s, n, 1, [])
    end
  end

  # nofib's combine over s's children.
  defp combine(_s, n, j, acc) when j > n, do: {:res, acc, 0}

  defp combine(s, n, j, acc),
    do: combine_with(s, n, j, acc, bj([{:asg, max_level(s) + 1, j} | s], n))

  defp combine_with(s, n, j, acc, {:res, cs, count}) do
    cond do
      elem_(max_level(s) + 1, cs) -> combine(s, n, j + 1, union(cs, acc))
      cs == [] -> {:res, [], count + bj_rest(s, n, j + 1, 0)}
      true -> {:res, cs, 0}
    end
  end

  # The solutions below s's children from the j-th on.
  defp bj_rest(_s, n, j, acc) when j > n, do: acc

  defp bj_rest(s, n, j, acc),
    do: bj_rest(s, n, j + 1, acc + kept(bj([{:asg, max_level(s) + 1, j} | s], n)))

  defp kept({:res, [], count}), do: count
  defp kept(_), do: 0

  # The root is never pruned; bj' keeps no children under a conflict.
  defp bj_root(n, j, _prime) when j > n, do: 0
  defp bj_root(n, j, prime), do: bj_root_with(n, j, prime, bj([{:asg, 1, j}], n))

  defp bj_root_with(n, j, prime, {:res, cs, count}) do
    cond do
      elem_(1, cs) -> bj_root(n, j + 1, prime)
      cs == [] -> count + bj_rest([], n, j + 1, 0)
      prime -> 0
      true -> bj_rest([], n, j + 1, 0)
    end
  end

  defp solve_all(n) do
    t = empty_table(n)

    bt([], n, :unknown) + tab([], t, n, false, :unknown) + bj_root(n, 1, false) +
      bj_root(n, 1, true) + tab([], t, n, true, {:known, []})
  end

  defp run(0, acc), do: acc
  defp run(i, acc), do: run(i - 1, acc + solve_all(6 + rem(i, 3)))
end
