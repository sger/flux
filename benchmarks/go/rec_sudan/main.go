// Port of benchmarks/flux/rec_sudan_direct.flx: sandmark's rec_seq_sudan.
package main

import (
	"fmt"
	"os"
	"strconv"
)

func sudan(n, x, y int) int {
	if n == 0 {
		return x + y
	}
	if y == 0 {
		return x
	}
	inner := sudan(n, x, y-1)
	return sudan(n-1, inner, inner+y)
}

func main() {
	// The n is the last argument: under `yaegi run <path> <n>`,
	// os.Args still holds the interpreter's own "run" and path in front of it.
	n := 10000000
	if len(os.Args) > 1 {
		if v, err := strconv.Atoi(os.Args[len(os.Args)-1]); err == nil {
			n = v
		}
	}
	last := 0
	for k := 0; k < n; k++ {
		last = sudan(2, 2, 2)
	}
	fmt.Println(last)
}
