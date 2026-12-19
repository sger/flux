defmodule Bench.KNucleotide do
  @moduledoc """
  Port of benchmarks/flux/k_nucleotide.flx (after the Benchmarks Game's
  k-nucleotide): builds n characters with fasta's Homo sapiens frequencies
  and generator from seed 42, in upper case, then counts every substring of
  length k in a map keyed by binary, one full table for each k = 1, 2, 3, 4,
  6, 12 and 18. Prints counts, not percentages, as the Flux program does.
  The seed is an integer (see fasta.flx). Departure in form: the sequence is
  gathered as iodata and made one binary, where Flux joins strings by halves.
  """

  @homo_sapiens [
    {?A, 0.3029549426680},
    {?C, 0.1979883004921},
    {?G, 0.1975473066391},
    {?T, 0.3015094502008}
  ]

  def main(args \\ []) do
    n =
      case args do
        [size | _] -> String.to_integer(size)
        [] -> 10_000
      end

    seq = sequence(cumulative(@homo_sapiens, 0.0), 42, n, [])
    sorted_counts(seq, 1)
    sorted_counts(seq, 2)
    count_of(seq, "GGT")
    count_of(seq, "GGTA")
    count_of(seq, "GGTATT")
    count_of(seq, "GGTATTTTAATT")
    count_of(seq, "GGTATTTTAATTTATAGT")
  end

  defp cumulative([{c, p} | rest], sum), do: [{c, sum + p} | cumulative(rest, sum + p)]
  defp cumulative([], _sum), do: []

  defp pick([{c, p} | rest], r) do
    if r < p, do: c, else: pick_rest(rest, c, r)
  end

  defp pick_rest([], last, _r), do: last
  defp pick_rest(fs, _last, r), do: pick(fs, r)

  defp next_seed(seed), do: rem(seed * 3877 + 29573, 139_968)

  defp sequence(_fs, _seed, 0, acc), do: :erlang.list_to_binary(:lists.reverse(acc))

  defp sequence(fs, seed, left, acc) do
    s = next_seed(seed)
    sequence(fs, s, left - 1, [pick(fs, s / 139_968.0) | acc])
  end

  defp count_from(_seq, _k, i, last, table) when i > last, do: table

  defp count_from(seq, k, i, last, table) do
    key = binary_part(seq, i, k)

    n =
      case table do
        %{^key => c} -> c + 1
        _ -> 1
      end

    count_from(seq, k, i + 1, last, Map.put(table, key, n))
  end

  defp frequencies(seq, k), do: count_from(seq, k, 0, byte_size(seq) - k, %{})

  # Higher count first; on a tie, the name first in byte order.
  defp before({ka, ca}, {kb, cb}), do: if(ca == cb, do: ka < kb, else: ca > cb)

  defp insert(e, [x | rest] = sorted) do
    if before(e, x), do: [e | sorted], else: [x | insert(e, rest)]
  end

  defp insert(e, []), do: [e]

  defp sorted_counts(seq, k) do
    seq
    |> frequencies(k)
    |> Enum.reduce([], &insert/2)
    |> Enum.each(fn {key, c} -> IO.puts("#{key} #{c}") end)
  end

  defp count_of(seq, fragment) do
    c = Map.get(frequencies(seq, byte_size(fragment)), fragment, 0)
    IO.puts("#{c} #{fragment}")
  end
end
