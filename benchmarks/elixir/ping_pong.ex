defmodule Bench.PingPong do
  @moduledoc """
  Port of benchmarks/flux/ping_pong.flx: two processes pass a number back
  and forth n times. The pinger sends 1..n, the ponger answers each with one
  more, and the program prints how many the ponger answered and the sum of
  the answers. Departure in form: messages to a process's mailbox in place
  of two rendezvous channels; the pinger waits for each answer, so there is
  still one value in flight at a time. Closing the ping channel becomes a
  :stop message, and both processes report their result to the main one.
  """

  def main(args \\ []) do
    n =
      case args do
        [size | _] -> String.to_integer(size)
        [] -> 1000
      end

    main = self()
    ponger = spawn(fn -> send(main, {:ponger, ponger(0)}) end)
    spawn(fn -> send(main, {:pinger, pinger(ponger, 1, n, 0)}) end)

    count = receive do: ({:ponger, c} -> c)
    sum = receive do: ({:pinger, s} -> s)
    IO.puts(count)
    IO.puts(sum)
  end

  defp pinger(ponger, i, n, sum) when i > n do
    send(ponger, :stop)
    sum
  end

  defp pinger(ponger, i, n, sum) do
    send(ponger, {:ping, self(), i})

    receive do
      {:pong, v} -> pinger(ponger, i + 1, n, sum + v)
    end
  end

  defp ponger(count) do
    receive do
      {:ping, from, v} ->
        send(from, {:pong, v + 1})
        ponger(count + 1)

      :stop ->
        count
    end
  end
end
