defmodule Bench.Clausify do
  # Port of benchmarks/flux/clausify.flx: a formula to clausal form, by
  # rewriting it in passes. Clause(pos, neg) is {:clause, pos, neg}.
  def main(args \\ []) do
    n =
      case args do
        [size | _] -> String.to_integer(size)
        [] -> 10
      end

    IO.puts("#{run(n, 0)}")
  end

  # Eliminate => and =.
  defp elim({:sym, s}), do: {:sym, s}
  defp elim({:not, p}), do: {:not, elim(p)}
  defp elim({:dis, p, q}), do: {:dis, elim(p), elim(q)}
  defp elim({:con, p, q}), do: {:con, elim(p), elim(q)}
  defp elim({:imp, p, q}), do: {:dis, {:not, elim(p)}, elim(q)}
  defp elim({:eqv, p, q}), do: {:con, elim({:imp, p, q}), elim({:imp, q, p})}

  # Push negations down to the symbols.
  defp negin({:not, {:dis, p, q}}), do: {:con, negin({:not, p}), negin({:not, q})}
  defp negin({:not, {:con, p, q}}), do: {:dis, negin({:not, p}), negin({:not, q})}
  defp negin({:not, {:not, p}}), do: negin(p)
  defp negin({:dis, p, q}), do: {:dis, negin(p), negin(q)}
  defp negin({:con, p, q}), do: {:con, negin(p), negin(q)}
  defp negin(f), do: f

  defp conjunct({:con, _, _}), do: true
  defp conjunct(_), do: false

  # Push disjunctions below conjunctions.
  defp disin({:dis, p, {:con, q, r}}), do: {:con, disin({:dis, p, q}), disin({:dis, p, r})}
  defp disin({:dis, {:con, p, q}, r}), do: {:con, disin({:dis, p, r}), disin({:dis, q, r})}
  defp disin({:dis, p, q}), do: disin_parts(disin(p), disin(q))
  defp disin({:con, p, q}), do: {:con, disin(p), disin(q)}
  defp disin(f), do: f

  defp disin_parts(dp, dq) do
    if conjunct(dp) or conjunct(dq), do: disin({:dis, dp, dq}), else: {:dis, dp, dq}
  end

  # The conjuncts, onto acc.
  defp split({:con, p, q}, acc), do: split(p, split(q, acc))
  defp split(f, acc), do: [f | acc]

  # x into a sorted list, once.
  defp insert(x, []), do: [x]
  defp insert(x, [y | _] = xs) when x < y, do: [x | xs]
  defp insert(x, [y | ys]) when x > y, do: [y | insert(x, ys)]
  defp insert(_x, xs), do: xs

  defp clause({:dis, p, q}, c), do: clause(p, clause(q, c))
  defp clause({:sym, s}, {:clause, pos, neg}), do: {:clause, insert(s, pos), neg}
  defp clause({:not, {:sym, s}}, {:clause, pos, neg}), do: {:clause, pos, insert(s, neg)}
  defp clause(_, c), do: c

  defp member(_x, []), do: false
  defp member(x, [y | ys]), do: x == y or member(x, ys)

  # Whether a symbol is on both sides.
  defp taut([], _neg), do: false
  defp taut([x | xs], neg), do: member(x, neg) or taut(xs, neg)

  defp compare_lists([], []), do: 0
  defp compare_lists([], _), do: -1
  defp compare_lists(_, []), do: 1
  defp compare_lists([x | _], [y | _]) when x < y, do: -1
  defp compare_lists([x | _], [y | _]) when x > y, do: 1
  defp compare_lists([_ | xt], [_ | yt]), do: compare_lists(xt, yt)

  defp compare_clauses({:clause, ap, an}, {:clause, bp, bn}),
    do: then_compare(compare_lists(ap, bp), an, bn)

  defp then_compare(0, xs, ys), do: compare_lists(xs, ys)
  defp then_compare(c, _xs, _ys), do: c

  # c into a sorted list of clauses, once.
  defp insert_clause(c, []), do: [c]
  defp insert_clause(c, [d | ds] = cs), do: insert_at(compare_clauses(c, d), c, d, ds, cs)

  defp insert_at(o, c, _d, _ds, cs) when o < 0, do: [c | cs]
  defp insert_at(o, c, d, ds, _cs) when o > 0, do: [d | insert_clause(c, ds)]
  defp insert_at(_o, _c, _d, _ds, cs), do: cs

  # As nofib's foldr: from the last conjunct to the first.
  defp unicl([]), do: []
  defp unicl([f | rest]), do: add_clause(clause(f, {:clause, [], []}), unicl(rest))

  defp add_clause({:clause, pos, neg} = c, x) do
    if taut(pos, neg), do: x, else: insert_clause(c, x)
  end

  defp hash_list([], acc), do: acc
  defp hash_list([x | xt], acc), do: hash_list(xt, rem(acc * 31 + x + 1, 1_000_000_007))

  defp hash_clauses([], acc), do: acc

  defp hash_clauses([{:clause, pos, neg} | rest], acc),
    do: hash_clauses(rest, hash_list(neg, hash_list(pos, acc) * 7 + 3))

  defp formula(s) do
    a = {:sym, s}
    three = {:eqv, a, {:eqv, a, a}}
    {:eqv, three, {:eqv, three, three}}
  end

  defp clausify(f), do: unicl(split(disin(negin(elim(f))), []))

  defp run(0, acc), do: acc

  defp run(i, acc) do
    run(i - 1, rem(acc + hash_clauses(clausify(formula(rem(i, 26))), 0), 1_000_000_007))
  end
end
