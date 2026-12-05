(* Port of benchmarks/flux/mstate.flx with OCaml 5's effect handlers: the
   handler gives back a function of the state, and each clause resumes
   inside it, once. *)
type _ Effect.t += Get : int Effect.t | Set : int -> unit Effect.t

let rec counter c =
  let i = Effect.perform Get in
  if i = 0 then c
  else begin
    Effect.perform (Set (i - 1));
    counter (c + 1)
  end
;;

let run n =
  let f =
    match counter 0 with
    | x -> fun _ -> x
    | effect Get, k -> fun (s : int) -> (Effect.Deep.continue k s) s
    | effect (Set x), k -> fun _ -> (Effect.Deep.continue k ()) x
  in
  f n
;;

let () =
  let n = try int_of_string (Array.get Sys.argv 1) with _ -> 10100 in
  Printf.printf "%d\n" (run n)
