(* Port of benchmarks/flux/exp3_8.flx: 3^8 in Peano naturals, n times. *)
type nat =
| Z
| S of nat
;;

let rec add x y =
  match x with
  | Z -> y
  | S p -> S (add p y)
;;

(* x * y + acc *)
let rec mul x y acc =
  match y with
  | Z -> acc
  | S p -> mul x p (add x acc)
;;

(* x ^ y * acc *)
let rec pow x y acc =
  match y with
  | Z -> acc
  | S p -> pow x p (mul x acc Z)
;;

let rec from_int n = if n < 1 then Z else S (from_int (n - 1))
;;

let rec to_int x acc =
  match x with
  | Z -> acc
  | S p -> to_int p (acc + 1)
;;

let rec run i acc =
  if i = 0 then acc
  else
    let n = pow (from_int 3) (from_int 8) (from_int (1 + (i mod 2))) in
    run (i - 1) ((acc + to_int n 0) mod 1000000007)
;;

let () =
  let n = try int_of_string (Array.get Sys.argv 1) with _ -> 100 in
  Printf.printf "%d\n" (run n 0)
