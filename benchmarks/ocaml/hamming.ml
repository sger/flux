(* Port of benchmarks/flux/hamming.flx. *)
let rec merge (xs : int list) (ys : int list) =
  match xs, ys with
  | x :: xt, y :: yt -> if x <= y then x :: merge xt ys else y :: merge xs yt
  | _, [] -> xs
  | [], _ -> ys
;;

(* The elements of xs times p that stay within the limit. *)
let rec scale xs p limit =
  match xs with
  | x :: xt when x <= limit / p -> (x * p) :: scale xt p limit
  | _ -> []
;;

(* xs, and every product of an element with a power of p. *)
let rec close xs p limit =
  match xs with
  | [] -> []
  | _ -> merge xs (close (scale xs p limit) p limit)
;;

let hamming limit = close (close (close [ 1 ] 2 limit) 3 limit) 5 limit
;;

let rec sum_mod xs acc =
  match xs with
  | x :: xt -> sum_mod xt (((acc * 31) + x) mod 1000000007)
  | [] -> acc
;;

let rec run i acc =
  if i = 0 then acc
  else run (i - 1) ((acc + sum_mod (hamming (100000000000000000 - i)) 0) mod 1000000007)
;;

let () =
  let n = try int_of_string (Array.get Sys.argv 1) with _ -> 100 in
  Printf.printf "%d\n" (run n 0)
