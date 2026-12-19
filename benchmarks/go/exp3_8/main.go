// Port of benchmarks/flux/exp3_8.flx: 3^8 in Peano naturals, n times.
package main

import (
	"fmt"
	"os"
	"strconv"
)

// A nil *Nat is Z; a Nat is S of its predecessor. Never mutated, so tails
// are shared.
type Nat struct {
	p *Nat
}

func add(x, y *Nat) *Nat {
	if x == nil {
		return y
	}
	return &Nat{add(x.p, y)}
}

// x * y + acc
func mul(x, y, acc *Nat) *Nat {
	for ; y != nil; y = y.p {
		acc = add(x, acc)
	}
	return acc
}

// x ^ y * acc
func pow(x, y, acc *Nat) *Nat {
	for ; y != nil; y = y.p {
		acc = mul(x, acc, nil)
	}
	return acc
}

func fromInt(n int) *Nat {
	if n < 1 {
		return nil
	}
	return &Nat{fromInt(n - 1)}
}

func toInt(x *Nat) int {
	acc := 0
	for ; x != nil; x = x.p {
		acc++
	}
	return acc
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
	acc := 0
	for i := n; i > 0; i-- {
		r := pow(fromInt(3), fromInt(8), fromInt(1+i%2))
		acc = (acc + toInt(r)) % 1000000007
	}
	fmt.Println(acc)
}
