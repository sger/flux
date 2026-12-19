(* Port of benchmarks/flux/clausify.flx: a formula to clausal form, by
   rewriting it in passes. *)
type formula =
| Sym of int
| Not of formula
| Dis of formula * formula
| Con of formula * formula
| Imp of formula * formula
| Eqv of formula * formula
;;

(* The symbols on the left of <= and on its right, each sorted. *)
type clause = Clause of int list * int list
;;

(* Eliminate => and =. *)
let rec elim f =
  match f with
  | Sym s -> Sym s
  | Not p -> Not (elim p)
  | Dis (p, q) -> Dis (elim p, elim q)
  | Con (p, q) -> Con (elim p, elim q)
  | Imp (p, q) -> Dis (Not (elim p), elim q)
  | Eqv (p, q) -> Con (elim (Imp (p, q)), elim (Imp (q, p)))
;;

(* Push negations down to the symbols. *)
let rec negin f =
  match f with
  | Not (Dis (p, q)) -> Con (negin (Not p), negin (Not q))
  | Not (Con (p, q)) -> Dis (negin (Not p), negin (Not q))
  | Not (Not p) -> negin p
  | Dis (p, q) -> Dis (negin p, negin q)
  | Con (p, q) -> Con (negin p, negin q)
  | _ -> f
;;

let conjunct f =
  match f with
  | Con _ -> true
  | _ -> false
;;

(* Push disjunctions below conjunctions. *)
let rec disin f =
  match f with
  | Dis (p, Con (q, r)) -> Con (disin (Dis (p, q)), disin (Dis (p, r)))
  | Dis (Con (p, q), r) -> Con (disin (Dis (p, r)), disin (Dis (q, r)))
  | Dis (p, q) -> disin_parts (disin p) (disin q)
  | Con (p, q) -> Con (disin p, disin q)
  | _ -> f

and disin_parts dp dq =
  if conjunct dp || conjunct dq then disin (Dis (dp, dq)) else Dis (dp, dq)
;;

(* The conjuncts, onto acc. *)
let rec split f acc =
  match f with
  | Con (p, q) -> split p (split q acc)
  | _ -> f :: acc
;;

(* x into a sorted list, once. *)
let rec insert (x : int) xs =
  match xs with
  | [] -> [ x ]
  | y :: ys -> if x < y then x :: xs else if x > y then y :: insert x ys else xs
;;

let rec clause f c =
  match f with
  | Dis (p, q) -> clause p (clause q c)
  | Sym s -> (match c with Clause (pos, neg) -> Clause (insert s pos, neg))
  | Not (Sym s) -> (match c with Clause (pos, neg) -> Clause (pos, insert s neg))
  | _ -> c
;;

let rec member (x : int) xs =
  match xs with
  | [] -> false
  | y :: ys -> x = y || member x ys
;;

(* Whether a symbol is on both sides. *)
let rec taut pos neg =
  match pos with
  | [] -> false
  | x :: xs -> member x neg || taut xs neg
;;

let rec compare_lists (xs : int list) (ys : int list) =
  match xs, ys with
  | [], [] -> 0
  | [], _ -> -1
  | _ :: _, [] -> 1
  | x :: xt, y :: yt -> if x < y then -1 else if x > y then 1 else compare_lists xt yt
;;

let then_compare c xs ys = if c <> 0 then c else compare_lists xs ys
;;

let compare_clauses a b =
  match a, b with
  | Clause (ap, an), Clause (bp, bn) -> then_compare (compare_lists ap bp) an bn
;;

(* c into a sorted list of clauses, once. *)
let rec insert_clause c cs =
  match cs with
  | [] -> [ c ]
  | d :: ds -> insert_at (compare_clauses c d) c d ds cs

and insert_at o c d ds cs =
  if o < 0 then c :: cs else if o > 0 then d :: insert_clause c ds else cs
;;

let add_clause c x =
  match c with
  | Clause (pos, neg) -> if taut pos neg then x else insert_clause c x
;;

(* The clauses of the conjuncts that aren't tautologies, sorted, from the
   last conjunct to the first. *)
let rec unicl fs =
  match fs with
  | [] -> []
  | f :: rest -> add_clause (clause f (Clause ([], []))) (unicl rest)
;;

let rec hash_list xs acc =
  match xs with
  | [] -> acc
  | x :: xt -> hash_list xt (((acc * 31) + x + 1) mod 1000000007)
;;

let rec hash_clauses cs acc =
  match cs with
  | [] -> acc
  | Clause (pos, neg) :: rest -> hash_clauses rest (hash_list neg ((hash_list pos acc * 7) + 3))
;;

let formula s =
  let a = Sym s in
  let three = Eqv (a, Eqv (a, a)) in
  Eqv (three, Eqv (three, three))
;;

let clausify f = unicl (split (disin (negin (elim f))) [])
;;

let rec run i acc =
  if i = 0 then acc
  else run (i - 1) ((acc + hash_clauses (clausify (formula (i mod 26))) 0) mod 1000000007)
;;

let () =
  let n = try int_of_string (Array.get Sys.argv 1) with _ -> 10 in
  Printf.printf "%d\n" (run n 0)
