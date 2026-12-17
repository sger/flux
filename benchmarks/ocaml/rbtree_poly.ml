(* Port of benchmarks/flux/rbtree_poly.flx. OCaml has no type classes: the
   comparison is an argument, as a class's dictionary is in Flux. *)
type color =
| Red
| Black
;;

type ('k, 'v) tree =
| Leaf
| Node of color * ('k, 'v) tree * 'k * 'v * ('k, 'v) tree
;;

let is_red t =
  match t with
  | Node (Red, _, _, _, _) -> true
  | _ -> false
;;

let balance_left l k v r =
  match l with
  | Node (_, Node (Red, lx, kx, vx, rx), ky, vy, ry) ->
    Node (Red, Node (Black, lx, kx, vx, rx), ky, vy, Node (Black, ry, k, v, r))
  | Node (_, ly, ky, vy, Node (Red, lx, kx, vx, rx)) ->
    Node (Red, Node (Black, ly, ky, vy, lx), kx, vx, Node (Black, rx, k, v, r))
  | Node (_, lx, kx, vx, rx) -> Node (Black, Node (Red, lx, kx, vx, rx), k, v, r)
  | Leaf -> Leaf
;;

let balance_right l k v r =
  match r with
  | Node (_, Node (Red, lx, kx, vx, rx), ky, vy, ry) ->
    Node (Red, Node (Black, l, k, v, lx), kx, vx, Node (Black, rx, ky, vy, ry))
  | Node (_, lx, kx, vx, Node (Red, ly, ky, vy, ry)) ->
    Node (Red, Node (Black, l, k, v, lx), kx, vx, Node (Black, ly, ky, vy, ry))
  | Node (_, lx, kx, vx, rx) -> Node (Black, l, k, v, Node (Red, lx, kx, vx, rx))
  | Leaf -> Leaf
;;

let rec ins less t key value =
  match t with
  | Leaf -> Node (Red, Leaf, key, value, Leaf)
  | Node (Red, l, kx, vx, r) ->
    if less key kx then Node (Red, ins less l key value, kx, vx, r)
    else if less kx key then Node (Red, l, kx, vx, ins less r key value)
    else Node (Red, l, key, value, r)
  | Node (Black, l, kx, vx, r) ->
    if less key kx then
      if is_red l then balance_left (ins less l key value) kx vx r
      else Node (Black, ins less l key value, kx, vx, r)
    else if less kx key then
      if is_red r then balance_right l kx vx (ins less r key value)
      else Node (Black, l, kx, vx, ins less r key value)
    else Node (Black, l, key, value, r)
;;

let set_black t =
  match t with
  | Node (_, l, k, v, r) -> Node (Black, l, k, v, r)
  | Leaf -> Leaf
;;

let insert less t key value =
  if is_red t then set_black (ins less t key value) else ins less t key value
;;

let rec fold t acc f =
  match t with
  | Node (_, l, k, v, r) -> fold r (f k v (fold l acc f)) f
  | Leaf -> acc
;;

let rec make_tree i n t =
  if i = n then t
  else make_tree (i + 1) n (insert (fun (a : int) b -> a < b) t i (i mod 10 = 0))
;;

let count t = fold t 0 (fun _ v r -> if v then r + 1 else r)
;;

let () =
  let n = try int_of_string (Array.get Sys.argv 1) with _ -> 4200000 in
  Printf.printf "%d\n" (count (make_tree 0 n Leaf))
