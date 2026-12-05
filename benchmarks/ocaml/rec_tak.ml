(* Port of benchmarks/flux/rec_tak.flx, as sandmark's rec_eff_tak: a
   handler around each of the three inner calls, which nothing performs
   to. *)
type _ Effect.t += E : unit Effect.t

let rec tak x y z =
  if y < x then
    tak
      (match tak (x - 1) y z with v -> v | effect E, _ -> assert false)
      (match tak (y - 1) z x with v -> v | effect E, _ -> assert false)
      (match tak (z - 1) x y with v -> v | effect E, _ -> assert false)
  else z
;;

let () =
  let n = try int_of_string (Array.get Sys.argv 1) with _ -> 40 in
  Printf.printf "%d\n" (tak n 20 11)
