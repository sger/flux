defmodule Bench.Boyer do
  # Port of benchmarks/flux/boyer.flx, nofib's boyer: rewrite a theorem with
  # nofib's lemmas until it is a tautology of nested ifs. Var(i) is {:var, i}
  # and Fun(f, args) is {:fun, f, args}; the lemma table is a tuple indexed by
  # the symbol, built once.
  def main(args \\ []) do
    n =
      case args do
        [size | _] -> String.to_integer(size)
        [] -> 10
      end

    IO.puts("#{run(n, build_table(0, []), 0)}")
  end

  # Variables: a b c d x y z u w are 0 to 8. Symbols are numbered as in
  # benchmarks/flux/boyer.flx.
  @va {:var, 0}
  @vb {:var, 1}
  @vc {:var, 2}
  @vd {:var, 3}
  @vx {:var, 4}
  @vy {:var, 5}
  @vz {:var, 6}
  @vu {:var, 7}
  @vw {:var, 8}

  @k_false {:fun, 20, []}
  @k_four {:fun, 21, []}
  @k_nil {:fun, 33, []}
  @k_one {:fun, 38, []}
  @k_true {:fun, 46, []}
  @k_two {:fun, 47, []}
  @k_zero {:fun, 48, []}

  defp add1(a), do: {:fun, 9, [a]}
  defp and_(a, b), do: {:fun, 10, [a, b]}
  defp append(a, b), do: {:fun, 11, [a, b]}
  defp cons(a, b), do: {:fun, 12, [a, b]}
  defp consp(a), do: {:fun, 13, [a]}
  defp difference(a, b), do: {:fun, 14, [a, b]}
  defp divides(a, b), do: {:fun, 15, [a, b]}
  defp equal(a, b), do: {:fun, 16, [a, b]}
  defp even_(a), do: {:fun, 17, [a]}
  defp exp_(a, b), do: {:fun, 18, [a, b]}
  defp f(a), do: {:fun, 19, [a]}
  defp gcd_(a, b), do: {:fun, 22, [a, b]}
  defp greatereqp(a, b), do: {:fun, 23, [a, b]}
  defp greaterp(a, b), do: {:fun, 24, [a, b]}
  defp if_(a, b, c), do: {:fun, 25, [a, b, c]}
  defp iff(a, b), do: {:fun, 26, [a, b]}
  defp implies(a, b), do: {:fun, 27, [a, b]}
  defp length_(a), do: {:fun, 28, [a]}
  defp lesseqp(a, b), do: {:fun, 29, [a, b]}
  defp lessp(a, b), do: {:fun, 30, [a, b]}
  defp listp(a), do: {:fun, 31, [a]}
  defp member(a, b), do: {:fun, 32, [a, b]}
  defp nilp(a), do: {:fun, 34, [a]}
  defp nlistp(a), do: {:fun, 35, [a]}
  defp not_(a), do: {:fun, 36, [a]}
  defp odd_(a), do: {:fun, 37, [a]}
  defp or_(a, b), do: {:fun, 39, [a, b]}
  defp plus(a, b), do: {:fun, 40, [a, b]}
  defp quotient(a, b), do: {:fun, 41, [a, b]}
  defp remainder(a, b), do: {:fun, 42, [a, b]}
  defp reverse_(a), do: {:fun, 43, [a]}
  defp sub1(a), do: {:fun, 44, [a]}
  defp times(a, b), do: {:fun, 45, [a, b]}
  defp zerop(a), do: {:fun, 49, [a]}

  defp lemma(lhs, rhs), do: {:lemma, lhs, rhs}

  defp lemmas_of(10) do
    [lemma(and_(@vx, @vy), if_(@vx, if_(@vy, @k_true, @k_false), @k_false))]
  end

  defp lemmas_of(11) do
    [lemma(append(append(@vx, @vy), @vz), append(@vx, append(@vy, @vz)))]
  end

  defp lemmas_of(13) do
    [lemma(consp(cons(@vx, @vy)), @k_true)]
  end

  defp lemmas_of(14) do
    [
      lemma(difference(@vx, @vx), @k_zero),
      lemma(difference(plus(@vx, @vy), @vx), @vy),
      lemma(difference(plus(@vy, @vx), @vx), @vy),
      lemma(difference(plus(@vx, @vy), plus(@vx, @vz)), difference(@vy, @vz)),
      lemma(difference(plus(@vy, plus(@vx, @vz)), @vx), plus(@vy, @vz)),
      lemma(difference(add1(plus(@vy, @vz)), @vz), add1(@vy)),
      lemma(difference(add1(add1(@vx)), @k_two), @vx)
    ]
  end

  defp lemmas_of(15) do
    [lemma(divides(@vx, @vy), zerop(remainder(@vy, @vx)))]
  end

  defp lemmas_of(16) do
    [
      lemma(equal(plus(@vx, @vy), @k_zero), and_(zerop(@vx), zerop(@vy))),
      lemma(equal(plus(@vx, @vy), plus(@vx, @vz)), equal(@vy, @vz)),
      lemma(equal(@k_zero, difference(@vx, @vy)), not_(lessp(@vy, @vx))),
      lemma(equal(@vx, difference(@vx, @vy)), or_(equal(@vx, @k_zero), zerop(@vy))),
      lemma(equal(times(@vx, @vy), @k_zero), or_(zerop(@vx), zerop(@vy))),
      lemma(equal(append(@vx, @vy), append(@vx, @vz)), equal(@vy, @vz)),
      lemma(equal(@vy, times(@vx, @vy)), or_(equal(@vy, @k_zero), equal(@vx, @k_one))),
      lemma(equal(@vx, times(@vx, @vy)), or_(equal(@vx, @k_zero), equal(@vy, @k_one))),
      lemma(equal(times(@vx, @vy), @k_one), and_(equal(@vx, @k_one), equal(@vy, @k_one))),
      lemma(
        equal(difference(@vx, @vy), difference(@vz, @vy)),
        if_(
          lessp(@vx, @vy),
          not_(lessp(@vy, @vz)),
          if_(lessp(@vz, @vy), not_(lessp(@vy, @vx)), equal(@vx, @vz))
        )
      ),
      lemma(
        equal(lessp(@vx, @vy), @vz),
        if_(lessp(@vx, @vy), equal(@k_true, @vz), equal(@k_false, @vz))
      )
    ]
  end

  defp lemmas_of(17) do
    [lemma(even_(@vx), if_(zerop(@vx), @k_true, odd_(sub1(@vx))))]
  end

  defp lemmas_of(18) do
    [
      lemma(exp_(@vx, plus(@vy, @vz)), times(exp_(@vx, @vy), exp_(@vx, @vz))),
      lemma(exp_(@vx, times(@vy, @vz)), exp_(exp_(@vx, @vy), @vz))
    ]
  end

  defp lemmas_of(21) do
    [lemma(@k_four, add1(add1(@k_two)))]
  end

  defp lemmas_of(22) do
    [
      lemma(gcd_(@vx, @vy), gcd_(@vy, @vx)),
      lemma(gcd_(times(@vx, @vz), times(@vy, @vz)), times(@vz, gcd_(@vx, @vy)))
    ]
  end

  defp lemmas_of(23) do
    [lemma(greatereqp(@vx, @vy), not_(lessp(@vx, @vy)))]
  end

  defp lemmas_of(24) do
    [lemma(greaterp(@vx, @vy), lessp(@vy, @vx))]
  end

  defp lemmas_of(25) do
    [lemma(if_(if_(@vx, @vy, @vz), @vu, @vw), if_(@vx, if_(@vy, @vu, @vw), if_(@vz, @vu, @vw)))]
  end

  defp lemmas_of(26) do
    [lemma(iff(@vx, @vy), and_(implies(@vx, @vy), implies(@vy, @vx)))]
  end

  defp lemmas_of(27) do
    [lemma(implies(@vx, @vy), if_(@vx, if_(@vy, @k_true, @k_false), @k_true))]
  end

  defp lemmas_of(28) do
    [
      lemma(length_(reverse_(@vx)), length_(@vx)),
      lemma(length_(cons(@vx, cons(@vy, cons(@vz, cons(@vu, @vw))))), plus(@k_four, length_(@vw)))
    ]
  end

  defp lemmas_of(29) do
    [lemma(lesseqp(@vx, @vy), not_(lessp(@vy, @vx)))]
  end

  defp lemmas_of(30) do
    [
      lemma(lessp(remainder(@vx, @vy), @vy), not_(zerop(@vy))),
      lemma(lessp(quotient(@vx, @vy), @vx), and_(not_(zerop(@vx)), lessp(@k_one, @vy))),
      lemma(lessp(plus(@vx, @vy), plus(@vx, @vz)), lessp(@vy, @vz)),
      lemma(lessp(times(@vx, @vz), times(@vy, @vz)), and_(not_(zerop(@vz)), lessp(@vx, @vy))),
      lemma(lessp(@vy, plus(@vx, @vy)), not_(zerop(@vx)))
    ]
  end

  defp lemmas_of(31) do
    [lemma(listp(@vx), or_(nilp(@vx), consp(@vx)))]
  end

  defp lemmas_of(32) do
    [
      lemma(member(@vx, append(@vy, @vz)), or_(member(@vx, @vy), member(@vx, @vz))),
      lemma(member(@vx, reverse_(@vy)), member(@vx, @vy))
    ]
  end

  defp lemmas_of(34) do
    [lemma(nilp(@vx), equal(@vx, @k_nil))]
  end

  defp lemmas_of(35) do
    [lemma(nlistp(@vx), not_(listp(@vx)))]
  end

  defp lemmas_of(36) do
    [lemma(not_(@vx), if_(@vx, @k_false, @k_true))]
  end

  defp lemmas_of(37) do
    [lemma(odd_(@vx), even_(sub1(@vx)))]
  end

  defp lemmas_of(38) do
    [lemma(@k_one, add1(@k_zero))]
  end

  defp lemmas_of(39) do
    [lemma(or_(@vx, @vy), if_(@vx, @k_true, if_(@vy, @k_true, @k_false)))]
  end

  defp lemmas_of(40) do
    [
      lemma(plus(plus(@vx, @vy), @vz), plus(@vx, plus(@vy, @vz))),
      lemma(plus(remainder(@vx, @vy), times(@vy, quotient(@vx, @vy))), @vx),
      lemma(plus(@vx, add1(@vy)), add1(plus(@vx, @vy)))
    ]
  end

  defp lemmas_of(41) do
    [
      lemma(quotient(plus(@vx, plus(@vx, @vy)), @k_two), plus(@vx, quotient(@vy, @k_two))),
      lemma(quotient(times(@vy, @vx), @vy), if_(zerop(@vy), @k_zero, @vx))
    ]
  end

  defp lemmas_of(42) do
    [
      lemma(remainder(@vx, @k_one), @k_zero),
      lemma(remainder(@vx, @vx), @k_zero),
      lemma(remainder(times(@vx, @vy), @vx), @k_zero),
      lemma(remainder(times(@vx, @vy), @vy), @k_zero)
    ]
  end

  defp lemmas_of(43) do
    [lemma(reverse_(append(@vx, @vy)), append(reverse_(@vy), reverse_(@vx)))]
  end

  defp lemmas_of(44) do
    [lemma(sub1(add1(@vx)), @vx)]
  end

  defp lemmas_of(45) do
    [
      lemma(times(@vx, plus(@vy, @vz)), plus(times(@vx, @vy), times(@vx, @vz))),
      lemma(times(times(@vx, @vy), @vz), times(@vx, times(@vy, @vz))),
      lemma(times(@vx, difference(@vy, @vz)), difference(times(@vy, @vx), times(@vz, @vx))),
      lemma(times(@vx, add1(@vy)), plus(@vx, times(@vx, @vy)))
    ]
  end

  defp lemmas_of(47) do
    [lemma(@k_two, add1(@k_one))]
  end

  defp lemmas_of(49) do
    [lemma(zerop(@vx), equal(@vx, @k_zero))]
  end

  defp lemmas_of(_id), do: []

  defp build_table(50, acc), do: List.to_tuple(:lists.reverse(acc))
  defp build_table(id, acc), do: build_table(id + 1, [lemmas_of(id) | acc])

  defp term_eq({:var, i}, {:var, j}), do: i == j
  defp term_eq({:fun, f1, as1}, {:fun, f2, as2}), do: f1 == f2 and terms_eq(as1, as2)
  defp term_eq(_, _), do: false

  defp terms_eq([], []), do: true
  defp terms_eq([x | xt], [y | yt]), do: term_eq(x, y) and terms_eq(xt, yt)
  defp terms_eq(_, _), do: false

  defp find(_v, []), do: :none
  defp find(v, [{:bind, v, t} | _]), do: {:some, t}
  defp find(v, [_ | rest]), do: find(v, rest)

  # Match term1 against the pattern term2, whose variables subst may bind.
  defp unify1(term1, {:var, v}, subst) do
    case find(v, subst) do
      {:some, t} -> if term_eq(term1, t), do: {:matched, subst}, else: :fail
      :none -> {:matched, [{:bind, v, term1} | subst]}
    end
  end

  defp unify1({:fun, f1, as1}, {:fun, f2, as2}, subst) do
    if f1 == f2, do: unify_list(as1, as2, subst), else: :fail
  end

  defp unify1(_, _, _), do: :fail

  defp unify_list([], [], subst), do: {:matched, subst}

  defp unify_list([t1 | rest1], [t2 | rest2], subst) do
    case unify1(t1, t2, subst) do
      {:matched, s} -> unify_list(rest1, rest2, s)
      :fail -> :fail
    end
  end

  defp unify_list(_, _, _), do: :fail

  defp apply_subst(subst, {:var, v} = term) do
    case find(v, subst) do
      {:some, t} -> t
      :none -> term
    end
  end

  defp apply_subst(subst, {:fun, f, args}), do: {:fun, f, apply_list(subst, args)}

  defp apply_list(_subst, []), do: []
  defp apply_list(subst, [t | rest]), do: [apply_subst(subst, t) | apply_list(subst, rest)]

  defp rewrite({:var, _} = term, _table), do: term

  defp rewrite({:fun, f, args}, table),
    do: rewrite_with({:fun, f, rewrite_list(args, table)}, elem(table, f), table)

  defp rewrite_list([], _table), do: []
  defp rewrite_list([t | rest], table), do: [rewrite(t, table) | rewrite_list(rest, table)]

  defp rewrite_with(term, [], _table), do: term

  defp rewrite_with(term, [{:lemma, lhs, rhs} | rest], table) do
    case unify1(term, lhs, []) do
      {:matched, s} -> rewrite(apply_subst(s, rhs), table)
      :fail -> rewrite_with(term, rest, table)
    end
  end

  # elem in the Flux program; Kernel.elem/2 takes the name here.
  defp elem_(_x, []), do: false
  defp elem_(x, [y | ys]), do: term_eq(x, y) or elem_(x, ys)

  defp truep({:fun, 46, _}, _l), do: true
  defp truep(x, l), do: elem_(x, l)

  defp falsep({:fun, 20, _}, _l), do: true
  defp falsep(x, l), do: elem_(x, l)

  defp tautologyp(x, true_lst, false_lst) do
    cond do
      truep(x, true_lst) -> true
      falsep(x, false_lst) -> false
      true -> taut_fun(x, true_lst, false_lst)
    end
  end

  defp taut_fun({:fun, 25, args}, true_lst, false_lst), do: taut_if(args, true_lst, false_lst)
  defp taut_fun(_, _, _), do: false

  # An if is a tautology when each branch is, under what its condition says.
  defp taut_if([c, t, e | _], true_lst, false_lst) do
    cond do
      truep(c, true_lst) ->
        tautologyp(t, true_lst, false_lst)

      falsep(c, false_lst) ->
        tautologyp(e, true_lst, false_lst)

      true ->
        tautologyp(t, [c | true_lst], false_lst) and tautologyp(e, true_lst, [c | false_lst])
    end
  end

  defp taut_if(_, _, _), do: false

  defp subst0 do
    [
      {:bind, 4, f(plus(plus(@va, @vb), plus(@vc, @k_zero)))},
      {:bind, 5, f(times(times(@va, @vb), plus(@vc, @vd)))},
      {:bind, 6, f(reverse_(append(append(@va, @vb), @k_nil)))},
      {:bind, 7, equal(plus(@va, @vb), difference(@vx, @vy))},
      {:bind, 8, lessp(remainder(@va, @vb), member(@va, length_(@vb)))}
    ]
  end

  defp theorem(xxxx) do
    implies(
      and_(
        implies(xxxx, @vy),
        and_(implies(@vy, @vz), and_(implies(@vz, @vu), implies(@vu, @vw)))
      ),
      implies(@vx, @vw)
    )
  end

  defp test0(xxxx, table) do
    tautologyp(rewrite(apply_subst(subst0(), theorem(xxxx)), table), [], [])
  end

  defp run(0, _table, acc), do: acc

  defp run(i, table, acc) do
    run(i - 1, table, if(test0(@vx, table), do: acc + 1, else: acc))
  end
end
