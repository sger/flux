(* Port of benchmarks/flux/rec_evenodd.flx, as sandmark's rec_eff_evenodd:
   a handler around even's call to odd, which nothing performs to. *)
type _ Effect.t += E : unit Effect.t

let rec even n =
  if n = 0 then true
  else match odd (n - 1) with v -> v | effect E, _ -> assert false

and odd n = if n = 0 then false else even (n - 1)

let () =
  let n = try int_of_string (Array.get Sys.argv 1) with _ -> 500000000 in
  Printf.printf "%B\n" (even n && not (odd n))
