(* Port of benchmarks/flux/boyer.flx: the Gabriel benchmark, rewriting a
   theorem with nofib's lemmas until it is a tautology of nested ifs. The
   lemmas are in a table built once and indexed by the symbol. *)
type term =
| Var of int
| Fun of int * term list
;;

type lemma = Lemma of term * term
;;

type bind = Bind of int * term
;;

type unified =
| Fail
| Matched of bind list
;;

(* Variables a b c d x y z u w are 0 to 8; symbols are numbered as in
   benchmarks/flux/boyer.flx. *)
let va = Var 0
let vb = Var 1
let vc = Var 2
let vd = Var 3
let vx = Var 4
let vy = Var 5
let vz = Var 6
let vu = Var 7
let vw = Var 8

let k_false = Fun (20, [])
let k_four = Fun (21, [])
let k_nil = Fun (33, [])
let k_one = Fun (38, [])
let k_true = Fun (46, [])
let k_two = Fun (47, [])
let k_zero = Fun (48, [])

let add1 a = Fun (9, [ a ])
let and_ a b = Fun (10, [ a; b ])
let append a b = Fun (11, [ a; b ])
let cons a b = Fun (12, [ a; b ])
let consp a = Fun (13, [ a ])
let difference a b = Fun (14, [ a; b ])
let divides a b = Fun (15, [ a; b ])
let equal a b = Fun (16, [ a; b ])
let even_ a = Fun (17, [ a ])
let exp_ a b = Fun (18, [ a; b ])
let f a = Fun (19, [ a ])
let gcd_ a b = Fun (22, [ a; b ])
let greatereqp a b = Fun (23, [ a; b ])
let greaterp a b = Fun (24, [ a; b ])
let if_ a b c = Fun (25, [ a; b; c ])
let iff a b = Fun (26, [ a; b ])
let implies a b = Fun (27, [ a; b ])
let length_ a = Fun (28, [ a ])
let lesseqp a b = Fun (29, [ a; b ])
let lessp a b = Fun (30, [ a; b ])
let listp a = Fun (31, [ a ])
let member a b = Fun (32, [ a; b ])
let nilp a = Fun (34, [ a ])
let nlistp a = Fun (35, [ a ])
let not_ a = Fun (36, [ a ])
let odd_ a = Fun (37, [ a ])
let or_ a b = Fun (39, [ a; b ])
let plus a b = Fun (40, [ a; b ])
let quotient a b = Fun (41, [ a; b ])
let remainder a b = Fun (42, [ a; b ])
let reverse_ a = Fun (43, [ a ])
let sub1 a = Fun (44, [ a ])
let times a b = Fun (45, [ a; b ])
let zerop a = Fun (49, [ a ])
;;

