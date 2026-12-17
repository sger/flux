// Port of benchmarks/flux/lookup.flx.
package main

import (
	"fmt"
	"os"
	"strconv"
)

// A nil *List is the empty list.
type List struct {
	head int
	tail *List
}

func lookup(xs *List, pred func(int) bool) (int, bool) {
	for ; xs != nil; xs = xs.tail {
		if pred(xs.head) {
			return xs.head, true
		}
	}
	return 0, false
}

func main() {
	// The n is the last argument: under `yaegi run <path> <n>`,
	// os.Args still holds the interpreter's own "run" and path in front of it.
	n := 1000
	if len(os.Args) > 1 {
		if v, err := strconv.Atoi(os.Args[len(os.Args)-1]); err == nil {
			n = v
		}
	}
	var xs *List
	for x := 1000000; x >= 1; x-- {
		xs = &List{x, xs}
	}
	found := 0
	for i := n; i > 0; i-- {
		if _, ok := lookup(xs, func(x int) bool { return x+i == 0 }); ok {
			found++
		}
	}
	fmt.Println(found)
}
