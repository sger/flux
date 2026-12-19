// Port of benchmarks/flux/constraints.flx: nofib's five n-queens solvers
// (bt, bm, bjbt, bjbt', fc), each written as the strict search its lazy
// passes force.
package main

import (
	"fmt"
	"os"
	"strconv"
)

// Variable := value. A State lists the assignments, the latest first.
type Asg struct {
	v, x int
}

// A nil list is empty. Lists are never mutated, and share their tails.
type State struct {
	head *Asg
	tail *State
}

type Ints struct {
	head int
	tail *Ints
}

// A nil *Conflict is Unknown; otherwise it is Known(cs).
type Conflict struct {
	cs *Ints
}

type Row struct {
	head *Conflict
	tail *Row
}

type Table struct {
	head *Row
	tail *Table
}

func abs(x int) int {
	if x < 0 {
		return -x
	}
	return x
}

// Whether two queens don't attack each other.
func rel(i, m, j, k int) bool {
	return m != k && abs(i-j) != abs(m-k)
}

func maxLevel(s *State) int {
	if s != nil {
		return s.head.v
	}
	return 0
}

func reverse(xs, acc *State) *State {
	for ; xs != nil; xs = xs.tail {
		acc = &State{xs.head, acc}
	}
	return acc
}

func elem(x int, xs *Ints) bool {
	for ; xs != nil; xs = xs.tail {
		if x == xs.head {
			return true
		}
	}
	return false
}

func appendInts(xs, ys *Ints) *Ints {
	if xs == nil {
		return ys
	}
	return &Ints{xs.head, appendInts(xs.tail, ys)}
}

// ys without the elements of xs.
func without(ys, xs *Ints) *Ints {
	if ys == nil {
		return nil
	}
	if elem(ys.head, xs) {
		return without(ys.tail, xs)
	}
	return &Ints{ys.head, without(ys.tail, xs)}
}

// Haskell's union, for lists without repeats.
func union(xs, ys *Ints) *Ints {
	return appendInts(xs, without(ys, xs))
}

func isConflict(c *Conflict) bool {
	return c != nil && c.cs != nil
}

func isSolution(c *Conflict) bool {
	return c != nil && c.cs == nil
}

func checkComplete(s *State, n int) *Conflict {
	if maxLevel(s) == n {
		return &Conflict{nil}
	}
	return nil
}

// The first earlier assignment, oldest first, that a conflicts with.
func firstConflict(i, m int, earlier *State) *Ints {
	for ; earlier != nil; earlier = earlier.tail {
		if !rel(i, m, earlier.head.v, earlier.head.x) {
			return &Ints{i, &Ints{earlier.head.v, nil}}
		}
	}
	return nil
}

func btLabel(s *State, n int) *Conflict {
	if s == nil {
		return nil
	}
	c := firstConflict(s.head.v, s.head.x, reverse(s.tail, nil))
	if c == nil {
		return checkComplete(s, n)
	}
	return &Conflict{c}
}

// Backtracking: the solutions below s, whose label is lab.
func bt(s *State, n int, lab *Conflict) int {
	if maxLevel(s) == n {
		if isSolution(lab) {
			return 1
		}
		return 0
	}
	acc := 0
	for j := 1; j <= n; j++ {
		acc += btChild(&State{&Asg{maxLevel(s) + 1, j}, s}, n)
	}
	return acc
}

func btChild(c *State, n int) int {
	lab := btLabel(c, n)
	if isConflict(lab) {
		return 0
	}
	return bt(c, n, lab)
}

// The table of conflicts: a row per variable, from a node's own, and in a
// row an entry per value, Known([earlier, var]) once an earlier assignment
// rules the value out.
func unknowns(k int) *Row {
	if k == 0 {
		return nil
	}
	return &Row{nil, unknowns(k - 1)}
}

func emptyRows(k, n int) *Table {
	if k == 0 {
		return nil
	}
	return &Table{unknowns(n), emptyRows(k-1, n)}
}

func emptyTable(n int) *Table {
	return &Table{nil, emptyRows(n, n)}
}

func mark(c *Conflict, v, x, vr, val int) *Conflict {
	if c == nil {
		if rel(v, x, vr, val) {
			return nil
		}
		return &Conflict{&Ints{v, &Ints{vr, nil}}}
	}
	return c
}

func fillRow(v, x int, row *Row, vr, val int) *Row {
	if row == nil {
		return nil
	}
	return &Row{mark(row.head, v, x, vr, val), fillRow(v, x, row.tail, vr, val+1)}
}

func fillRows(v, x int, rows *Table, vr int) *Table {
	if rows == nil {
		return nil
	}
	return &Table{fillRow(v, x, rows.head, vr, 1), fillRows(v, x, rows.tail, vr+1)}
}