let lemmas_of id =
  if id = 10 then [ Lemma (and_ vx vy, if_ vx (if_ vy k_true k_false) k_false) ]
  else if id = 11 then [ Lemma (append (append vx vy) vz, append vx (append vy vz)) ]
  else if id = 13 then [ Lemma (consp (cons vx vy), k_true) ]
  else if id = 14 then
    [ Lemma (difference vx vx, k_zero);
      Lemma (difference (plus vx vy) vx, vy);
      Lemma (difference (plus vy vx) vx, vy);
      Lemma (difference (plus vx vy) (plus vx vz), difference vy vz);
      Lemma (difference (plus vy (plus vx vz)) vx, plus vy vz);
      Lemma (difference (add1 (plus vy vz)) vz, add1 vy);
      Lemma (difference (add1 (add1 vx)) k_two, vx) ]
  else if id = 15 then [ Lemma (divides vx vy, zerop (remainder vy vx)) ]
  else if id = 16 then
    [ Lemma (equal (plus vx vy) k_zero, and_ (zerop vx) (zerop vy));
      Lemma (equal (plus vx vy) (plus vx vz), equal vy vz);
      Lemma (equal k_zero (difference vx vy), not_ (lessp vy vx));
      Lemma (equal vx (difference vx vy), or_ (equal vx k_zero) (zerop vy));
      Lemma (equal (times vx vy) k_zero, or_ (zerop vx) (zerop vy));
      Lemma (equal (append vx vy) (append vx vz), equal vy vz);
      Lemma (equal vy (times vx vy), or_ (equal vy k_zero) (equal vx k_one));
      Lemma (equal vx (times vx vy), or_ (equal vx k_zero) (equal vy k_one));
      Lemma (equal (times vx vy) k_one, and_ (equal vx k_one) (equal vy k_one));
      Lemma
        ( equal (difference vx vy) (difference vz vy),
          if_ (lessp vx vy) (not_ (lessp vy vz))
            (if_ (lessp vz vy) (not_ (lessp vy vx)) (equal vx vz)) );
      Lemma (equal (lessp vx vy) vz, if_ (lessp vx vy) (equal k_true vz) (equal k_false vz)) ]
  else if id = 17 then [ Lemma (even_ vx, if_ (zerop vx) k_true (odd_ (sub1 vx))) ]
  else if id = 18 then
    [ Lemma (exp_ vx (plus vy vz), times (exp_ vx vy) (exp_ vx vz));
      Lemma (exp_ vx (times vy vz), exp_ (exp_ vx vy) vz) ]
  else if id = 21 then [ Lemma (k_four, add1 (add1 k_two)) ]
  else if id = 22 then
    [ Lemma (gcd_ vx vy, gcd_ vy vx);
      Lemma (gcd_ (times vx vz) (times vy vz), times vz (gcd_ vx vy)) ]
  else if id = 23 then [ Lemma (greatereqp vx vy, not_ (lessp vx vy)) ]
  else if id = 24 then [ Lemma (greaterp vx vy, lessp vy vx) ]
  else if id = 25 then
    [ Lemma (if_ (if_ vx vy vz) vu vw, if_ vx (if_ vy vu vw) (if_ vz vu vw)) ]
  else if id = 26 then [ Lemma (iff vx vy, and_ (implies vx vy) (implies vy vx)) ]
  else if id = 27 then [ Lemma (implies vx vy, if_ vx (if_ vy k_true k_false) k_true) ]
  else if id = 28 then
    [ Lemma (length_ (reverse_ vx), length_ vx);
      Lemma (length_ (cons vx (cons vy (cons vz (cons vu vw)))), plus k_four (length_ vw)) ]
  else if id = 29 then [ Lemma (lesseqp vx vy, not_ (lessp vy vx)) ]
  else if id = 30 then
    [ Lemma (lessp (remainder vx vy) vy, not_ (zerop vy));
      Lemma (lessp (quotient vx vy) vx, and_ (not_ (zerop vx)) (lessp k_one vy));
      Lemma (lessp (plus vx vy) (plus vx vz), lessp vy vz);
      Lemma (lessp (times vx vz) (times vy vz), and_ (not_ (zerop vz)) (lessp vx vy));
      Lemma (lessp vy (plus vx vy), not_ (zerop vx)) ]
  else if id = 31 then [ Lemma (listp vx, or_ (nilp vx) (consp vx)) ]
  else if id = 32 then
    [ Lemma (member vx (append vy vz), or_ (member vx vy) (member vx vz));
      Lemma (member vx (reverse_ vy), member vx vy) ]
  else if id = 34 then [ Lemma (nilp vx, equal vx k_nil) ]
  else if id = 35 then [ Lemma (nlistp vx, not_ (listp vx)) ]
  else if id = 36 then [ Lemma (not_ vx, if_ vx k_false k_true) ]
  else if id = 37 then [ Lemma (odd_ vx, even_ (sub1 vx)) ]
  else if id = 38 then [ Lemma (k_one, add1 k_zero) ]
  else if id = 39 then [ Lemma (or_ vx vy, if_ vx k_true (if_ vy k_true k_false)) ]
  else if id = 40 then
    [ Lemma (plus (plus vx vy) vz, plus vx (plus vy vz));
      Lemma (plus (remainder vx vy) (times vy (quotient vx vy)), vx);
      Lemma (plus vx (add1 vy), add1 (plus vx vy)) ]
  else if id = 41 then
    [ Lemma (quotient (plus vx (plus vx vy)) k_two, plus vx (quotient vy k_two));
      Lemma (quotient (times vy vx) vy, if_ (zerop vy) k_zero vx) ]
  else if id = 42 then
    [ Lemma (remainder vx k_one, k_zero);
      Lemma (remainder vx vx, k_zero);
      Lemma (remainder (times vx vy) vx, k_zero);
      Lemma (remainder (times vx vy) vy, k_zero) ]
  else if id = 43 then [ Lemma (reverse_ (append vx vy), append (reverse_ vy) (reverse_ vx)) ]
  else if id = 44 then [ Lemma (sub1 (add1 vx), vx) ]
  else if id = 45 then
    [ Lemma (times vx (plus vy vz), plus (times vx vy) (times vx vz));
      Lemma (times (times vx vy) vz, times vx (times vy vz));
      Lemma (times vx (difference vy vz), difference (times vy vx) (times vz vx));
      Lemma (times vx (add1 vy), plus vx (times vx vy)) ]
  else if id = 47 then [ Lemma (k_two, add1 k_one) ]
  else if id = 49 then [ Lemma (zerop vx, equal vx k_zero) ]
  else []
