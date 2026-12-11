(* Port of benchmarks/flux/lookup.flx. *)
let rec range lo hi acc = if hi < lo then acc else range lo (hi - 1) (hi :: acc)
;;

let rec lookup xs pred =
  match xs with
  | x :: xx -> if pred x then Some x else lookup xx pred
  | [] -> None
;;

let rec run i xs found =
  if i = 0 then found
  else
    match lookup xs (fun x -> x + i = 0) with
    | Some _ -> run (i - 1) xs (found + 1)
    | None -> run (i - 1) xs found
;;

let () =
  let n = try int_of_string (Array.get Sys.argv 1) with _ -> 1000 in
  Printf.printf "%d\n" (run n (range 1 1000000 []) 0)
