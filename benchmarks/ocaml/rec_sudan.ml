(* Port of benchmarks/flux/rec_sudan.flx, as sandmark's rec_eff_sudan: a
   handler around the inner recursive call, which nothing performs to. *)
type _ Effect.t += E : unit Effect.t

let rec sudan n x y =
  if n = 0 then x + y
  else if y = 0 then x
  else begin
    let inner = match sudan n x (y - 1) with v -> v | effect E, _ -> assert false in
    sudan (n - 1) inner (inner + y)
  end
;;

let rec repeat k last = if k = 0 then last else repeat (k - 1) (sudan 2 2 2)

let () =
  let n = try int_of_string (Array.get Sys.argv 1) with _ -> 10000000 in
  Printf.printf "%d\n" (repeat n 0)
