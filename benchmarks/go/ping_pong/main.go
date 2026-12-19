// Port of benchmarks/flux/ping_pong.flx: two goroutines pass a number back
// and forth over two unbuffered channels, n round trips. The pinger sends
// 1..n on ping and sums the answers it receives on pong, then closes ping;
// the ponger answers each v with v+1 and counts its answers until ping is
// closed. The program prints the ponger's count, then the pinger's sum.
// GOMAXPROCS is 1, as the Flux program runs both fibers on one worker. The
// Flux program runs the two as a pair with `both`; here the pinger runs on
// the main goroutine and the ponger hands its count back on a channel.
package main

import (
	"fmt"
	"os"
	"runtime"
	"strconv"
)

func pinger(ping chan<- int, pong <-chan int, n int) int {
	sum := 0
	for i := 1; i <= n; i++ {
		ping <- i
		v, ok := <-pong
		if !ok {
			break
		}
		sum += v
	}
	close(ping)
	return sum
}

func ponger(ping <-chan int, pong chan<- int) int {
	count := 0
	for v := range ping {
		pong <- v + 1
		count++
	}
	return count
}

func main() {
	runtime.GOMAXPROCS(1)
	n := 1000
	if len(os.Args) > 1 {
		if v, err := strconv.Atoi(os.Args[len(os.Args)-1]); err == nil {
			n = v
		}
	}
	ping := make(chan int)
	pong := make(chan int)
	counted := make(chan int)
	go func() { counted <- ponger(ping, pong) }()
	sum := pinger(ping, pong, n)
	count := <-counted
	fmt.Println(count)
	fmt.Println(sum)
}
