(* Port of benchmarks/flux/rec_ack.flx, as sandmark's rec_eff_ack: a
   handler around the inner recursive call, which nothing performs to. *)
type _ Effect.t += E : unit Effect.t

let rec ack m n =
  if m = 0 then n + 1
  else if n = 0 then ack (m - 1) 1
  else ack (m - 1) (match ack m (n - 1) with v -> v | effect E, _ -> assert false)
;;

let () =
  let n = try int_of_string (Array.get Sys.argv 1) with _ -> 11 in
  Printf.printf "%d\n" (ack 3 n)
