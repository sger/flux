// Port of benchmarks/flux/fasta.flx: three DNA sequences in FASTA format, 60
// characters a line. ONE repeats the ALU string for 2n characters; TWO and
// THREE pick 3n and 5n characters at random, by the IUB and Homo sapiens
// frequencies, from the Benchmarks Game generator. The Flux program keeps the
// seed as a Float; every value it takes is an integer below 2^53, so this
// port's int seed gives the same r. Output goes through a bufio.Writer.
package main

import (
	"bufio"
	"os"
	"strconv"
)

const alu = "GGCCGGGCGCGGTGGCTCACGCCTGTAATCCCAGCACTTTGGGAGGCCGAGGCGGGCGGATCACCTGAGGTCAGGAGTTCGAGACCAGCCTGGCCAACATGGTGAAACCCCGTCTCTACTAAAAATACAAAAATTAGCCGGGCGTGGTGGCGCGCGCCTGTAATCCCAGCTACTCGGGAGGCTGAGGCAGGAGAATCGCTTGAACCCGGGAGGCGGAGGTTGCAGTGAGCCGAGATCGCGCCACTGCACTCCAGCCTGGGCGACAGAGCGAGACTCCGTCTCAAAAA"

// ALU twice, so a line that wraps past its end is one slice.
const aluTwice = alu + alu

type freq struct {
	c byte
	p float64
}

var iub = []freq{
	{'a', 0.27}, {'c', 0.12}, {'g', 0.12}, {'t', 0.27},
	{'B', 0.02}, {'D', 0.02}, {'H', 0.02}, {'K', 0.02}, {'M', 0.02},
	{'N', 0.02}, {'R', 0.02}, {'S', 0.02}, {'V', 0.02}, {'W', 0.02}, {'Y', 0.02},
}

var homoSapiens = []freq{
	{'a', 0.3029549426680}, {'c', 0.1979883004921},
	{'g', 0.1975473066391}, {'t', 0.3015094502008},
}

// Each probability replaced by the running sum, added in order.
func cumulative(fs []freq) []freq {
	out := make([]freq, len(fs))
	sum := 0.0
	for i, f := range fs {
		sum += f.p
		out[i] = freq{f.c, sum}
	}
	return out
}

// The first character whose running sum is above r; the last if none is.
func pick(fs []freq, r float64) byte {
	for _, f := range fs {
		if r < f.p {
			return f.c
		}
	}
	return fs[len(fs)-1].c
}

func nextSeed(seed int) int {
	return (seed*3877 + 29573) % 139968
}

func repeat(w *bufio.Writer, left int) {
	pos := 0
	for left > 0 {
		k := min(left, 60)
		w.WriteString(aluTwice[pos : pos+k])
		w.WriteByte('\n')
		pos = (pos + k) % len(alu)
		left -= k
	}
}

func random(w *bufio.Writer, fs []freq, seed, left int) int {
	line := make([]byte, 0, 61)
	for left > 0 {
		k := min(left, 60)
		line = line[:0]
		for i := 0; i < k; i++ {
			seed = nextSeed(seed)
			line = append(line, pick(fs, float64(seed)/139968.0))
		}
		line = append(line, '\n')
		w.Write(line)
		left -= k
	}
	return seed
}

func main() {
	// The n is the last argument: under `yaegi run <path> <n>`,
	// os.Args still holds the interpreter's own "run" and path in front of it.
	n := 1000
	if len(os.Args) > 1 {
		if v, err := strconv.Atoi(os.Args[len(os.Args)-1]); err == nil {
			n = v
		}
	}
	w := bufio.NewWriter(os.Stdout)
	defer w.Flush()
	w.WriteString(">ONE Homo sapiens alu\n")
	repeat(w, n*2)
	w.WriteString(">TWO IUB ambiguity codes\n")
	seed := random(w, cumulative(iub), 42, n*3)
	w.WriteString(">THREE Homo sapiens frequency\n")
	random(w, cumulative(homoSapiens), seed, n*5)
}
