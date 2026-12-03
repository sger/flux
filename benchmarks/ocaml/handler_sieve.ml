(* Port of benchmarks/flux/handler_sieve.flx with OCaml 5's effect
   handlers: each prime found installs a handler for Prime, whose clause
   forwards a number it doesn't divide to the handler outside it. *)
type _ Effect.t += Prime : int -> bool Effect.t

let rec primes i n acc =
  if i >= n then acc
  else if Effect.perform (Prime i) then
    match primes (i + 1) n (acc + i) with
    | v -> v
    | effect (Prime e), k ->
      Effect.Deep.continue k (if e mod i = 0 then false else Effect.perform (Prime e))
  else primes (i + 1) n acc
;;

let () =
  let n = try int_of_string (Array.get Sys.argv 1) with _ -> 60000 in
  let sum =
    match primes 2 n 0 with
    | v -> v
    | effect (Prime _), k -> Effect.Deep.continue k true
  in
  Printf.printf "%d\n" sum
