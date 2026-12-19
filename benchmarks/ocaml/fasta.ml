(* Port of benchmarks/flux/fasta.flx: three DNA sequences in FASTA format, 60
   characters a line: ALU repeated for 2n characters, then 3n and 5n random
   characters by the IUB and Homo sapiens frequencies, from the reference
   programs' generator. The seed is an int where Flux's is a Float holding the
   same integer, so r is the same. Each random line is filled into a fresh
   Bytes where Flux joins one-character strings. *)

let n = try int_of_string Sys.argv.(1) with _ -> 1000

let alu =
  "GGCCGGGCGCGGTGGCTCACGCCTGTAATCCCAGCACTTTGGGAGGCCGAGGCGGGCGGATCACCTGAGGTCAGGAGTTCGAGACCAGCCTGGCCAACATGGTGAAACCCCGTCTCTACTAAAAATACAAAAATTAGCCGGGCGTGGTGGCGCGCGCCTGTAATCCCAGCTACTCGGGAGGCTGAGGCAGGAGAATCGCTTGAACCCGGGAGGCGGAGGTTGCAGTGAGCCGAGATCGCGCCACTGCACTCCAGCCTGGGCGACAGAGCGAGACTCCGTCTCAAAAA"

(* ALU twice, so a line that wraps past its end is one slice. *)
let alu_twice = alu ^ alu

let iub =
  [ ('a', 0.27); ('c', 0.12); ('g', 0.12); ('t', 0.27); ('B', 0.02); ('D', 0.02);
    ('H', 0.02); ('K', 0.02); ('M', 0.02); ('N', 0.02); ('R', 0.02); ('S', 0.02);
    ('V', 0.02); ('W', 0.02); ('Y', 0.02) ]

let homo_sapiens =
  [ ('a', 0.3029549426680); ('c', 0.1979883004921); ('g', 0.1975473066391);
    ('t', 0.3015094502008) ]

(* Each probability replaced by the running sum, added in order. *)
let rec cumulative fs sum =
  match fs with
  | (c, p) :: rest -> (c, sum +. p) :: cumulative rest (sum +. p)
  | [] -> []

(* The first character whose running sum is above r; the last if none is. *)
let rec pick fs r =
  match fs with
  | [ (c, _) ] -> c
  | (c, p) :: rest -> if r < p then c else pick rest r
  | [] -> ' '

let next_seed seed = ((seed * 3877) + 29573) mod 139968

let repeat left =
  let pos = ref 0 and left = ref left in
  while !left > 0 do
    let k = if !left < 60 then !left else 60 in
    print_string (String.sub alu_twice !pos k);
    print_char '\n';
    pos := (!pos + k) mod 287;
    left := !left - k
  done

(* Prints left random characters; returns the seed after them. *)
let random fs seed left =
  let seed = ref seed and left = ref left in
  while !left > 0 do
    let k = if !left < 60 then !left else 60 in
    let line = Bytes.create k in
    for i = 0 to k - 1 do
      seed := next_seed !seed;
      Bytes.set line i (pick fs (float_of_int !seed /. 139968.0))
    done;
    print_bytes line;
    print_char '\n';
    left := !left - k
  done;
  !seed

let () =
  print_string ">ONE Homo sapiens alu\n";
  repeat (n * 2);
  print_string ">TWO IUB ambiguity codes\n";
  let seed = random (cumulative iub 0.0) 42 (n * 3) in
  print_string ">THREE Homo sapiens frequency\n";
  ignore (random (cumulative homo_sapiens 0.0) seed (n * 5))
