// Port of benchmarks/flux/fasta.flx: after the Benchmarks Game's fasta, three
// DNA sequences in FASTA format, 60 characters a line: the ALU repeat, then
// random picks by the IUB and Homo sapiens frequencies. The seed is an int
// where Flux's is a Float; every value it takes is the same. Each random line
// is a list of one-character strings joined, where Flux pushes them onto an
// array and joins that.
import std/os/env
import std/num/float64

val alu = "GGCCGGGCGCGGTGGCTCACGCCTGTAATCCCAGCACTTTGGGAGGCCGAGGCGGGCGGATCACCTGAGGTCAGGAGTTCGAGACCAGCCTGGCCAACATGGTGAAACCCCGTCTCTACTAAAAATACAAAAATTAGCCGGGCGTGGTGGCGCGCGCCTGTAATCCCAGCTACTCGGGAGGCTGAGGCAGGAGAATCGCTTGAACCCGGGAGGCGGAGGTTGCAGTGAGCCGAGATCGCGCCACTGCACTCCAGCCTGGGCGACAGAGCGAGACTCCGTCTCAAAAA"

// ALU twice, so a line that wraps past its end is one slice.
val alu-twice = alu ++ alu

type freq
  Freq(c : string, p : float64)

val iub = [Freq("a", 0.27), Freq("c", 0.12), Freq("g", 0.12), Freq("t", 0.27), Freq("B", 0.02), Freq("D", 0.02), Freq("H", 0.02), Freq("K", 0.02), Freq("M", 0.02), Freq("N", 0.02), Freq("R", 0.02), Freq("S", 0.02), Freq("V", 0.02), Freq("W", 0.02), Freq("Y", 0.02)]

val homo-sapiens = [Freq("a", 0.3029549426680), Freq("c", 0.1979883004921), Freq("g", 0.1975473066391), Freq("t", 0.3015094502008)]

// Each probability replaced by the running sum, added in order.
fun cumulative(fs : list<freq>, sum : float64) : list<freq>
  match fs
    Cons(Freq(c, p), rest) -> Cons(Freq(c, sum + p), cumulative(rest, sum + p))
    Nil -> Nil

// The first character whose running sum is above r; the last if none is.
fun pick(fs : list<freq>, r : float64) : div string
  match fs
    Cons(Freq(c, p), rest) -> if r < p then c else pick-rest(rest, c, r)
    Nil -> ""

fun pick-rest(fs : list<freq>, last : string, r : float64) : div string
  match fs
    Nil -> last
    _ -> pick(fs, r)

fun next-seed(seed : int) : int
  (seed * 3877 + 29573) % 139968

// The ALU repeat: line after line of 60, starting where the last one ended.
fun repeat(pos : int, left : int) : <console,div> ()
  if left > 0 then
    val k = if left < 60 then left else 60
    println(alu-twice.slice.subslice(pos, pos + k).string)
    repeat((pos + k) % 287, left - k)

// A random line of k characters; gives the line and the seed after it.
fun random-line(fs : list<freq>, seed : int, k : int, acc : list<string>) : div (string, int)
  if k == 0 then (acc.reverse-join, seed)
  else
    val s = next-seed(seed)
    random-line(fs, s, k - 1, Cons(pick(fs, s.float64 / 139968.0), acc))

fun random(fs : list<freq>, seed : int, left : int) : <console,div> int
  if left > 0 then
    val k = if left < 60 then left else 60
    val (line, s) = random-line(fs, seed, k, [])
    println(line)
    random(fs, s, left - k)
  else seed

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  val n = size(1000)
  println(">ONE Homo sapiens alu")
  repeat(0, n * 2)
  println(">TWO IUB ambiguity codes")
  val seed = random(cumulative(iub, 0.0), 42, n * 3)
  println(">THREE Homo sapiens frequency")
  random(cumulative(homo-sapiens, 0.0), seed, n * 5)
  ()
