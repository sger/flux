// Port of benchmarks/flux/knights.flx: knight's tours of an 8 x 8 board by
// Warnsdorff's rule, with the visited squares kept as a list.
package main

import (
	"fmt"
	"os"
	"strconv"
)

// A nil *Moves or *Path is the empty list. Neither is ever mutated, so
// paths share their tails.
type Moves struct {
	dr, dc int
	tail   *Moves
}

type Path struct {
	head int
	tail *Path
}

var moves = &Moves{1, 2, &Moves{2, 1, &Moves{2, -1, &Moves{1, -2,
	&Moves{-1, -2, &Moves{-2, -1, &Moves{-2, 1, &Moves{-1, 2, nil}}}}}}}}

func member(x int, xs *Path) bool {
	for ; xs != nil; xs = xs.tail {
		if x == xs.head {
			return true
		}
	}
	return false
}

// Whether the knight can land on (r, c): on the board and not yet visited.
func free(r, c, n int, path *Path) bool {
	return r >= 0 && r < n && c >= 0 && c < n && !member(r*n+c, path)
}

func degree(r, c, n int, path *Path) int {
	acc := 0
	for ms := moves; ms != nil; ms = ms.tail {
		if free(r+ms.dr, c+ms.dc, n, path) {
			acc++
		}
	}
	return acc
}

// The free square with the fewest onward moves, or -1 if there is none.
func best(r, c, n int, path *Path) int {
	sq, deg := -1, 9
	for ms := moves; ms != nil; ms = ms.tail {
		if free(r+ms.dr, c+ms.dc, n, path) {
			d := degree(r+ms.dr, c+ms.dc, n, path)
			if d < deg {
				sq, deg = (r+ms.dr)*n+c+ms.dc, d
			}
		}
	}
	return sq
}

func tour(sq, n int, path *Path) *Path {
	for {
		next := best(sq/n, sq%n, n, path)
		if next < 0 {
			return path
		}
		sq, path = next, &Path{next, path}
	}
}

func hash(path *Path) int {
	acc := 0
	for ; path != nil; path = path.tail {
		acc = (acc*67 + path.head + 1) % 1000000007
	}
	return acc
}

func main() {
	// The n is the last argument: under `yaegi run <path> <n>`,
	// os.Args still holds the interpreter's own "run" and path in front of it.
	n := 10
	if len(os.Args) > 1 {
		if v, err := strconv.Atoi(os.Args[len(os.Args)-1]); err == nil {
			n = v
		}
	}
	acc := 0
	for i := n; i > 0; i-- {
		start := i % 64
		acc = (acc + hash(tour(start, 8, &Path{start, nil}))) % 1000000007
	}
	fmt.Println(acc)
}
