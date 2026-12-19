(* Port of benchmarks/flux/k_nucleotide.flx: counts every substring of length
   k, with a hash table per k, for k = 1, 2, 3, 4, 6, 12 and 18, in a sequence
   of n characters built from fasta's Homo sapiens frequencies and generator
   from seed 42, in upper case. It prints the 1- and 2-mers by count, highest
   first and then by name, and the counts of five fragments. The tables are
   Hashtbl keyed by string where Flux's are a Map; the sequence is filled into
   a Bytes where Flux joins one-character strings by halves. *)

let n = try int_of_string Sys.argv.(1) with _ -> 10000

let homo_sapiens =
  [ ('A', 0.3029549426680); ('C', 0.1979883004921); ('G', 0.1975473066391);
    ('T', 0.3015094502008) ]

(* Each probability replaced by the running sum, added in order, as fasta does. *)
let rec cumulative fs sum =
  match fs with
  | (c, p) :: rest -> (c, sum +. p) :: cumulative rest (sum +. p)
  | [] -> []

let rec pick fs r =
  match fs with
  | [ (c, _) ] -> c
  | (c, p) :: rest -> if r < p then c else pick rest r
  | [] -> ' '

let next_seed seed = ((seed * 3877) + 29573) mod 139968

let sequence fs n =
  let b = Bytes.create n in
  let seed = ref 42 in
  for i = 0 to n - 1 do
    seed := next_seed !seed;
    Bytes.set b i (pick fs (float_of_int !seed /. 139968.0))
  done;
  Bytes.unsafe_to_string b

let frequencies seq k =
  let table = Hashtbl.create 16 in
  for i = 0 to String.length seq - k do
    let key = String.sub seq i k in
    let c = match Hashtbl.find_opt table key with Some c -> c + 1 | None -> 1 in
    Hashtbl.replace table key c
  done;
  table

(* Higher count first; on a tie, the name first in byte order. *)
let before (ka, ca) (kb, cb) = if ca = cb then ka < kb else ca > cb

let rec insert e sorted =
  match sorted with
  | x :: rest -> if before e x then e :: sorted else x :: insert e rest
  | [] -> [ e ]

let sorted_counts seq k =
  let table = frequencies seq k in
  let es = Hashtbl.fold (fun key c acc -> insert (key, c) acc) table [] in
  List.iter (fun (key, c) -> Printf.printf "%s %d\n" key c) es

let count_of seq fragment =
  let table = frequencies seq (String.length fragment) in
  let c = match Hashtbl.find_opt table fragment with Some c -> c | None -> 0 in
  Printf.printf "%d %s\n" c fragment

let () =
  let seq = sequence (cumulative homo_sapiens 0.0) n in
  sorted_counts seq 1;
  sorted_counts seq 2;
  count_of seq "GGT";
  count_of seq "GGTA";
  count_of seq "GGTATT";
  count_of seq "GGTATTTTAATT";
  count_of seq "GGTATTTTAATTTATAGT"
