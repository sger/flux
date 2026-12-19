(* Port of benchmarks/flux/constraints.flx: nofib's five n-queens solvers
   (bt, bm, bjbt, bjbt', fc), each written as the search its lazy passes
   force. *)

(* Variable := value. A state lists the assignments, the latest first. *)
type asg = Asg of int * int
;;

type conflict =
| Unknown
| Known of int list
;;

type res = Res of int list * int
;;

let abs x = if x < 0 then -x else x
;;

(* Whether two queens don't attack each other. *)
let rel i m j k = m <> k && abs (i - j) <> abs (m - k)
;;

let max_level s =
  match s with
  | Asg (v, _) :: _ -> v
  | _ -> 0
;;

let rec reverse xs acc =
  match xs with
  | [] -> acc
  | x :: rest -> reverse rest (x :: acc)
;;

let rec elem (x : int) xs =
  match xs with
  | [] -> false
  | y :: ys -> x = y || elem x ys
;;

let rec append (xs : int list) ys =
  match xs with
  | [] -> ys
  | x :: rest -> x :: append rest ys
;;

(* ys without the elements of xs. *)
let rec without ys xs =
  match ys with
  | [] -> []
  | y :: rest -> if elem y xs then without rest xs else y :: without rest xs
;;

(* Haskell's union, for lists without repeats. *)
let union xs ys = append xs (without ys xs)
;;

let is_conflict c =
  match c with
  | Known (_ :: _) -> true
  | _ -> false
;;

let is_solution c =
  match c with
  | Known [] -> true
  | _ -> false
;;

let check_complete s n = if max_level s = n then Known [] else Unknown
;;

(* The first earlier assignment, oldest first, that a conflicts with. *)
let rec first_conflict i m earlier =
  match earlier with
  | [] -> []
  | Asg (j, k) :: rest -> if rel i m j k then first_conflict i m rest else [ i; j ]
;;

let bt_label s n =
  match s with
  | [] -> Unknown
  | Asg (i, m) :: rest ->
    (match first_conflict i m (reverse rest []) with
     | [] -> check_complete s n
     | c -> Known c)
;;

(* Backtracking: the solutions below s, whose label is lab. *)
let rec bt s n lab =
  if max_level s = n then (if is_solution lab then 1 else 0) else bt_kids s n 1 0

and bt_kids s n j acc =
  if j > n then acc else bt_kids s n (j + 1) (acc + bt_child (Asg (max_level s + 1, j) :: s) n)

and bt_child c n =
  let lab = bt_label c n in
  if is_conflict lab then 0 else bt c n lab
;;

(* The table of conflicts: a row per variable, from a node's own, and in a
   row an entry per value. *)
let rec unknowns k = if k = 0 then [] else Unknown :: unknowns (k - 1)
;;

let rec empty_rows k n = if k = 0 then [] else unknowns n :: empty_rows (k - 1) n
;;

let empty_table n = [] :: empty_rows n n
;;

let mark c v x var value =
  match c with
  | Unknown -> if rel v x var value then Unknown else Known [ v; var ]
  | _ -> c
;;

let rec fill_row v x row var value =
  match row with
  | [] -> []
  | c :: rest -> mark c v x var value :: fill_row v x rest var (value + 1)
;;

let rec fill_rows v x rows var =
  match rows with
  | [] -> []
  | row :: rest -> fill_row v x row var 1 :: fill_rows v x rest (var + 1)
;;

(* The table for s's children: the rows after s's own, marked with what s's
   latest assignment rules out. *)
let fill s rows =
  match s with
  | [] -> rows
  | Asg (v, x) :: _ -> fill_rows v x rows (v + 1)
;;

let tail rows =
  match rows with
  | _ :: rest -> rest
  | _ -> []
;;

let rec nth row i =
  match row with
  | [] -> Unknown
  | c :: rest -> if i = 0 then c else nth rest (i - 1)
;;

(* bm's label: the table's entry for s's latest assignment, or whether s is
   complete. *)
let cached s tbl n =
  match s with
  | [] -> Unknown
  | Asg (_, x) :: _ ->
    (match tbl with
     | row :: _ ->
       (match nth row (x - 1) with
        | Unknown -> check_complete s n
        | c -> c)
     | _ -> check_complete s n)
;;

let rec all_conflicts row =
  match row with
  | [] -> true
  | c :: rest -> is_conflict c && all_conflicts rest
;;

let rec collect row =
  match row with
  | Known cs :: rest -> union cs (collect rest)
  | _ -> []
;;

(* fc's label: a conflict made of the first row of the table whose every
   value is ruled out, or else bm's. *)
let rec wiped tbl c =
  match tbl with
  | [] -> c
  | row :: rest -> if all_conflicts row then Known (collect row) else wiped rest c
;;

let tab_label s tbl n fc = if fc then wiped tbl (cached s tbl n) else cached s tbl n
;;

(* Backmarking, or with fc forward checking: the solutions below s. *)
let rec tab s tbl n fc lab =
  if max_level s = n then (if is_solution lab then 1 else 0)
  else tab_kids s (fill s (tail tbl)) n fc 1 0

and tab_kids s ctbl n fc j acc =
  if j > n then acc
  else tab_kids s ctbl n fc (j + 1) (acc + tab_child (Asg (max_level s + 1, j) :: s) ctbl n fc)

and tab_child c ctbl n fc =
  let lab = tab_label c ctbl n fc in
  if is_conflict lab then 0 else tab c ctbl n fc lab
;;

(* Backjumping: s's label after bj, and if the label is no conflict, the
   solutions below s. *)
let rec bj s n =
  match bt_label s n with
  | Known cs ->
    Res (cs, (match cs with [] when max_level s = n -> 1 | _ -> 0))
  | Unknown -> combine s n 1 []

(* nofib's combine over s's children: the first child whose conflict set
   leaves its own variable out gives s its label; else the union of them all. *)
and combine s n j acc =
  if j > n then Res (acc, 0) else combine_with s n j acc (bj (Asg (max_level s + 1, j) :: s) n)

and combine_with s n j acc r =
  match r with
  | Res (cs, count) ->
    if elem (max_level s + 1) cs then combine s n (j + 1) (union cs acc)
    else (match cs with
      | [] -> Res ([], count + bj_rest s n (j + 1) 0)
      | _ -> Res (cs, 0))

(* The solutions below s's children from the j-th on, which the search
   reaches once s is kept. *)
and bj_rest s n j acc =
  if j > n then acc else bj_rest s n (j + 1) (acc + kept (bj (Asg (max_level s + 1, j) :: s) n))

and kept r =
  match r with
  | Res ([], count) -> count
  | Res (_, _) -> 0
;;

(* The root is never pruned, so the search reaches all its children whatever
   its label. bj' keeps no children under a conflict, the root's included. *)
let rec bj_root n j prime = if j > n then 0 else bj_root_with n j prime (bj [ Asg (1, j) ] n)

and bj_root_with n j prime r =
  match r with
  | Res (cs, count) ->
    if elem 1 cs then bj_root n (j + 1) prime
    else (match cs with
      | [] -> count + bj_rest [] n (j + 1) 0
      | _ -> if prime then 0 else bj_rest [] n (j + 1) 0)
;;

let solve_all n =
  let t = empty_table n in
  bt [] n Unknown + tab [] t n false Unknown + bj_root n 1 false + bj_root n 1 true
  + tab [] t n true (Known [])
;;

let rec run i acc = if i = 0 then acc else run (i - 1) (acc + solve_all (6 + (i mod 3)))
;;

let () =
  let n = try int_of_string (Array.get Sys.argv 1) with _ -> 10 in
  Printf.printf "%d\n" (run n 0)
