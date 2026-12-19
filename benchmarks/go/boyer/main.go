// Port of benchmarks/flux/boyer.flx: nofib's boyer, rewriting a theorem with
// a table of lemmas until it is a tautology of nested ifs.
package main

import (
	"fmt"
	"os"
	"strconv"
)

// Term is Var(id) when isVar, else Fun(id, args). Terms are never mutated,
// so subterms are shared.
type Term struct {
	isVar bool
	id    int
	args  *Terms
}

// A nil list is empty. Lists are never mutated, and share their tails.
type Terms struct {
	head *Term
	tail *Terms
}

type Lemma struct {
	lhs, rhs *Term
}

type Lemmas struct {
	head *Lemma
	tail *Lemmas
}

type Bind struct {
	v int
	t *Term
}

type Binds struct {
	head *Bind
	tail *Binds
}

func list(ts ...*Term) *Terms {
	var l *Terms
	for i := len(ts) - 1; i >= 0; i-- {
		l = &Terms{ts[i], l}
	}
	return l
}

func fun(id int, ts ...*Term) *Term { return &Term{id: id, args: list(ts...)} }

// Variables: a b c d x y z u w are 0 to 8. Symbols start at 9, in nofib's
// order, as benchmarks/flux/boyer.flx numbers them.
var (
	va = &Term{isVar: true, id: 0}
	vb = &Term{isVar: true, id: 1}
	vc = &Term{isVar: true, id: 2}
	vd = &Term{isVar: true, id: 3}
	vx = &Term{isVar: true, id: 4}
	vy = &Term{isVar: true, id: 5}
	vz = &Term{isVar: true, id: 6}
	vu = &Term{isVar: true, id: 7}
	vw = &Term{isVar: true, id: 8}

	kFalse = fun(20)
	kFour  = fun(21)
	kNil   = fun(33)
	kOne   = fun(38)
	kTrue  = fun(46)
	kTwo   = fun(47)
	kZero  = fun(48)
)

func add1(a *Term) *Term          { return fun(9, a) }
func and(a, b *Term) *Term        { return fun(10, a, b) }
func appendT(a, b *Term) *Term    { return fun(11, a, b) }
func cons(a, b *Term) *Term       { return fun(12, a, b) }
func consp(a *Term) *Term         { return fun(13, a) }
func difference(a, b *Term) *Term { return fun(14, a, b) }
func divides(a, b *Term) *Term    { return fun(15, a, b) }
func equal(a, b *Term) *Term      { return fun(16, a, b) }
func even(a *Term) *Term          { return fun(17, a) }
func exp(a, b *Term) *Term        { return fun(18, a, b) }
func f(a *Term) *Term             { return fun(19, a) }
func gcd(a, b *Term) *Term        { return fun(22, a, b) }
func greatereqp(a, b *Term) *Term { return fun(23, a, b) }
func greaterp(a, b *Term) *Term   { return fun(24, a, b) }
func if_(a, b, c *Term) *Term     { return fun(25, a, b, c) }
func iff(a, b *Term) *Term        { return fun(26, a, b) }
func implies(a, b *Term) *Term    { return fun(27, a, b) }
func length(a *Term) *Term        { return fun(28, a) }
func lesseqp(a, b *Term) *Term    { return fun(29, a, b) }
func lessp(a, b *Term) *Term      { return fun(30, a, b) }
func listp(a *Term) *Term         { return fun(31, a) }
func member(a, b *Term) *Term     { return fun(32, a, b) }
func nilp(a *Term) *Term          { return fun(34, a) }
func nlistp(a *Term) *Term        { return fun(35, a) }
func not(a *Term) *Term           { return fun(36, a) }
func odd(a *Term) *Term           { return fun(37, a) }
func or(a, b *Term) *Term         { return fun(39, a, b) }
func plus(a, b *Term) *Term       { return fun(40, a, b) }
func quotient(a, b *Term) *Term   { return fun(41, a, b) }
func remainder(a, b *Term) *Term  { return fun(42, a, b) }
func reverse(a *Term) *Term       { return fun(43, a) }
func sub1(a *Term) *Term          { return fun(44, a) }
func times(a, b *Term) *Term      { return fun(45, a, b) }
func zerop(a *Term) *Term         { return fun(49, a) }

