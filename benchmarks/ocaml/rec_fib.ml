(* Port of benchmarks/flux/rec_fib.flx, as sandmark's rec_eff_fib: a
   handler around each recursive call, which nothing performs to. *)
type _ Effect.t += E : unit Effect.t

let rec fib n =
  if n < 2 then n
  else
    (match fib (n - 1) with v -> v | effect E, _ -> assert false)
    + (match fib (n - 2) with v -> v | effect E, _ -> assert false)
;;

let () =
  let n = try int_of_string (Array.get Sys.argv 1) with _ -> 40 in
  Printf.printf "%d\n" (fib n)
