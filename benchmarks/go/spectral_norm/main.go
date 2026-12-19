// Port of benchmarks/flux/spectral_norm.flx: the spectral norm of the
// infinite matrix A(i, j) = 1 / ((i + j)(i + j + 1) / 2 + i + 1), cut to
// n x n, by ten rounds of the power method on A^T A. It prints
// round(norm * 1e9). The Flux program carries each index as a Float beside
// the Int; this port converts the Int, which gives the same value.
package main

import (
	"fmt"
	"math"
	"os"
	"strconv"
)

func a(fi, fj float64) float64 {
	return 1.0 / ((fi+fj)*(fi+fj+1.0)/2.0 + fi + 1.0)
}

// The float64 conversions around products stop the compiler fusing a
// multiply and an add into one instruction, which rounds differently from
// the Flux program.

// out[i] = sum over j of A(i, j) * u[j]
func times(u, out []float64) {
	for i := range out {
		fi := float64(i)
		sum := 0.0
		for j, uj := range u {
			sum += float64(a(fi, float64(j)) * uj)
		}
		out[i] = sum
	}
}

// out[i] = sum over j of A(j, i) * u[j]
func timesT(u, out []float64) {
	for i := range out {
		fi := float64(i)
		sum := 0.0
		for j, uj := range u {
			sum += float64(a(float64(j), fi) * uj)
		}
		out[i] = sum
	}
}

func timesAtA(u []float64) []float64 {
	tmp := make([]float64, len(u))
	out := make([]float64, len(u))
	times(u, tmp)
	timesT(tmp, out)
	return out
}

func dot(u, v []float64) float64 {
	sum := 0.0
	for i := range u {
		sum += float64(u[i] * v[i])
	}
	return sum
}

func power(n int) float64 {
	u := make([]float64, n)
	for i := range u {
		u[i] = 1.0
	}
	for round := 10; ; round-- {
		v := timesAtA(u)
		u = timesAtA(v)
		if round == 1 {
			return math.Sqrt(dot(u, v) / dot(v, v))
		}
	}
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
	fmt.Println(int64(math.Round(power(n) * 1e9)))
}
