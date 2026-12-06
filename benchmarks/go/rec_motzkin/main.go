// Port of benchmarks/flux/rec_motzkin_direct.flx: sandmark's
// rec_seq_motzkin.
package main

import (
	"fmt"
	"os"
	"strconv"
)

func sum(f func(int) int, i, stop, acc int) int {
	if i > stop {
		return acc
	}
	return sum(f, i+1, stop, acc+f(i))
}

func motz(n int) int {
	if n <= 1 {
		return 1
	}
	limit := n - 2
	product := func(i int) int { return motz(i) * motz(limit-i) }
	return motz(n-1) + sum(product, 0, limit, 0)
}

func main() {
	// The n is the last argument: under `yaegi run <path> <n>`,
	// os.Args still holds the interpreter's own "run" and path in front of it.
	n := 21
	if len(os.Args) > 1 {
		if v, err := strconv.Atoi(os.Args[len(os.Args)-1]); err == nil {
			n = v
		}
	}
	fmt.Println(motz(n))
}
