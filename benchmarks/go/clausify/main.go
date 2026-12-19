// Port of benchmarks/flux/clausify.flx: a formula to clausal form, by
// rewriting it in passes.
package main

import (
	"fmt"
	"os"
	"strconv"
)

const (
	fSym = iota
	fNot
	fDis
	fCon
	fImp
	fEqv
)

// Formula is a tagged node: Sym uses s, Not uses p, the binary forms use p
// and q. Nodes are never mutated, so subformulas are shared.
type Formula struct {
	kind int
	s    int
	p    *Formula
	q    *Formula
}

func sym(s int) *Formula         { return &Formula{kind: fSym, s: s} }
func not(p *Formula) *Formula    { return &Formula{kind: fNot, p: p} }
func dis(p, q *Formula) *Formula { return &Formula{kind: fDis, p: p, q: q} }
func con(p, q *Formula) *Formula { return &Formula{kind: fCon, p: p, q: q} }
func imp(p, q *Formula) *Formula { return &Formula{kind: fImp, p: p, q: q} }
func eqv(p, q *Formula) *Formula { return &Formula{kind: fEqv, p: p, q: q} }

// A nil list is empty. Lists are never mutated, and share their tails.
type Ints struct {
	head int
	tail *Ints
}

type Formulas struct {
	head *Formula
	tail *Formulas
}

// The symbols on the left of <= and on its right, each sorted.
type Clause struct {
	pos, neg *Ints
}

type Clauses struct {
	head *Clause
	tail *Clauses
}

// Eliminate => and =.
func elim(f *Formula) *Formula {
	switch f.kind {
	case fSym:
		return sym(f.s)
	case fNot:
		return not(elim(f.p))
	case fDis:
		return dis(elim(f.p), elim(f.q))
	case fCon:
		return con(elim(f.p), elim(f.q))
	case fImp:
		return dis(not(elim(f.p)), elim(f.q))
	default:
		return con(elim(imp(f.p, f.q)), elim(imp(f.q, f.p)))
	}
}

// Push negations down to the symbols.
func negin(f *Formula) *Formula {
	switch f.kind {
	case fNot:
		switch g := f.p; g.kind {
		case fDis:
			return con(negin(not(g.p)), negin(not(g.q)))
		case fCon:
			return dis(negin(not(g.p)), negin(not(g.q)))
		case fNot:
			return negin(g.p)
		}
	case fDis:
		return dis(negin(f.p), negin(f.q))
	case fCon:
		return con(negin(f.p), negin(f.q))
	}
	return f
}

func conjunct(f *Formula) bool {
	return f.kind == fCon
}

// Push disjunctions below conjunctions.
func disin(f *Formula) *Formula {
	switch f.kind {
	case fDis:
		p, q := f.p, f.q
		if q.kind == fCon {
			return con(disin(dis(p, q.p)), disin(dis(p, q.q)))
		}
		if p.kind == fCon {
			return con(disin(dis(p.p, q)), disin(dis(p.q, q)))
		}
		return disinParts(disin(p), disin(q))
	case fCon:
		return con(disin(f.p), disin(f.q))
	}
	return f
}

func disinParts(dp, dq *Formula) *Formula {
	if conjunct(dp) || conjunct(dq) {
		return disin(dis(dp, dq))
	}
	return dis(dp, dq)
}

// The conjuncts, onto acc.
func split(f *Formula, acc *Formulas) *Formulas {
	if f.kind == fCon {
		return split(f.p, split(f.q, acc))
	}
	return &Formulas{f, acc}
}

// x into a sorted list, once.
func insert(x int, xs *Ints) *Ints {
	if xs == nil {
		return &Ints{x, nil}
	}
	y := xs.head
	if x < y {
		return &Ints{x, xs}
	}
	if x > y {
		return &Ints{y, insert(x, xs.tail)}
	}
	return xs
}

func clause(f *Formula, c *Clause) *Clause {
	switch f.kind {
	case fDis:
		return clause(f.p, clause(f.q, c))
	case fSym:
		return &Clause{insert(f.s, c.pos), c.neg}
	case fNot:
		if f.p.kind == fSym {
			return &Clause{c.pos, insert(f.p.s, c.neg)}
		}
	}
	return c
}

func member(x int, xs *Ints) bool {
	for ; xs != nil; xs = xs.tail {
		if x == xs.head {
			return true
		}
	}
	return false
}

// Whether a symbol is on both sides.
func taut(pos, neg *Ints) bool {
	for ; pos != nil; pos = pos.tail {
		if member(pos.head, neg) {
			return true
		}
	}
	return false
}

func compareLists(xs, ys *Ints) int {
	for {
		if xs == nil {
			if ys == nil {
				return 0
			}
			return -1
		}
		if ys == nil {
			return 1
		}
		if xs.head < ys.head {
			return -1
		}
		if xs.head > ys.head {
			return 1
		}
		xs, ys = xs.tail, ys.tail
	}
}

func compareClauses(a, b *Clause) int {
	if c := compareLists(a.pos, b.pos); c != 0 {
		return c
	}
	return compareLists(a.neg, b.neg)
}

// c into a sorted list of clauses, once.
func insertClause(c *Clause, cs *Clauses) *Clauses {
	if cs == nil {
		return &Clauses{c, nil}
	}
	o := compareClauses(c, cs.head)
	if o < 0 {
		return &Clauses{c, cs}
	}
	if o > 0 {
		return &Clauses{cs.head, insertClause(c, cs.tail)}
	}
	return cs
}

// The clauses of the conjuncts that aren't tautologies, sorted, from the
// last conjunct to the first.
func unicl(fs *Formulas) *Clauses {
	if fs == nil {
		return nil
	}
	return addClause(clause(fs.head, &Clause{nil, nil}), unicl(fs.tail))
}

func addClause(c *Clause, x *Clauses) *Clauses {
	if taut(c.pos, c.neg) {
		return x
	}
	return insertClause(c, x)
}

func hashList(xs *Ints, acc int) int {
	for ; xs != nil; xs = xs.tail {
		acc = (acc*31 + xs.head + 1) % 1000000007
	}
	return acc
}

func hashClauses(cs *Clauses) int {
	acc := 0
	for ; cs != nil; cs = cs.tail {
		acc = hashList(cs.head.neg, hashList(cs.head.pos, acc)*7+3)
	}
	return acc
}

func formula(s int) *Formula {
	a := sym(s)
	three := eqv(a, eqv(a, a))
	return eqv(three, eqv(three, three))
}

func clausify(f *Formula) *Clauses {
	return unicl(split(disin(negin(elim(f))), nil))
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
		acc = (acc + hashClauses(clausify(formula(i%26)))) % 1000000007
	}
	fmt.Println(acc)
}
