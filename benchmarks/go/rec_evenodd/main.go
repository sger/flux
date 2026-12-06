// Port of benchmarks/flux/rec_evenodd_direct.flx: sandmark's
// rec_seq_evenodd. Go doesn't eliminate tail calls, so each walk of the
// mutual recursion is a loop over the same n steps.
package main

import (
	"fmt"
	"os"
	"strconv"
)

// Where the walk from n ends: even(n) starts on true, odd(n) on false.
func walk(n int, start bool) bool {
	at := start
	for ; n != 0; n-- {
		at = !at
	}
	return at
}

func main() {
	// The n is the last argument: under `yaegi run <path> <n>`,
	// os.Args still holds the interpreter's own "run" and path in front of it.
	n := 500000000
	if len(os.Args) > 1 {
		if v, err := strconv.Atoi(os.Args[len(os.Args)-1]); err == nil {
			n = v
		}
	}
	fmt.Println(walk(n, true) && !walk(n, false))
}