func lemmas(ls ...*Lemma) *Lemmas {
	var l *Lemmas
	for i := len(ls) - 1; i >= 0; i-- {
		l = &Lemmas{ls[i], l}
	}
	return l
}

func lm(lhs, rhs *Term) *Lemma { return &Lemma{lhs, rhs} }

func lemmasOf(id int) *Lemmas {
	switch id {
	case 10:
		return lemmas(lm(and(vx, vy), if_(vx, if_(vy, kTrue, kFalse), kFalse)))
	case 11:
		return lemmas(lm(appendT(appendT(vx, vy), vz), appendT(vx, appendT(vy, vz))))
	case 13:
		return lemmas(lm(consp(cons(vx, vy)), kTrue))
	case 14:
		return lemmas(
			lm(difference(vx, vx), kZero),
			lm(difference(plus(vx, vy), vx), vy),
			lm(difference(plus(vy, vx), vx), vy),
			lm(difference(plus(vx, vy), plus(vx, vz)), difference(vy, vz)),
			lm(difference(plus(vy, plus(vx, vz)), vx), plus(vy, vz)),
			lm(difference(add1(plus(vy, vz)), vz), add1(vy)),
			lm(difference(add1(add1(vx)), kTwo), vx),
		)
	case 15:
		return lemmas(lm(divides(vx, vy), zerop(remainder(vy, vx))))
	case 16:
		return lemmas(
			lm(equal(plus(vx, vy), kZero), and(zerop(vx), zerop(vy))),
			lm(equal(plus(vx, vy), plus(vx, vz)), equal(vy, vz)),
			lm(equal(kZero, difference(vx, vy)), not(lessp(vy, vx))),
			lm(equal(vx, difference(vx, vy)), or(equal(vx, kZero), zerop(vy))),
			lm(equal(times(vx, vy), kZero), or(zerop(vx), zerop(vy))),
			lm(equal(appendT(vx, vy), appendT(vx, vz)), equal(vy, vz)),
			lm(equal(vy, times(vx, vy)), or(equal(vy, kZero), equal(vx, kOne))),
			lm(equal(vx, times(vx, vy)), or(equal(vx, kZero), equal(vy, kOne))),
			lm(equal(times(vx, vy), kOne), and(equal(vx, kOne), equal(vy, kOne))),
			lm(
				equal(difference(vx, vy), difference(vz, vy)),
				if_(lessp(vx, vy), not(lessp(vy, vz)), if_(lessp(vz, vy), not(lessp(vy, vx)), equal(vx, vz))),
			),
			lm(equal(lessp(vx, vy), vz), if_(lessp(vx, vy), equal(kTrue, vz), equal(kFalse, vz))),
		)
	case 17:
		return lemmas(lm(even(vx), if_(zerop(vx), kTrue, odd(sub1(vx)))))
	case 18:
		return lemmas(
			lm(exp(vx, plus(vy, vz)), times(exp(vx, vy), exp(vx, vz))),
			lm(exp(vx, times(vy, vz)), exp(exp(vx, vy), vz)),
		)
	case 21:
		return lemmas(lm(kFour, add1(add1(kTwo))))
	case 22:
		return lemmas(
			lm(gcd(vx, vy), gcd(vy, vx)),
			lm(gcd(times(vx, vz), times(vy, vz)), times(vz, gcd(vx, vy))),
		)
	case 23:
		return lemmas(lm(greatereqp(vx, vy), not(lessp(vx, vy))))
	case 24:
		return lemmas(lm(greaterp(vx, vy), lessp(vy, vx)))
	case 25:
		return lemmas(lm(if_(if_(vx, vy, vz), vu, vw), if_(vx, if_(vy, vu, vw), if_(vz, vu, vw))))
	case 26:
		return lemmas(lm(iff(vx, vy), and(implies(vx, vy), implies(vy, vx))))
	case 27:
		return lemmas(lm(implies(vx, vy), if_(vx, if_(vy, kTrue, kFalse), kTrue)))
	case 28:
		return lemmas(
			lm(length(reverse(vx)), length(vx)),
			lm(length(cons(vx, cons(vy, cons(vz, cons(vu, vw))))), plus(kFour, length(vw))),
		)
	case 29:
		return lemmas(lm(lesseqp(vx, vy), not(lessp(vy, vx))))
	case 30:
		return lemmas(
			lm(lessp(remainder(vx, vy), vy), not(zerop(vy))),
			lm(lessp(quotient(vx, vy), vx), and(not(zerop(vx)), lessp(kOne, vy))),
			lm(lessp(plus(vx, vy), plus(vx, vz)), lessp(vy, vz)),
			lm(lessp(times(vx, vz), times(vy, vz)), and(not(zerop(vz)), lessp(vx, vy))),
			lm(lessp(vy, plus(vx, vy)), not(zerop(vx))),
		)
	case 31:
		return lemmas(lm(listp(vx), or(nilp(vx), consp(vx))))
	case 32:
		return lemmas(
			lm(member(vx, appendT(vy, vz)), or(member(vx, vy), member(vx, vz))),
			lm(member(vx, reverse(vy)), member(vx, vy)),
		)
	case 34:
		return lemmas(lm(nilp(vx), equal(vx, kNil)))
	case 35:
		return lemmas(lm(nlistp(vx), not(listp(vx))))
	case 36:
		return lemmas(lm(not(vx), if_(vx, kFalse, kTrue)))
	case 37:
		return lemmas(lm(odd(vx), even(sub1(vx))))
	case 38:
		return lemmas(lm(kOne, add1(kZero)))
	case 39:
		return lemmas(lm(or(vx, vy), if_(vx, kTrue, if_(vy, kTrue, kFalse))))
	case 40:
		return lemmas(
			lm(plus(plus(vx, vy), vz), plus(vx, plus(vy, vz))),
			lm(plus(remainder(vx, vy), times(vy, quotient(vx, vy))), vx),
			lm(plus(vx, add1(vy)), add1(plus(vx, vy))),
		)
	case 41:
		return lemmas(
			lm(quotient(plus(vx, plus(vx, vy)), kTwo), plus(vx, quotient(vy, kTwo))),
			lm(quotient(times(vy, vx), vy), if_(zerop(vy), kZero, vx)),
		)
	case 42:
		return lemmas(
			lm(remainder(vx, kOne), kZero),
			lm(remainder(vx, vx), kZero),
			lm(remainder(times(vx, vy), vx), kZero),
			lm(remainder(times(vx, vy), vy), kZero),
		)
	case 43:
		return lemmas(lm(reverse(appendT(vx, vy)), appendT(reverse(vy), reverse(vx))))
	case 44:
		return lemmas(lm(sub1(add1(vx)), vx))
	case 45:
		return lemmas(
			lm(times(vx, plus(vy, vz)), plus(times(vx, vy), times(vx, vz))),
			lm(times(times(vx, vy), vz), times(vx, times(vy, vz))),
			lm(times(vx, difference(vy, vz)), difference(times(vy, vx), times(vz, vx))),
			lm(times(vx, add1(vy)), plus(vx, times(vx, vy))),
		)
	case 47:
		return lemmas(lm(kTwo, add1(kOne)))
	case 49:
		return lemmas(lm(zerop(vx), equal(vx, kZero)))
	}
	return nil
}

