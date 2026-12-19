// Port of benchmarks/flux/chameneos.flx, after the Benchmarks Game's
// chameneos-redux. Each creature is a goroutine that sends a meeting request
// (id*4 + colour) to a mall goroutine on one unbuffered channel and waits on
// its own reply channel of capacity 1. The mall pairs two requests and
// answers both creatures with the complement of their colours; after n
// meetings it answers every request with -1 and stops once every creature
// has been turned away. Each creature then sends its meeting count on a done
// channel, and main sums them. The program prints the complement table and
// the totals of a game of 3 creatures and of 10, both 2n. GOMAXPROCS is 1,
// as the Flux program runs all its fibers on one worker. The Flux program
// yields twice after collecting, a workaround for a native leak (KI-292);
// Go needs no such step.
package main

import (
	"fmt"
	"os"
	"runtime"
	"strconv"
)

func complement(a, b int) int {
	if a == b {
		return a
	}
	return 3 - a - b
}

func name(c int) string {
	switch c {
	case 0:
		return "blue"
	case 1:
		return "red"
	}
	return "yellow"
}

func mall(req <-chan int, replies []chan int, n, creatures int) {
	left, stopped, waiting := n, 0, -1
	for stopped < creatures {
		r := <-req
		switch {
		case left == 0:
			replies[r/4] <- -1
			stopped++
		case waiting < 0:
			waiting = r
		default:
			c := complement(waiting%4, r%4)
			replies[waiting/4] <- c
			replies[r/4] <- c
			left--
			waiting = -1
		}
	}
}

func creature(id, colour int, req chan<- int, reply <-chan int, done chan<- int) {
	met := 0
	for {
		req <- id*4 + colour
		c := <-reply
		if c < 0 {
			break
		}
		colour = c
		met++
	}
	done <- met
}

func game(n int, colours []int) int {
	creatures := len(colours)
	req := make(chan int)
	done := make(chan int, creatures)
	replies := make([]chan int, creatures)
	for i := range replies {
		replies[i] = make(chan int, 1)
	}
	go mall(req, replies, n, creatures)
	for id, c := range colours {
		go creature(id, c, req, replies[id], done)
	}
	total := 0
	for k := 0; k < creatures; k++ {
		total += <-done
	}
	return total
}

func main() {
	runtime.GOMAXPROCS(1)
	n := 600
	if len(os.Args) > 1 {
		if v, err := strconv.Atoi(os.Args[len(os.Args)-1]); err == nil {
			n = v
		}
	}
	for a := 0; a < 3; a++ {
		for b := 0; b < 3; b++ {
			fmt.Println(name(a) + " + " + name(b) + " -> " + name(complement(a, b)))
		}
	}
	fmt.Println(game(n, []int{0, 1, 2}))
	fmt.Println(game(n, []int{0, 1, 2, 1, 2, 0, 1, 2, 1, 0}))
}
