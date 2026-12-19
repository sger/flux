(* Port of benchmarks/flux/mandelbrot.flx: the Mandelbrot set on an n x n
   grid, 50 iterations a point, packed eight pixels to a byte with each row
   padded to a whole byte, printing a hash of the bytes rather than a PBM
   file. The Float coordinates Flux carries beside its Int ones are
   float_of_int here, which gives the same values, and the iteration and the
   coordinate formulas keep Flux's operation order. *)

let n = try int_of_string Sys.argv.(1) with _ -> 200
let hash_mod = 1000000007

(* 1 if the point stays bounded for 50 iterations, else 0. Flux's tail
   recursion is a loop over local float refs, which ocamlopt keeps unboxed. *)
let point cr ci =
  let zr = ref 0.0 and zi = ref 0.0 and tr = ref 0.0 and ti = ref 0.0 in
  let k = ref 50 and result = ref (-1) in
  while !result < 0 do
    if !tr +. !ti > 4.0 then result := 0
    else if !k = 0 then result := 1
    else begin
      let zi2 = (2.0 *. !zr *. !zi) +. ci in
      let zr2 = !tr -. !ti +. cr in
      zr := zr2;
      zi := zi2;
      tr := zr2 *. zr2;
      ti := zi2 *. zi2;
      decr k
    end
  done;
  !result

let () =
  let fn = float_of_int n in
  let h = ref 0 in
  for y = 0 to n - 1 do
    let ci = (2.0 *. float_of_int y /. fn) -. 1.0 in
    let byte = ref 0 and bits = ref 0 in
    for x = 0 to n - 1 do
      let cr = (2.0 *. float_of_int x /. fn) -. 1.5 in
      let b = (!byte * 2) + point cr ci in
      if !bits = 7 then begin
        h := ((!h * 31) + b) mod hash_mod;
        byte := 0;
        bits := 0
      end
      else begin
        byte := b;
        incr bits
      end
    done;
    if !bits <> 0 then h := ((!h * 31) + (!byte lsl (8 - !bits))) mod hash_mod
  done;
  Printf.printf "%d\n" !h