func buildTable() []*Lemmas {
	var table []*Lemmas
	for id := 0; id < 50; id++ {
		table = append(table, lemmasOf(id))
	}
	return table
}

func termEq(a, b *Term) bool {
	if a.isVar {
		return b.isVar && a.id == b.id
	}
	return !b.isVar && a.id == b.id && termsEq(a.args, b.args)
}

func termsEq(xs, ys *Terms) bool {
	for ; xs != nil; xs, ys = xs.tail, ys.tail {
		if ys == nil || !termEq(xs.head, ys.head) {
			return false
		}
	}
	return ys == nil
}

func find(v int, subst *Binds) (*Term, bool) {
	for ; subst != nil; subst = subst.tail {
		if subst.head.v == v {
			return subst.head.t, true
		}
	}
	return nil, false
}

// Match term1 against the pattern term2, whose variables subst may bind.
// The bool is false for Fail.
func unify1(term1, term2 *Term, subst *Binds) (*Binds, bool) {
	if term2.isVar {
		if t, ok := find(term2.id, subst); ok {
			return subst, termEq(term1, t)
		}
		return &Binds{&Bind{term2.id, term1}, subst}, true
	}
	if !term1.isVar && term1.id == term2.id {
		return unifyList(term1.args, term2.args, subst)
	}
	return nil, false
}

