defmodule Bench.HandlerSieve do
  # Port of benchmarks/flux/handler_sieve_direct.flx: each number is tested
  # against the primes found so far, newest first, as the handlers test it.
  def main(args \\ []) do
    n =
      case args do
        [size | _] -> String.to_integer(size)
        [] -> 60_000
      end

    IO.puts("#{primes(2, n, 0, [])}")
  end

  defp primes(i, n, acc, _found) when i >= n, do: acc

  defp primes(i, n, acc, found) do
    if no_divisor(i, found) do
      primes(i + 1, n, acc + i, [i | found])
    else
      primes(i + 1, n, acc, found)
    end
  end

  defp no_divisor(_e, []), do: true
  defp no_divisor(e, [p | rest]), do: rem(e, p) != 0 and no_divisor(e, rest)
end
