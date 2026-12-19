defmodule Bench.Chameneos do
  @moduledoc """
  Port of benchmarks/flux/chameneos.flx (after the Benchmarks Game's
  chameneos-redux): creature processes ask a mall process for a meeting; the
  mall pairs two requests and both creatures take the complement of their
  two colours. After n meetings the mall turns every request away and each
  creature reports how many meetings it had. Prints the complement table,
  then the total meetings of a game of 3 creatures and of a game of 10, both
  2n. Departure in form: a request carries the creature's pid and colour, in
  place of id * 4 + colour on a shared channel with a reply channel per id;
  the mall answers to the pid, and :stop stands for the answer -1.
  """

  def main(args \\ []) do
    n =
      case args do
        [size | _] -> String.to_integer(size)
        [] -> 600
      end

    for a <- 0..2, b <- 0..2 do
      IO.puts("#{name(a)} + #{name(b)} -> #{name(complement(a, b))}")
    end

    IO.puts(game(n, [0, 1, 2]))
    IO.puts(game(n, [0, 1, 2, 1, 2, 0, 1, 2, 1, 0]))
  end

  defp complement(a, a), do: a
  defp complement(a, b), do: 3 - a - b

  defp name(0), do: "blue"
  defp name(1), do: "red"
  defp name(_), do: "yellow"

  defp game(n, colours) do
    creatures = length(colours)
    main = self()
    mall = spawn(fn -> mall(n, 0, creatures, nil) end)
    Enum.each(colours, fn c -> spawn(fn -> creature(mall, main, c, 0) end) end)
    collect(creatures, 0)
  end

  # `waiting` is the request waiting for a partner, or nil.
  defp mall(_left, creatures, creatures, _waiting), do: :ok

  defp mall(left, stopped, creatures, waiting) do
    receive do
      {:meet, from, colour} ->
        cond do
          left == 0 ->
            send(from, :stop)
            mall(left, stopped + 1, creatures, waiting)

          waiting == nil ->
            mall(left, stopped, creatures, {from, colour})

          true ->
            {other, other_colour} = waiting
            c = complement(other_colour, colour)
            send(other, {:colour, c})
            send(from, {:colour, c})
            mall(left - 1, stopped, creatures, nil)
        end
    end
  end

  defp creature(mall, main, colour, met) do
    send(mall, {:meet, self(), colour})

    receive do
      {:colour, c} -> creature(mall, main, c, met + 1)
      :stop -> send(main, {:done, met})
    end
  end

  defp collect(0, sum), do: sum

  defp collect(k, sum) do
    receive do
      {:done, m} -> collect(k - 1, sum + m)
    end
  end
end
