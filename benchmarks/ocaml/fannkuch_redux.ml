(* Port of benchmarks/flux/fannkuch_redux.flx: fannkuch-redux over every
   permutation of 0..n-1, visited in the reference programs' order, printing
   the checksum and the most flips. The arrays are updated in place; the flips
   work on a copy of the permutation, as Flux's do, since Flux's perm is still
   live after flips. Flux's tail-recursive helpers are loops here. *)

let n = try int_of_string Sys.argv.(1) with _ -> 7

let perm = Array.init n (fun i -> i)
let count = Array.init n (fun i -> i)
let flip = Array.make n 0

(* Flips a copy of perm until its first element is 0; returns the count. *)
let flips () =
  Array.blit perm 0 flip 0 n;
  let f = ref 0 in
  let k = ref flip.(0) in
  while !k <> 0 do
    let i = ref 0 and j = ref !k in
    while !i < !j do
      let a = flip.(!i) in
      flip.(!i) <- flip.(!j);
      flip.(!j) <- a;
      incr i;
      decr j
    done;
    incr f;
    k := flip.(0)
  done;
  !f

(* count[i] = i + 1 for 1 <= i < r. *)
let reset r =
  for i = r - 1 downto 1 do
    count.(i) <- i + 1
  done

(* Moves perm[0] to position r, shifting perm[1..r] down by one. *)
let rotate r =
  let first = perm.(0) in
  for i = 0 to r - 1 do
    perm.(i) <- perm.(i + 1)
  done;
  perm.(r) <- first

(* Steps to the next permutation; returns the r it leaves, or n when done. *)
let advance () =
  let r = ref 1 and found = ref false in
  while not !found && !r <> n do
    rotate !r;
    let left = count.(!r) - 1 in
    count.(!r) <- left;
    if left > 0 then found := true else incr r
  done;
  !r

let () =
  let r = ref n and odd = ref false and checksum = ref 0 and most = ref 0 in
  let continue = ref true in
  while !continue do
    reset !r;
    let f = flips () in
    checksum := if !odd then !checksum - f else !checksum + f;
    if f > !most then most := f;
    let r2 = advance () in
    if r2 = n then continue := false
    else begin
      r := r2;
      odd := not !odd
    end
  done;
  Printf.printf "%d\n%d\n" !checksum !most
