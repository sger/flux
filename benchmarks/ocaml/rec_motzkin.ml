(* Port of benchmarks/flux/rec_motzkin.flx, as sandmark's
   rec_eff_motzkin: a handler around each call to motz and around the sum,
   which nothing performs to. *)
type _ Effect.t += E : unit Effect.t

let rec sum f i stop acc = if i > stop then acc else sum f (i + 1) stop (acc + f i)

let rec motz n =
  if n <= 1 then 1
  else begin
    let limit = n - 2 in
    let product i =
      (match motz i with v -> v | effect E, _ -> assert false)
      * (match motz (limit - i) with v -> v | effect E, _ -> assert false)
    in
    (match motz (n - 1) with v -> v | effect E, _ -> assert false)
    + (match sum product 0 limit 0 with v -> v | effect E, _ -> assert false)
  end
;;

let () =
  let n = try int_of_string (Array.get Sys.argv 1) with _ -> 21 in
  Printf.printf "%d\n" (motz n)
