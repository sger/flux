defmodule Bench.RecAck do
  # Port of benchmarks/flux/rec_ack_direct.flx: sandmark's rec_seq_ack.
  def main(args \\ []) do
    n =
      case args do
        [size | _] -> String.to_integer(size)
        [] -> 11
      end

    IO.puts("#{ack(3, n)}")
  end

  defp ack(0, n), do: n + 1
  defp ack(m, 0), do: ack(m - 1, 1)
  defp ack(m, n), do: ack(m - 1, ack(m, n - 1))
end
