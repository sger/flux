// Port of benchmarks/flux/lambda.flx: an environment-and-closure interpreter
// for a small lambda calculus, multiplying Church numerals.
package main

import (
	"fmt"
	"os"
	"strconv"
)

const (
	tVar = iota
	tLam
	tApp
	tLit
	tAdd
)

// Term is a tagged node: Var and Lit use n, Lam uses a, App and Add use a
// and b.
type Term struct {
	kind int
	n    int
	a    *Term
	b    *Term
}

// Value is Num(n) when body is nil, else Clo(body, env).
type Value struct {
	n    int
	body *Term
	env  *Env
}

// A nil *Env is the empty environment.
type Env struct {
	head *Value
	tail *Env
}

func nth(env *Env, i int) *Value {
	for ; env != nil; env = env.tail {
		if i == 0 {
			return env.head
		}
		i--
	}
	return &Value{n: 0}
}

func eval(t *Term, env *Env) *Value {
	switch t.kind {
	case tVar:
		return nth(env, t.n)
	case tLam:
		return &Value{body: t.a, env: env}
	case tApp:
		return apply(eval(t.a, env), eval(t.b, env))
	case tLit:
		return &Value{n: t.n}
	default:
		return plus(eval(t.a, env), eval(t.b, env))
	}
}

func apply(f, v *Value) *Value {
	if f.body != nil {
		return eval(f.body, &Env{v, f.env})
	}
	return &Value{n: -1}
}

func plus(a, b *Value) *Value {
	if a.body == nil && b.body == nil {
		return &Value{n: a.n + b.n}
	}
	return &Value{n: -1}
}

func vr(i int) *Term       { return &Term{kind: tVar, n: i} }
func lam(b *Term) *Term    { return &Term{kind: tLam, a: b} }
func app(f, a *Term) *Term { return &Term{kind: tApp, a: f, b: a} }

// f applied n times to x, with f = Var(1) and x = Var(0).
func churchBody(n int) *Term {
	if n == 0 {
		return vr(0)
	}
	return app(vr(1), churchBody(n-1))
}

func church(n int) *Term {
	return lam(lam(churchBody(n)))
}

// (\m n f. m (n f)) a b, applied to (\x. x + 1) and 0.
func product(a, b int) *Term {
	mul := lam(lam(lam(app(vr(2), app(vr(1), vr(0))))))
	succ := lam(&Term{kind: tAdd, a: vr(0), b: &Term{kind: tLit, n: 1}})
	return app(app(app(app(mul, church(a)), church(b)), succ), &Term{kind: tLit, n: 0})
}

func result(v *Value) int {
	if v.body == nil {
		return v.n
	}
	return -1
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
		acc = (acc + result(eval(product(100+i%7, 100), nil))) % 1000000007
	}
	fmt.Println(acc)
}
