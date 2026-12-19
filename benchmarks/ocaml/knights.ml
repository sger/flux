(* Port of benchmarks/flux/knights.flx: knight's tours of an 8 x 8 board by
   Warnsdorff's rule, with the visited squares kept as a list. *)
type move = Move of int * int
;;

let moves =
  [ Move (1, 2); Move (2, 1); Move (2, -1); Move (1, -2);
    Move (-1, -2); Move (-2, -1); Move (-2, 1); Move (-1, 2) ]
;;

let rec member (x : int) xs =
  match xs with
  | [] -> false
  | y :: ys -> x = y || member x ys
;;

(* Whether the knight can land on (r, c): on the board and not yet visited. *)
let free r c n path = r >= 0 && r < n && c >= 0 && c < n && not (member ((r * n) + c) path)
;;

let rec degree r c n path ms acc =
  match ms with
  | [] -> acc
  | Move (dr, dc) :: rest ->
    degree r c n path rest (if free (r + dr) (c + dc) n path then acc + 1 else acc)
;;

(* The free square with the fewest onward moves, or -1 if there is none. *)
let rec best r c n path ms sq deg =
  match ms with
  | [] -> sq
  | Move (dr, dc) :: rest ->
    if free (r + dr) (c + dc) n path then
      pick r c n path rest sq deg (((r + dr) * n) + c + dc)
        (degree (r + dr) (c + dc) n path moves 0)
    else best r c n path rest sq deg

and pick r c n path ms sq deg cand d =
  if d < deg then best r c n path ms cand d else best r c n path ms sq deg
;;

let rec tour sq n path =
  let next = best (sq / n) (sq mod n) n path moves (-1) 9 in
  if next < 0 then path else tour next n (next :: path)
;;

let rec hash path acc =
  match path with
  | [] -> acc
  | sq :: rest -> hash rest (((acc * 67) + sq + 1) mod 1000000007)
;;

let rec run i acc =
  if i = 0 then acc
  else
    let start = i mod 64 in
    run (i - 1) ((acc + hash (tour start 8 [ start ]) 0) mod 1000000007)
;;

let () =
  let n = try int_of_string (Array.get Sys.argv 1) with _ -> 10 in
  Printf.printf "%d\n" (run n 0)