;;

let build_table () = Array.init 50 lemmas_of
;;

let rec term_eq a b =
  match a, b with
  | Var i, Var j -> i = j
  | Fun (f1, as1), Fun (f2, as2) -> f1 = f2 && terms_eq as1 as2
  | _ -> false

and terms_eq xs ys =
  match xs, ys with
  | [], [] -> true
  | x :: xt, y :: yt -> term_eq x y && terms_eq xt yt
  | _ -> false
;;

let rec find v subst =
  match subst with
  | [] -> None
  | Bind (w, t) :: rest -> if v = w then Some t else find v rest
;;

(* Match term1 against the pattern term2, whose variables subst may bind. *)
let rec unify1 term1 term2 subst =
  match term2 with
  | Var v ->
    (match find v subst with
     | Some t -> if term_eq term1 t then Matched subst else Fail
     | None -> Matched (Bind (v, term1) :: subst))
  | Fun (f2, as2) ->
    (match term1 with
     | Fun (f1, as1) -> if f1 = f2 then unify_list as1 as2 subst else Fail
     | _ -> Fail)

and unify_list ts1 ts2 subst =
  match ts1, ts2 with
  | [], [] -> Matched subst
  | t1 :: rest1, t2 :: rest2 ->
    (match unify1 t1 t2 subst with
     | Matched s -> unify_list rest1 rest2 s
     | Fail -> Fail)
  | _ -> Fail
;;

let rec apply_subst subst term =
  match term with
  | Var v ->
    (match find v subst with
     | Some t -> t
     | None -> term)
  | Fun (f, args) -> Fun (f, apply_list subst args)

and apply_list subst ts =
  match ts with
  | [] -> []
  | t :: rest -> apply_subst subst t :: apply_list subst rest
;;

let rec rewrite term table =
  match term with
  | Var _ -> term
  | Fun (f, args) ->
    let ls = if f >= 0 && f < Array.length table then table.(f) else [] in
    rewrite_with (Fun (f, rewrite_list args table)) ls table

and rewrite_list ts table =
  match ts with
  | [] -> []
  | t :: rest -> rewrite t table :: rewrite_list rest table

and rewrite_with term ls table =
  match ls with
  | [] -> term
  | Lemma (lhs, rhs) :: rest ->
    (match unify1 term lhs [] with
     | Matched s -> rewrite (apply_subst s rhs) table
     | Fail -> rewrite_with term rest table)
;;

let rec elem x xs =
  match xs with
  | [] -> false
  | y :: ys -> term_eq x y || elem x ys
;;

let truep x l =
  match x with
  | Fun (46, _) -> true
  | _ -> elem x l
;;

let falsep x l =
  match x with
  | Fun (20, _) -> true
  | _ -> elem x l
;;

let rec tautologyp x true_lst false_lst =
  if truep x true_lst then true
  else if falsep x false_lst then false
  else
    match x with
    | Fun (25, args) -> taut_if args true_lst false_lst
    | _ -> false

(* An if is a tautology when each branch is, under what its condition says. *)
and taut_if args true_lst false_lst =
  match args with
  | cond :: t :: e :: _ ->
    if truep cond true_lst then tautologyp t true_lst false_lst
    else if falsep cond false_lst then tautologyp e true_lst false_lst
    else tautologyp t (cond :: true_lst) false_lst && tautologyp e true_lst (cond :: false_lst)
  | _ -> false
;;

let subst0 () =
  [ Bind (4, f (plus (plus va vb) (plus vc k_zero)));
    Bind (5, f (times (times va vb) (plus vc vd)));
    Bind (6, f (reverse_ (append (append va vb) k_nil)));
    Bind (7, equal (plus va vb) (difference vx vy));
    Bind (8, lessp (remainder va vb) (member va (length_ vb))) ]
;;

let theorem xxxx =
  implies
    (and_ (implies xxxx vy) (and_ (implies vy vz) (and_ (implies vz vu) (implies vu vw))))
    (implies vx vw)
;;

let test0 xxxx table = tautologyp (rewrite (apply_subst (subst0 ()) (theorem xxxx)) table) [] []
;;

let rec run i table acc =
  if i = 0 then acc else run (i - 1) table (if test0 vx table then acc + 1 else acc)
;;

let () =
  let n = try int_of_string (Array.get Sys.argv 1) with _ -> 10 in
  Printf.printf "%d\n" (run n (build_table ()) 0)