func unifyList(ts1, ts2 *Terms, subst *Binds) (*Binds, bool) {
	for ; ts1 != nil; ts1, ts2 = ts1.tail, ts2.tail {
		if ts2 == nil {
			return nil, false
		}
		s, ok := unify1(ts1.head, ts2.head, subst)
		if !ok {
			return nil, false
		}
		subst = s
	}
	return subst, ts2 == nil
}

func applySubst(subst *Binds, term *Term) *Term {
	if term.isVar {
		if t, ok := find(term.id, subst); ok {
			return t
		}
		return term
	}
	return &Term{id: term.id, args: applyList(subst, term.args)}
}

func applyList(subst *Binds, ts *Terms) *Terms {
	if ts == nil {
		return nil
	}
	return &Terms{applySubst(subst, ts.head), applyList(subst, ts.tail)}
}

func rewrite(term *Term, table []*Lemmas) *Term {
	if term.isVar {
		return term
	}
	return rewriteWith(&Term{id: term.id, args: rewriteList(term.args, table)}, table[term.id], table)
}

func rewriteList(ts *Terms, table []*Lemmas) *Terms {
	if ts == nil {
		return nil
	}
	return &Terms{rewrite(ts.head, table), rewriteList(ts.tail, table)}
}

func rewriteWith(term *Term, ls *Lemmas, table []*Lemmas) *Term {
	for ; ls != nil; ls = ls.tail {
		if s, ok := unify1(term, ls.head.lhs, nil); ok {
			return rewrite(applySubst(s, ls.head.rhs), table)
		}
	}
	return term
}

func elem(x *Term, xs *Terms) bool {
	for ; xs != nil; xs = xs.tail {
		if termEq(x, xs.head) {
			return true
		}
	}
	return false
}

func truep(x *Term, l *Terms) bool {
	if !x.isVar && x.id == 46 {
		return true
	}
	return elem(x, l)
}

func falsep(x *Term, l *Terms) bool {
	if !x.isVar && x.id == 20 {
		return true
	}
	return elem(x, l)
}

func tautologyp(x *Term, trueLst, falseLst *Terms) bool {
	if truep(x, trueLst) {
		return true
	}
	if falsep(x, falseLst) {
		return false
	}
	if !x.isVar && x.id == 25 {
		return tautIf(x.args, trueLst, falseLst)
	}
	return false
}

// An if is a tautology when each branch is, under what its condition says.
func tautIf(args, trueLst, falseLst *Terms) bool {
	if args == nil || args.tail == nil || args.tail.tail == nil {
		return false
	}
	cond, t, e := args.head, args.tail.head, args.tail.tail.head
	if truep(cond, trueLst) {
		return tautologyp(t, trueLst, falseLst)
	}
	if falsep(cond, falseLst) {
		return tautologyp(e, trueLst, falseLst)
	}
	return tautologyp(t, &Terms{cond, trueLst}, falseLst) && tautologyp(e, trueLst, &Terms{cond, falseLst})
}

func subst0() *Binds {
	bs := []*Bind{
		{4, f(plus(plus(va, vb), plus(vc, kZero)))},
		{5, f(times(times(va, vb), plus(vc, vd)))},
		{6, f(reverse(appendT(appendT(va, vb), kNil)))},
		{7, equal(plus(va, vb), difference(vx, vy))},
		{8, lessp(remainder(va, vb), member(va, length(vb)))},
	}
	var l *Binds
	for i := len(bs) - 1; i >= 0; i-- {
		l = &Binds{bs[i], l}
	}
	return l
}

func theorem(xxxx *Term) *Term {
	return implies(and(implies(xxxx, vy), and(implies(vy, vz), and(implies(vz, vu), implies(vu, vw)))), implies(vx, vw))
}

func test0(xxxx *Term, table []*Lemmas) bool {
	return tautologyp(rewrite(applySubst(subst0(), theorem(xxxx)), table), nil, nil)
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
	table := buildTable()
	acc := 0
	for i := n; i > 0; i-- {
		if test0(vx, table) {
			acc++
		}
	}
	fmt.Println(acc)
}
