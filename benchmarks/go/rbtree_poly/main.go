// Port of benchmarks/flux/rbtree_poly.flx. The key type is any cmp.Ordered
// type, Go's nearest thing to an Ord class.
package main

import (
	"cmp"
	"fmt"
	"os"
	"strconv"
)

const (
	red   = 0
	black = 1
)

// A nil *Tree is Leaf. Nodes are never mutated: every insert copies the
// path it walks and shares the rest, as the Flux version does.
type Tree[K cmp.Ordered, V any] struct {
	color int
	left  *Tree[K, V]
	key   K
	value V
	right *Tree[K, V]
}

func node[K cmp.Ordered, V any](c int, l *Tree[K, V], k K, v V, r *Tree[K, V]) *Tree[K, V] {
	return &Tree[K, V]{c, l, k, v, r}
}

func isRed[K cmp.Ordered, V any](t *Tree[K, V]) bool {
	return t != nil && t.color == red
}

func balanceLeft[K cmp.Ordered, V any](l *Tree[K, V], k K, v V, r *Tree[K, V]) *Tree[K, V] {
	if l == nil {
		return nil
	}
	if x := l.left; isRed(x) {
		return node(red, node(black, x.left, x.key, x.value, x.right), l.key, l.value, node(black, l.right, k, v, r))
	}
	if x := l.right; isRed(x) {
		return node(red, node(black, l.left, l.key, l.value, x.left), x.key, x.value, node(black, x.right, k, v, r))
	}
	return node(black, node(red, l.left, l.key, l.value, l.right), k, v, r)
}

func balanceRight[K cmp.Ordered, V any](l *Tree[K, V], k K, v V, r *Tree[K, V]) *Tree[K, V] {
	if r == nil {
		return nil
	}
	if x := r.left; isRed(x) {
		return node(red, node(black, l, k, v, x.left), x.key, x.value, node(black, x.right, r.key, r.value, r.right))
	}
	if y := r.right; isRed(y) {
		return node(red, node(black, l, k, v, r.left), r.key, r.value, node(black, y.left, y.key, y.value, y.right))
	}
	return node(black, l, k, v, node(red, r.left, r.key, r.value, r.right))
}

func ins[K cmp.Ordered, V any](t *Tree[K, V], key K, value V) *Tree[K, V] {
	if t == nil {
		return node(red, nil, key, value, nil)
	}
	l, kx, vx, r := t.left, t.key, t.value, t.right
	if t.color == red {
		if key < kx {
			return node(red, ins(l, key, value), kx, vx, r)
		}
		if kx < key {
			return node(red, l, kx, vx, ins(r, key, value))
		}
		return node(red, l, key, value, r)
	}
	if key < kx {
		if isRed(l) {
			return balanceLeft(ins(l, key, value), kx, vx, r)
		}
		return node(black, ins(l, key, value), kx, vx, r)
	}
	if kx < key {
		if isRed(r) {
			return balanceRight(l, kx, vx, ins(r, key, value))
		}
		return node(black, l, kx, vx, ins(r, key, value))
	}
	return node(black, l, key, value, r)
}

func insert[K cmp.Ordered, V any](t *Tree[K, V], key K, value V) *Tree[K, V] {
	if isRed(t) {
		u := ins(t, key, value)
		return node(black, u.left, u.key, u.value, u.right)
	}
	return ins(t, key, value)
}

func fold[K cmp.Ordered, V, A any](t *Tree[K, V], acc A, f func(K, V, A) A) A {
	if t == nil {
		return acc
	}
	return fold(t.right, f(t.key, t.value, fold(t.left, acc, f)), f)
}

func main() {
	// The n is the last argument: under `yaegi run <path> <n>`,
	// os.Args still holds the interpreter's own "run" and path in front of it.
	n := 4200000
	if len(os.Args) > 1 {
		if v, err := strconv.Atoi(os.Args[len(os.Args)-1]); err == nil {
			n = v
		}
	}
	var t *Tree[int, bool]
	for i := 0; i < n; i++ {
		t = insert(t, i, i%10 == 0)
	}
	fmt.Println(fold(t, 0, func(_ int, v bool, r int) int {
		if v {
			return r + 1
		}
		return r
	}))
}
