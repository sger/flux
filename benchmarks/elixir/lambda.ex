defmodule Bench.Lambda do
  # Port of benchmarks/flux/lambda.flx: an environment-and-closure interpreter
  # for a lambda calculus with de Bruijn indices, multiplying Church numerals.
  def main(args \\ []) do
    n =
      case args do
        [size | _] -> String.to_integer(size)
        [] -> 10
      end

    IO.puts("#{run(n, 0)}")
  end

  defp nth([], _i), do: {:num, 0}
  defp nth([v | _], 0), do: v
  defp nth([_ | rest], i), do: nth(rest, i - 1)

  defp eval({:var, i}, env), do: nth(env, i)
  defp eval({:lam, body}, env), do: {:clo, body, env}
  defp eval({:app, f, a}, env), do: apply_(eval(f, env), eval(a, env))
  defp eval({:lit, n}, _env), do: {:num, n}
  defp eval({:add, a, b}, env), do: plus(eval(a, env), eval(b, env))

  defp apply_({:clo, body, env}, v), do: eval(body, [v | env])
  defp apply_(_, _v), do: {:num, -1}

  defp plus({:num, x}, {:num, y}), do: {:num, x + y}
  defp plus(_, _), do: {:num, -1}

  # f applied n times to x, with f = Var(1) and x = Var(0).
  defp church_body(0), do: {:var, 0}
  defp church_body(n), do: {:app, {:var, 1}, church_body(n - 1)}

  defp church(n), do: {:lam, {:lam, church_body(n)}}

  defp product(a, b) do
    mul = {:lam, {:lam, {:lam, {:app, {:var, 2}, {:app, {:var, 1}, {:var, 0}}}}}}
    succ = {:lam, {:add, {:var, 0}, {:lit, 1}}}
    {:app, {:app, {:app, {:app, mul, church(a)}, church(b)}, succ}, {:lit, 0}}
  end

  defp result({:num, n}), do: n
  defp result(_), do: -1

  defp run(0, acc), do: acc

  defp run(i, acc) do
    run(i - 1, rem(acc + result(eval(product(100 + rem(i, 7), 100), [])), 1_000_000_007))
  end
end
