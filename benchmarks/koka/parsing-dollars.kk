// Port of benchmarks/flux/parsing_dollars.flx with Koka's effect handlers:
// a Read handler with two counters makes n lines of dollars, a parser
// counts each line's dollars and emits the count, and Read performs Stop
// past the last line, which a handler outside it catches without resuming.
import std/os/env

// A fun operation resumes in place. As a ctl one, each read's resume
// nested a frame, and 1000 lines overflowed the stack.
effect read
  fun read() : int

effect emit
  fun emit(e : int) : ()

effect stop
  ctl stop() : int

fun parse(a : int) : <read,emit,stop,div> int
  val c = read()
  if c == 36 then parse(a + 1)
  elif c == 10 then
    emit(a)
    parse(0)
  else stop()

fun fed(n : int) : <emit,stop,div> int
  var i := 0
  var j := 0
  with handler
    fun read()
      if i > n then stop()
      elif j == 0 then
        i := i + 1
        j := i
        10
      else
        j := j - 1
        36
  parse(0)

fun caught(n : int) : <emit,div> int
  with handler
    ctl stop() 0
  fed(n)

fun run(n : int) : div int
  var s := 0
  with handler
    fun emit(e) s := s + e
  caught(n)
  s

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  println(run(size(20000)))
