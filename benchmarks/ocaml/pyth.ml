(* Port of benchmarks/flux/pyth.flx. *)
let rec fold_int lo hi acc f =
  if (lo : int) > hi then acc else fold_int (lo + 1) hi (f lo acc) f
;;

let rec fold_while lo hi acc f =
  if (lo : int) > hi then acc
  else
    match f lo acc with
    | Some next -> fold_while (lo + 1) hi next f
    | None -> acc
;;

let pyth n =
  fold_int 1 (n / 3) 0 (fun x xcount ->
    let xx = x * x in
    fold_int (x + 1) (n / 2) xcount (fun y ycount ->
      let yy = y * y in
      fold_while (y + 1) (n / 2) ycount (fun z zcount ->
        let zz = z * z in
        if xx + yy = zz then Some (zcount + 1)
        else if xx + yy >= zz && x + y + z <= n then Some zcount
        else None)))
;;

let () =
  let n = try int_of_string (Array.get Sys.argv 1) with _ -> 4000 in
  Printf.printf "%d\n" (pyth n)
