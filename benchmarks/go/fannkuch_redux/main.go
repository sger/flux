// Port of benchmarks/flux/fannkuch_redux.flx: for every permutation of
// 0..n-1, in the order the Benchmarks Game's reference programs visit them,
// flip the prefix whose length is the first element until that element is 0.
// It prints the checksum and the most flips any permutation took. The arrays
// are updated in place, and the flips work on a copy of the permutation.
package main

import (
	"fmt"
	"os"
	"strconv"
)

func flips(perm, work []int) int {
	copy(work, perm)
	n := 0
	for k := work[0]; k != 0; k = work[0] {
		for i, j := 0, k; i < j; i, j = i+1, j-1 {
			work[i], work[j] = work[j], work[i]
		}
		n++
	}
	return n
}

func run(n int) (int, int) {
	perm := make([]int, n)
	count := make([]int, n)
	work := make([]int, n)
	for i := range perm {
		perm[i] = i
		count[i] = i
	}
	checksum, most := 0, 0
	odd := false
	r := n
	for {
		for ; r != 1; r-- {
			count[r-1] = r
		}
		f := flips(perm, work)
		if odd {
			checksum -= f
		} else {
			checksum += f
		}
		if f > most {
			most = f
		}
		odd = !odd
		// The next permutation: rotate the first r+1 elements left by one
		// until a counter stays above zero.
		for r = 1; ; r++ {
			if r == n {
				return checksum, most
			}
			first := perm[0]
			copy(perm[:r], perm[1:r+1])
			perm[r] = first
			count[r]--
			if count[r] > 0 {
				break
			}
		}
	}
}

func main() {
	// The n is the last argument: under `yaegi run <path> <n>`,
	// os.Args still holds the interpreter's own "run" and path in front of it.
	n := 7
	if len(os.Args) > 1 {
		if v, err := strconv.Atoi(os.Args[len(os.Args)-1]); err == nil {
			n = v
		}
	}
	checksum, most := run(n)
	fmt.Println(checksum)
	fmt.Println(most)
}
