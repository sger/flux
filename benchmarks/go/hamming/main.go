// Port of benchmarks/flux/hamming.flx.
package main

import (
	"fmt"
	"os"
	"strconv"
)

// A nil *List is the empty list. Lists are never mutated, and share their
// tails as the Flux program's do.
type List struct {
	head int
	tail *List
}

func merge(xs, ys *List) *List {
	if xs == nil {
		return ys
	}
	if ys == nil {
		return xs
	}
	if xs.head <= ys.head {
		return &List{xs.head, merge(xs.tail, ys)}
	}
	return &List{ys.head, merge(xs, ys.tail)}
}

// The elements of xs times p that stay within the limit.
func scale(xs *List, p, limit int) *List {
	if xs == nil || xs.head > limit/p {
		return nil
	}
	return &List{xs.head * p, scale(xs.tail, p, limit)}
}

// xs, and every product of an element with a power of p. It can't be called
// close, which is a built-in.
func closure(xs *List, p, limit int) *List {
	if xs == nil {
		return nil
	}
	return merge(xs, closure(scale(xs, p, limit), p, limit))
}

func hamming(limit int) *List {
	return closure(closure(closure(&List{1, nil}, 2, limit), 3, limit), 5, limit)
}

func sumMod(xs *List) int {
	acc := 0
	for ; xs != nil; xs = xs.tail {
		acc = (acc*31 + xs.head) % 1000000007
	}
	return acc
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
	total := 0
	for i := n; i > 0; i-- {
		total = (total + sumMod(hamming(100000000000000000-i))) % 1000000007
	}
	fmt.Println(total)
}
