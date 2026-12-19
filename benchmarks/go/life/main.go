// Port of benchmarks/flux/life.flx: Conway's Game of Life on a 48 x 48 board
// kept as a list of rows, each a list of 0s and 1s.
package main

import (
	"fmt"
	"os"
	"strconv"
)

// A nil *Row is the empty row of cells; a nil *Board has no rows. Neither is
// ever mutated.
type Row struct {
	head int
	tail *Row
}

type Board struct {
	head *Row
	tail *Board
}

func zeros(n int) *Row {
	if n == 0 {
		return nil
	}
	return &Row{0, zeros(n - 1)}
}

// Each cell plus its left and right neighbours.
func rowSums(row *Row, left int) *Row {
	if row == nil {
		return nil
	}
	c, rest := row.head, row.tail
	if rest == nil {
		return &Row{left + c, nil}
	}
	return &Row{left + c + rest.head, rowSums(rest, c)}
}

func add3(a, b, c *Row) *Row {
	if a == nil || b == nil || c == nil {
		return nil
	}
	return &Row{a.head + b.head + c.head, add3(a.tail, b.tail, c.tail)}
}

// The next row from the 3 x 3 sums, which include the cell itself.
func rule(sums, row *Row) *Row {
	if sums == nil || row == nil {
		return nil
	}
	s, c := sums.head, row.head
	v := 0
	if s == 3 || (c == 1 && s == 4) {
		v = 1
	}
	return &Row{v, rule(sums.tail, row.tail)}
}

func stepRows(above *Row, rows *Board, blank *Row) *Board {
	if rows == nil {
		return nil
	}
	return &Board{stepRow(above, rows.head, firstOr(rows.tail, blank)), stepRows(rows.head, rows.tail, blank)}
}

func firstOr(rows *Board, blank *Row) *Row {
	if rows != nil {
		return rows.head
	}
	return blank
}

func stepRow(above, row, below *Row) *Row {
	return rule(add3(rowSums(above, 0), rowSums(row, 0), rowSums(below, 0)), row)
}

func generations(board *Board, n int, blank *Row) *Board {
	for ; n != 0; n-- {
		board = stepRows(blank, board, blank)
	}
	return board
}

func population(board *Board) int {
	acc := 0
	for ; board != nil; board = board.tail {
		for row := board.head; row != nil; row = row.tail {
			acc += row.head
		}
	}
	return acc
}

// A row of width cells with the given columns alive; cols is sorted.
func makeRow(col, width int, cols *Row) *Row {
	if col == width {
		return nil
	}
	if cols != nil && cols.head == col {
		return &Row{1, makeRow(col+1, width, cols.tail)}
	}
	return &Row{0, makeRow(col+1, width, cols)}
}

// The R-pentomino: .XX / XX. / .X. with its top left at (22, 22).
func startRow(r, width int) *Row {
	switch r {
	case 22:
		return makeRow(0, width, &Row{23, &Row{24, nil}})
	case 23:
		return makeRow(0, width, &Row{22, &Row{23, nil}})
	case 24:
		return makeRow(0, width, &Row{23, nil})
	}
	return zeros(width)
}

func start(r, size int) *Board {
	if r == size {
		return nil
	}
	return &Board{startRow(r, size), start(r+1, size)}
}

func main() {
	// The n is the last argument: under `yaegi run <path> <n>`,
	// os.Args still holds the interpreter's own "run" and path in front of it.
	n := 100
	if len(os.Args) > 1 {
		if v, err := strconv.Atoi(os.Args[len(os.Args)-1]); err == nil {
			n = v
		}
	}
	width := 48
	fmt.Println(population(generations(start(0, width), n, zeros(width))))
}
