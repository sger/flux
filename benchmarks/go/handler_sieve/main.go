// Port of benchmarks/flux/handler_sieve_direct.flx: Go has no effect
// handlers, so each number is tested against the primes found so far,
// newest first, as the handlers test it.
package main

import (
	"fmt"
	"os"
	"strconv"
)

func noDivisor(e int, found []int) bool {
	for j := len(found) - 1; j >= 0; j-- {
		if e%found[j] == 0 {
			return false
		}
	}
	return true
}

func main() {
	// The n is the last argument: under `yaegi run <path> <n>`,
	// os.Args still holds the interpreter's own "run" and path in front of it.
	n := 60000
	if len(os.Args) > 1 {
		if v, err := strconv.Atoi(os.Args[len(os.Args)-1]); err == nil {
			n = v
		}
	}
	var found []int
	acc := 0
	for i := 2; i < n; i++ {
		if noDivisor(i, found) {
			found = append(found, i)
			acc += i
		}
	}
	fmt.Println(acc)
}
