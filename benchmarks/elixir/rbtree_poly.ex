defmodule Bench.RbtreePoly do
  # Port of benchmarks/flux/rbtree_poly.flx. Any keys work, as < orders every
  # Elixir term. Node(c, l, k, v, r) is {c, l, k, v, r}; Leaf is :leaf.
  def main(args \\ []) do
    n =
      case args do
        [size | _] -> String.to_integer(size)
        [] -> 4_200_000
      end

    count = fn _, v, r -> if v, do: r + 1, else: r end
    IO.puts("#{fold(make_tree(0, n, :leaf), 0, count)}")
  end

  defp balance_left({_, {:red, lx, kx, vx, rx}, ky, vy, ry}, k, v, r),
    do: {:red, {:black, lx, kx, vx, rx}, ky, vy, {:black, ry, k, v, r}}

  defp balance_left({_, ly, ky, vy, {:red, lx, kx, vx, rx}}, k, v, r),
    do: {:red, {:black, ly, ky, vy, lx}, kx, vx, {:black, rx, k, v, r}}

  defp balance_left({_, lx, kx, vx, rx}, k, v, r),
    do: {:black, {:red, lx, kx, vx, rx}, k, v, r}

  defp balance_left(:leaf, _, _, _), do: :leaf

  defp balance_right(l, k, v, {_, {:red, lx, kx, vx, rx}, ky, vy, ry}),
    do: {:red, {:black, l, k, v, lx}, kx, vx, {:black, rx, ky, vy, ry}}

  defp balance_right(l, k, v, {_, lx, kx, vx, {:red, ly, ky, vy, ry}}),
    do: {:red, {:black, l, k, v, lx}, kx, vx, {:black, ly, ky, vy, ry}}

  defp balance_right(l, k, v, {_, lx, kx, vx, rx}),
    do: {:black, l, k, v, {:red, lx, kx, vx, rx}}

  defp balance_right(_, _, _, :leaf), do: :leaf

  defp ins(:leaf, key, value), do: {:red, :leaf, key, value, :leaf}

  defp ins({:red, l, kx, vx, r}, key, value) when key < kx,
    do: {:red, ins(l, key, value), kx, vx, r}

  defp ins({:red, l, kx, vx, r}, key, value) when kx < key,
    do: {:red, l, kx, vx, ins(r, key, value)}

  defp ins({:black, l, kx, vx, r}, key, value) when key < kx do
    case l do
      {:red, _, _, _, _} -> balance_left(ins(l, key, value), kx, vx, r)
      _ -> {:black, ins(l, key, value), kx, vx, r}
    end
  end

  defp ins({:black, l, kx, vx, r}, key, value) when kx < key do
    case r do
      {:red, _, _, _, _} -> balance_right(l, kx, vx, ins(r, key, value))
      _ -> {:black, l, kx, vx, ins(r, key, value)}
    end
  end

  defp ins({color, l, _kx, _vx, r}, key, value), do: {color, l, key, value, r}

  defp set_black({_, l, k, v, r}), do: {:black, l, k, v, r}

  defp insert({:red, _, _, _, _} = t, key, value), do: set_black(ins(t, key, value))
  defp insert(t, key, value), do: ins(t, key, value)

  defp fold({_, l, k, v, r}, acc, f), do: fold(r, f.(k, v, fold(l, acc, f)), f)
  defp fold(:leaf, acc, _), do: acc

  defp make_tree(n, n, t), do: t
  defp make_tree(i, n, t), do: make_tree(i + 1, n, insert(t, i, rem(i, 10) == 0))
end
