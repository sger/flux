(* Port of benchmarks/flux/lambda.flx: a lambda calculus interpreter with
   environments and closures, multiplying Church numerals. *)
type term =
| Var of int
| Lam of term
| App of term * term
| Lit of int
| Add of term * term
;;

type value =
| Num of int
| Clo of term * value list
;;

let rec nth env i =
  match env with
  | [] -> Num 0
  | v :: rest -> if i = 0 then v else nth rest (i - 1)
;;

let rec eval t env =
  match t with
  | Var i -> nth env i
  | Lam body -> Clo (body, env)
  | App (f, a) -> apply (eval f env) (eval a env)
  | Lit n -> Num n
  | Add (a, b) -> plus (eval a env) (eval b env)

and apply f v =
  match f with
  | Clo (body, env) -> eval body (v :: env)
  | _ -> Num (-1)

and plus a b =
  match a, b with
  | Num x, Num y -> Num (x + y)
  | _ -> Num (-1)
;;

(* f applied n times to x, with f = Var 1 and x = Var 0. *)
let rec church_body n = if n = 0 then Var 0 else App (Var 1, church_body (n - 1))
;;

let church n = Lam (Lam (church_body n))
;;

(* (\m n f. m (n f)) a b, applied to (\x. x + 1) and 0. *)
let product a b =
  let mul = Lam (Lam (Lam (App (Var 2, App (Var 1, Var 0))))) in
  let succ = Lam (Add (Var 0, Lit 1)) in
  App (App (App (App (mul, church a), church b), succ), Lit 0)
;;

let result v =
  match v with
  | Num n -> n
  | _ -> -1
;;

let rec run i acc =
  if i = 0 then acc
  else run (i - 1) ((acc + result (eval (product (100 + (i mod 7)) 100) [])) mod 1000000007)
;;

let () =
  let n = try int_of_string (Array.get Sys.argv 1) with _ -> 10 in
  Printf.printf "%d\n" (run n 0)
