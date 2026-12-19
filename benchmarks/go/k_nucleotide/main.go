// Port of benchmarks/flux/k_nucleotide.flx: count every substring of length
// k in a DNA sequence, with a hash table per k, for k = 1, 2, 3, 4, 6, 12 and
// 18. Like the Flux program, it builds its sequence rather than reading
// fasta's output: n characters from fasta's Homo sapiens frequencies and
// generator, from seed 42, in upper case. It prints the 1- and 2-mers by
// count, highest first and then by name, and the counts of five fragments.
// The tables are Go maps keyed by string; a key is a substring of the
// sequence, which Go takes without copying.
package main

import (
	"fmt"
	"os"
	"sort"
	"strconv"
)

type freq struct {
	c byte
	p float64
}

// fasta's Homo sapiens frequencies.
var homoSapiens = []freq{
	{'A', 0.3029549426680}, {'C', 0.1979883004921},
	{'G', 0.1975473066391}, {'T', 0.3015094502008},
}

// Each probability replaced by the running sum, added in order, as fasta does.
func cumulative(fs []freq) []freq {
	out := make([]freq, len(fs))
	sum := 0.0
	for i, f := range fs {
		sum += f.p
		out[i] = freq{f.c, sum}
	}
	return out
}

func pick(fs []freq, r float64) byte {
	for _, f := range fs {
		if r < f.p {
			return f.c
		}
	}
	return fs[len(fs)-1].c
}

func sequence(fs []freq, seed, n int) string {
	buf := make([]byte, n)
	for i := range buf {
		seed = (seed*3877 + 29573) % 139968
		buf[i] = pick(fs, float64(seed)/139968.0)
	}
	return string(buf)
}

func frequencies(seq string, k int) map[string]int {
	table := map[string]int{}
	for i := 0; i <= len(seq)-k; i++ {
		table[seq[i:i+k]]++
	}
	return table
}

func sortedCounts(seq string, k int) {
	table := frequencies(seq, k)
	keys := make([]string, 0, len(table))
	for key := range table {
		keys = append(keys, key)
	}
	// Higher count first; on a tie, the name first in byte order.
	sort.Slice(keys, func(i, j int) bool {
		ci, cj := table[keys[i]], table[keys[j]]
		if ci == cj {
			return keys[i] < keys[j]
		}
		return ci > cj
	})
	for _, key := range keys {
		fmt.Println(key, table[key])
	}
}

func countOf(seq, fragment string) {
	table := frequencies(seq, len(fragment))
	fmt.Println(table[fragment], fragment)
}

func main() {
	// The n is the last argument: under `yaegi run <path> <n>`,
	// os.Args still holds the interpreter's own "run" and path in front of it.
	n := 10000
	if len(os.Args) > 1 {
		if v, err := strconv.Atoi(os.Args[len(os.Args)-1]); err == nil {
			n = v
		}
	}
	seq := sequence(cumulative(homoSapiens), 42, n)
	sortedCounts(seq, 1)
	sortedCounts(seq, 2)
	countOf(seq, "GGT")
	countOf(seq, "GGTA")
	countOf(seq, "GGTATT")
	countOf(seq, "GGTATTTTAATT")
	countOf(seq, "GGTATTTTAATTTATAGT")
}
