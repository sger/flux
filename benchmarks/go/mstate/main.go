// Port of benchmarks/flux/mstate_direct.flx: the state is the loop's
// counter, beside the step count.
package main

import (
	"fmt"
	"os"
	"strconv"
)

func main() {
	// The n is the last argument: under `yaegi run <path> <n>`,
	// os.Args still holds the interpreter's own "run" and path in front of it.
	n := 10100
	if len(os.Args) > 1 {
		if v, err := strconv.Atoi(os.Args[len(os.Args)-1]); err == nil {
			n = v
		}
	}
	i, c := n, 0
	for i != 0 {
		i--
		c++
	}
	fmt.Println(c)
}
