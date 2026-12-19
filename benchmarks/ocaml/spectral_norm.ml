(* Port of benchmarks/flux/spectral_norm.flx: the spectral norm of the n x n
   matrix A by ten rounds of the power method on A^T A, printed as
   round(norm * 1e9). The Float indices Flux carries beside its Int ones are
   float_of_int here, which gives the same values; every sum runs in index
   order and every Float expression keeps Flux's operation order. Each product
   builds a fresh array, as Flux's Array.push does. *)

let n = try int_of_string Sys.argv.(1) with _ -> 100

let a fi fj = 1.0 /. ((((fi +. fj) *. (fi +. fj +. 1.0)) /. 2.0) +. fi +. 1.0)

(* (A u)[i] = sum over j of A(i, j) * u[j] *)
let times u =
  Array.init n (fun i ->
      let fi = float_of_int i in
      let sum = ref 0.0 in
      for j = 0 to n - 1 do
        sum := !sum +. (a fi (float_of_int j) *. u.(j))
      done;
      !sum)

(* (A^T u)[i] = sum over j of A(j, i) * u[j] *)
let times_t u =
  Array.init n (fun i ->
      let fi = float_of_int i in
      let sum = ref 0.0 in
      for j = 0 to n - 1 do
        sum := !sum +. (a (float_of_int j) fi *. u.(j))
      done;
      !sum)

let times_at_a u = times_t (times u)

let dot u v =
  let sum = ref 0.0 in
  for i = 0 to n - 1 do
    sum := !sum +. (u.(i) *. v.(i))
  done;
  !sum

let rec power u round =
  let v = times_at_a u in
  let u2 = times_at_a v in
  if round = 1 then sqrt (dot u2 v /. dot v v) else power u2 (round - 1)

let () =
  let norm = power (Array.make n 1.0) 10 in
  Printf.printf "%d\n" (int_of_float (Float.round (norm *. 1.0e9)))
