// Port of benchmarks/flux/mandelbrot.flx: the Mandelbrot set on an n x n
// grid over [-1.5, 0.5] x [-1, 1], 50 iterations a point, packed eight
// pixels to a byte, most significant bit first, each row padded to a whole
// byte. It prints a hash of the bytes, not a PBM file. The Flux program
// carries the coordinates as Floats beside the Ints; this port converts the
// Ints, which gives the same values.
package main

import (
	"fmt"
	"os"
	"strconv"
)

const hashMod = 1000000007

// 1 if the point stays bounded for 50 iterations, else 0. The float64
// conversion stops the compiler fusing 2 zr zi + ci into one instruction,
// which rounds differently from the Flux program.
func point(cr, ci float64) int {
	zr, zi, tr, ti := 0.0, 0.0, 0.0, 0.0
	for k := 50; ; k-- {
		if tr+ti > 4.0 {
			return 0
		}
		if k == 0 {
			return 1
		}
		zi = float64(2.0*zr*zi) + ci
		zr = tr - ti + cr
		tr = float64(zr * zr)
		ti = float64(zi * zi)
	}
}

func mandelbrot(n int) int {
	fn := float64(n)
	h := 0
	for y := 0; y < n; y++ {
		ci := 2.0*float64(y)/fn - 1.0
		b, bits := 0, 0
		for x := 0; x < n; x++ {
			cr := 2.0*float64(x)/fn - 1.5
			b = b*2 + point(cr, ci)
			if bits == 7 {
				h = (h*31 + b) % hashMod
				b, bits = 0, 0
			} else {
				bits++
			}
		}
		if bits != 0 {
			h = (h*31 + b<<(8-bits)) % hashMod
		}
	}
	return h
}

func main() {
	// The n is the last argument: under `yaegi run <path> <n>`,
	// os.Args still holds the interpreter's own "run" and path in front of it.
	n := 200
	if len(os.Args) > 1 {
		if v, err := strconv.Atoi(os.Args[len(os.Args)-1]); err == nil {
			n = v
		}
	}
	fmt.Println(mandelbrot(n))
}
