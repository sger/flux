defmodule Bench.Fasta do
  @moduledoc """
  Port of benchmarks/flux/fasta.flx (after the Benchmarks Game's fasta):
  ONE repeats ALU for 2n characters, TWO and THREE pick 3n and 5n characters
  by the IUB and Homo sapiens frequencies, 60 a line. The seed is an integer,
  as the Flux comment allows. Departure in form: Flux prints each line as it
  is made; this port gathers lines as iodata and writes them in chunks of
  1000 lines.
  """

  @alu "GGCCGGGCGCGGTGGCTCACGCCTGTAATCCCAGCACTTTGGGAGGCCGAGGCGGGCGGATCACCTGAGGTCAGGAGTTCGAGACCAGCCTGGCCAACATGGTGAAACCCCGTCTCTACTAAAAATACAAAAATTAGCCGGGCGTGGTGGCGCGCGCCTGTAATCCCAGCTACTCGGGAGGCTGAGGCAGGAGAATCGCTTGAACCCGGGAGGCGGAGGTTGCAGTGAGCCGAGATCGCGCCACTGCACTCCAGCCTGGGCGACAGAGCGAGACTCCGTCTCAAAAA"
  @alu_twice @alu <> @alu

  @iub [
    {?a, 0.27}, {?c, 0.12}, {?g, 0.12}, {?t, 0.27}, {?B, 0.02}, {?D, 0.02}, {?H, 0.02},
    {?K, 0.02}, {?M, 0.02}, {?N, 0.02}, {?R, 0.02}, {?S, 0.02}, {?V, 0.02}, {?W, 0.02},
    {?Y, 0.02}
  ]

  @homo_sapiens [
    {?a, 0.3029549426680},
    {?c, 0.1979883004921},
    {?g, 0.1975473066391},
    {?t, 0.3015094502008}
  ]

  @chunk 1000

  def main(args \\ []) do
    n =
      case args do
        [size | _] -> String.to_integer(size)
        [] -> 1000
      end

    IO.binwrite(">ONE Homo sapiens alu\n")
    repeat(0, n * 2, 0, [])
    IO.binwrite(">TWO IUB ambiguity codes\n")
    seed = random(cumulative(@iub, 0.0), 42, n * 3, 0, [])
    IO.binwrite(">THREE Homo sapiens frequency\n")
    random(cumulative(@homo_sapiens, 0.0), seed, n * 5, 0, [])
  end

  # Each probability replaced by the running sum, added in order.
  defp cumulative([{c, p} | rest], sum), do: [{c, sum + p} | cumulative(rest, sum + p)]
  defp cumulative([], _sum), do: []

  # The first character whose running sum is above r; the last if none is.
  defp pick([{c, p} | rest], r) do
    if r < p, do: c, else: pick_rest(rest, c, r)
  end

  defp pick_rest([], last, _r), do: last
  defp pick_rest(fs, _last, r), do: pick(fs, r)

  defp next_seed(seed), do: rem(seed * 3877 + 29573, 139_968)

  # Writes out what has been gathered, in line order.
  defp flush(lines), do: IO.binwrite(:lists.reverse(lines))

  defp repeat(_pos, left, _count, lines) when left <= 0, do: flush(lines)
  defp repeat(pos, left, @chunk, lines), do: (flush(lines); repeat(pos, left, 0, []))

  defp repeat(pos, left, count, lines) do
    k = if left < 60, do: left, else: 60
    line = [binary_part(@alu_twice, pos, k), ?\n]
    repeat(rem(pos + k, 287), left - k, count + 1, [line | lines])
  end

  # A random line of k characters, reversed; gives the line and the seed after it.
  defp random_line(_fs, seed, 0, acc), do: {acc, seed}

  defp random_line(fs, seed, k, acc) do
    s = next_seed(seed)
    random_line(fs, s, k - 1, [pick(fs, s / 139_968.0) | acc])
  end

  defp random(_fs, seed, left, _count, lines) when left <= 0 do
    flush(lines)
    seed
  end

  defp random(fs, seed, left, @chunk, lines) do
    flush(lines)
    random(fs, seed, left, 0, [])
  end

  defp random(fs, seed, left, count, lines) do
    k = if left < 60, do: left, else: 60
    {rev, s} = random_line(fs, seed, k, [])
    line = :lists.reverse(rev, [?\n])
    random(fs, s, left - k, count + 1, [line | lines])
  end
end
