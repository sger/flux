// Port of benchmarks/flux/pyth.flx.
package main

import (
	"fmt"
	"os"
	"strconv"
)

func foldInt(lo, hi, acc int, f func(i, acc int) int) int {
	for i := lo; i <= hi; i++ {
		acc = f(i, acc)
	}
	return acc
}

// f's second result says whether to go on, as Some and None do in Flux.
func foldWhile(lo, hi, acc int, f func(i, acc int) (int, bool)) int {
	for i := lo; i <= hi; i++ {
		next, ok := f(i, acc)
		if !ok {
			return acc
		}
		acc = next
	}
	return acc
}

func pyth(n int) int {
	return foldInt(1, n/3, 0, func(x, xcount int) int {
		xx := x * x
		return foldInt(x+1, n/2, xcount, func(y, ycount int) int {
			yy := y * y
			return foldWhile(y+1, n/2, ycount, func(z, zcount int) (int, bool) {
				zz := z * z
				if xx+yy == zz {
					return zcount + 1, true
				}
				return zcount, xx+yy >= zz && x+y+z <= n
			})
		})
	})
}

func main() {
	// The n is the last argument: under `yaegi run <path> <n>`,
	// os.Args still holds the interpreter's own "run" and path in front of it.
	n := 4000
	if len(os.Args) > 1 {
		if v, err := strconv.Atoi(os.Args[len(os.Args)-1]); err == nil {
			n = v
		}
	}
	fmt.Println(pyth(n))
}
