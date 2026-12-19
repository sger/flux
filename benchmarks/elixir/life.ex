defmodule Bench.Life do
  # Port of benchmarks/flux/life.flx: Conway's Game of Life on a 48 x 48 board
  # kept as a list of rows of 0s and 1s, from an R-pentomino.
  def main(args \\ []) do
    n =
      case args do
        [size | _] -> String.to_integer(size)
        [] -> 100
      end

    width = 48
    IO.puts("#{population(generations(start(0, width), n, zeros(width)), 0)}")
  end

  defp zeros(0), do: []
  defp zeros(n), do: [0 | zeros(n - 1)]

  # Each cell plus its left and right neighbours.
  defp row_sums([], _left), do: []
  defp row_sums([c], left), do: [left + c]
  defp row_sums([c | [r | _] = rest], left), do: [left + c + r | row_sums(rest, c)]

  defp add3([x | xs], [y | ys], [z | zs]), do: [x + y + z | add3(xs, ys, zs)]
  defp add3(_, _, _), do: []

  # The next row from the 3 x 3 sums, which include the cell itself.
  defp rule([s | ss], [c | cs]) do
    [if(s == 3 or (c == 1 and s == 4), do: 1, else: 0) | rule(ss, cs)]
  end

  defp rule(_, _), do: []

  defp step_rows(_above, [], _blank), do: []

  defp step_rows(above, [row | rest], blank) do
    [step_row(above, row, first_or(rest, blank)) | step_rows(row, rest, blank)]
  end

  defp first_or([next | _], _blank), do: next
  defp first_or(_, blank), do: blank

  defp step_row(above, row, below) do
    rule(add3(row_sums(above, 0), row_sums(row, 0), row_sums(below, 0)), row)
  end

  defp generations(board, 0, _blank), do: board

  defp generations(board, n, blank),
    do: generations(step_rows(blank, board, blank), n - 1, blank)

  defp count_row([], acc), do: acc
  defp count_row([c | cs], acc), do: count_row(cs, acc + c)

  defp population([], acc), do: acc
  defp population([row | rest], acc), do: population(rest, count_row(row, acc))

  # A row of width cells with the given columns alive; cols is sorted.
  defp make_row(width, width, _cols), do: []
  defp make_row(col, width, [col | cs]), do: [1 | make_row(col + 1, width, cs)]
  defp make_row(col, width, cols), do: [0 | make_row(col + 1, width, cols)]

  # The R-pentomino: .XX / XX. / .X. with its top left at (22, 22).
  defp start_row(22, width), do: make_row(0, width, [23, 24])
  defp start_row(23, width), do: make_row(0, width, [22, 23])
  defp start_row(24, width), do: make_row(0, width, [23])
  defp start_row(_r, width), do: zeros(width)

  defp start(size, size), do: []
  defp start(r, size), do: [start_row(r, size) | start(r + 1, size)]
end