// The table for s's children: the rows after s's own, marked with what s's
// latest assignment rules out.
func fill(s *State, rows *Table) *Table {
	if s == nil {
		return rows
	}
	return fillRows(s.head.v, s.head.x, rows, s.head.v+1)
}

func tail(rows *Table) *Table {
	if rows != nil {
		return rows.tail
	}
	return nil
}

func nth(row *Row, i int) *Conflict {
	for ; row != nil; row = row.tail {
		if i == 0 {
			return row.head
		}
		i--
	}
	return nil
}

// bm's label: the table's entry for s's latest assignment, or whether s is
// complete.
func cached(s *State, tbl *Table, n int) *Conflict {
	if s == nil {
		return nil
	}
	if tbl != nil {
		if c := nth(tbl.head, s.head.x-1); c != nil {
			return c
		}
	}
	return checkComplete(s, n)
}

func allConflicts(row *Row) bool {
	for ; row != nil; row = row.tail {
		if !isConflict(row.head) {
			return false
		}
	}
	return true
}

func collect(row *Row) *Ints {
	if row == nil || row.head == nil {
		return nil
	}
	return union(row.head.cs, collect(row.tail))
}

// fc's label: a conflict made of the first row of the table whose every
// value is ruled out, or else bm's.
func wiped(tbl *Table, c *Conflict) *Conflict {
	for ; tbl != nil; tbl = tbl.tail {
		if allConflicts(tbl.head) {
			return &Conflict{collect(tbl.head)}
		}
	}
	return c
}

func tabLabel(s *State, tbl *Table, n int, fc bool) *Conflict {
	if fc {
		return wiped(tbl, cached(s, tbl, n))
	}
	return cached(s, tbl, n)
}

// Backmarking, or with fc forward checking: the solutions below s.
func tab(s *State, tbl *Table, n int, fc bool, lab *Conflict) int {
	if maxLevel(s) == n {
		if isSolution(lab) {
			return 1
		}
		return 0
	}
	ctbl := fill(s, tail(tbl))
	acc := 0
	for j := 1; j <= n; j++ {
		acc += tabChild(&State{&Asg{maxLevel(s) + 1, j}, s}, ctbl, n, fc)
	}
	return acc
}

func tabChild(c *State, ctbl *Table, n int, fc bool) int {
	lab := tabLabel(c, ctbl, n, fc)
	if isConflict(lab) {
		return 0
	}
	return tab(c, ctbl, n, fc, lab)
}

// Backjumping: s's label after bj, and if the label is no conflict, the
// solutions below s.
func bj(s *State, n int) (*Ints, int) {
	if lab := btLabel(s, n); lab != nil {
		if maxLevel(s) == n && lab.cs == nil {
			return lab.cs, 1
		}
		return lab.cs, 0
	}
	return combine(s, n)
}

// nofib's combine over s's children: the first child whose conflict set
// leaves its own variable out gives s its label; else the union of them all.
func combine(s *State, n int) (*Ints, int) {
	var acc *Ints
	for j := 1; j <= n; j++ {
		cs, count := bj(&State{&Asg{maxLevel(s) + 1, j}, s}, n)
		if elem(maxLevel(s)+1, cs) {
			acc = union(cs, acc)
		} else if cs == nil {
			return nil, count + bjRest(s, n, j+1)
		} else {
			return cs, 0
		}
	}
	return acc, 0
}

// The solutions below s's children from the j-th on, which the search
// reaches once s is kept.
func bjRest(s *State, n, j int) int {
	acc := 0
	for ; j <= n; j++ {
		acc += kept(bj(&State{&Asg{maxLevel(s) + 1, j}, s}, n))
	}
	return acc
}

func kept(cs *Ints, count int) int {
	if cs == nil {
		return count
	}
	return 0
}

// The root is never pruned, so the search reaches all its children whatever
// its label. bj' keeps no children under a conflict, the root's included.
func bjRoot(n int, prime bool) int {
	for j := 1; j <= n; j++ {
		cs, count := bj(&State{&Asg{1, j}, nil}, n)
		if elem(1, cs) {
			continue
		}
		if cs == nil {
			return count + bjRest(nil, n, j+1)
		}
		if prime {
			return 0
		}
		return bjRest(nil, n, j+1)
	}
	return 0
}

func solveAll(n int) int {
	t := emptyTable(n)
	return bt(nil, n, nil) + tab(nil, t, n, false, nil) + bjRoot(n, false) + bjRoot(n, true) +
		tab(nil, t, n, true, &Conflict{nil})
}

func main() {
	// The n is the last argument: under `yaegi run <path> <n>`,
	// os.Args still holds the interpreter's own "run" and path in front of it.
	n := 10
	if len(os.Args) > 1 {
		if v, err := strconv.Atoi(os.Args[len(os.Args)-1]); err == nil {
			n = v
		}
	}
	acc := 0
	for i := n; i > 0; i-- {
		acc += solveAll(6 + i%3)
	}
	fmt.Println(acc)
}
