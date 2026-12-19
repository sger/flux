// Port of benchmarks/flux/k_nucleotide.flx: after the Benchmarks Game's
// k-nucleotide, a count table of every substring of length k, for k = 1, 2,
// 3, 4, 6, 12 and 18, over n characters built from fasta's Homo sapiens
// frequencies and generator. It prints the 1- and 2-mers by count and the
// counts of five fragments. Koka's standard library has no map, so the
// tables are a hash table written here: a vector of buckets, each a list of
// (key, hash, count), doubled when it holds more keys than buckets, and kept
// in a local variable so that it is updated in place. Flux uses its Map, a
// persistent hash trie. The keys are Strings, as in Flux, taken from a slice
// slid along the sequence. The seed is an int where Flux's is a Float; every
// value it takes is the same. The sequence is a list of one-character
// strings joined at once, where Flux joins an array of them by halves.
import std/os/env
import std/num/float64

type freq
  Freq(c : string, p : float64)

// fasta's Homo sapiens frequencies.
val homo-sapiens = [Freq("A", 0.3029549426680), Freq("C", 0.1979883004921), Freq("G", 0.1975473066391), Freq("T", 0.3015094502008)]

// Each probability replaced by the running sum, added in order, as fasta does.
fun cumulative(fs : list<freq>, sum : float64) : list<freq>
  match fs
    Cons(Freq(c, p), rest) -> Cons(Freq(c, sum + p), cumulative(rest, sum + p))
    Nil -> Nil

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

fun sequence(fs : list<freq>, seed : int, left : int, acc : list<string>) : div string
  if left == 0 then acc.reverse-join
  else
    val s = next-seed(seed)
    sequence(fs, s, left - 1, Cons(pick(fs, s.float64 / 139968.0), acc))

// The hash table.

type entry
  Entry(key : string, hash : int, count : int)

alias table = vector<list<entry>>

fun hash-of(s : string) : int
  var h := 0
  s.foreach fn(c)
    h := (h * 31 + c.int) % 1073741824
  h

fun bucket(t : table, h : int) : list<entry>
  t.at(h % t.length).default(Nil)

// The bucket with key's count one higher, or Nothing if key isn't in it.
fun bump(es : list<entry>, name : string) : div maybe<list<entry>>
  match es
    Nil -> Nothing
    Cons(e, rest) ->
      if e.key == name then Just(Cons(e(count = e.count + 1), rest))
      else match bump(rest, name)
        Just(r) -> Just(Cons(e, r))
        Nothing -> Nothing

fun lookup(es : list<entry>, name : string) : div int
  match es
    Nil -> 0
    Cons(e, rest) -> if e.key == name then e.count else lookup(rest, name)

// The same entries in a table of `cap` buckets.
fun grow(old : table, cap : int) : <div,exn> table
  var t := vector(cap, Nil)
  old.foreach fn(es)
    es.foreach fn(e)
      val i = e.hash % cap
      t[i] := Cons(e, t.at(i).default(Nil))
  t

fun frequencies(seq : string, k : int) : <div,exn> table
  var t := vector(64, Nil)
  var keys := 0
  var window := seq.first(k)
  var i := 0
  val last = seq.count - k
  while { i <= last }
    val name = window.string
    val h = hash-of(name)
    val b = h % t.length
    match bump(t.bucket(h), name)
      Just(es) -> t[b] := es
      Nothing ->
        t[b] := Cons(Entry(name, h, 1), t.bucket(h))
        keys := keys + 1
        if keys > t.length then t := grow(t, t.length * 2)
    window := window.advance(1)
    i := i + 1
  t

fun count-in(t : table, name : string) : div int
  lookup(t.bucket(hash-of(name)), name)

// Higher count first; on a tie, the name first in byte order.
fun before(a : entry, b : entry) : bool
  if a.count == b.count then a.key < b.key else a.count > b.count

fun insert(e : entry, sorted : list<entry>) : div list<entry>
  match sorted
    Cons(x, rest) -> if before(e, x) then Cons(e, sorted) else Cons(x, insert(e, rest))
    Nil -> [e]

fun sorted-counts(seq : string, k : int) : <console,div,exn> ()
  val t = frequencies(seq, k)
  var sorted := Nil
  t.foreach fn(es)
    es.foreach fn(e)
      sorted := insert(e, sorted)
  sorted.foreach fn(e)
    println(e.key ++ " " ++ e.count.show)

fun count-of(seq : string, fragment : string) : <console,div,exn> ()
  val t = frequencies(seq, fragment.count)
  println(count-in(t, fragment).show ++ " " ++ fragment)

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  val seq = sequence(cumulative(homo-sapiens, 0.0), 42, size(10000), [])
  sorted-counts(seq, 1)
  sorted-counts(seq, 2)
  count-of(seq, "GGT")
  count-of(seq, "GGTA")
  count-of(seq, "GGTATT")
  count-of(seq, "GGTATTTTAATT")
  count-of(seq, "GGTATTTTAATTTATAGT")
