(* Port of benchmarks/flux/life.flx: Conway's Game of Life on a 48 x 48 board
   kept as a list of rows of 0s and 1s, from an R-pentomino. *)
let rec zeros n = if n = 0 then [] else 0 :: zeros (n - 1)
;;

(* Each cell plus its left and right neighbours. *)
let rec row_sums row left =
  match row with
  | [] -> []
  | c :: rest ->
    (match rest with
     | [] -> [ left + c ]
     | r :: _ -> (left + c + r) :: row_sums rest c)
;;

let rec add3 a b c =
  match a, b, c with
  | x :: xs, y :: ys, z :: zs -> (x + y + z) :: add3 xs ys zs
  | _ -> []
;;

(* The next row from the 3 x 3 sums, which include the cell itself. *)
let rec rule sums row =
  match sums, row with
  | s :: ss, c :: cs -> (if s = 3 || (c = 1 && s = 4) then 1 else 0) :: rule ss cs
  | _ -> []
;;

let first_or rows blank =
  match rows with
  | next :: _ -> next
  | _ -> blank
;;

let step_row above row below =
  rule (add3 (row_sums above 0) (row_sums row 0) (row_sums below 0)) row
;;

let rec step_rows above rows blank =
  match rows with
  | [] -> []
  | row :: rest -> step_row above row (first_or rest blank) :: step_rows row rest blank
;;

let rec generations board n blank =
  if n = 0 then board else generations (step_rows blank board blank) (n - 1) blank
;;

let rec count_row row acc =
  match row with
  | [] -> acc
  | c :: cs -> count_row cs (acc + c)
;;

let rec population board acc =
  match board with
  | [] -> acc
  | row :: rest -> population rest (count_row row acc)
;;

(* A row of width cells with the given columns alive; cols is sorted. *)
let rec make_row col width cols =
  if col = width then []
  else
    match cols with
    | c :: cs when c = col -> 1 :: make_row (col + 1) width cs
    | _ -> 0 :: make_row (col + 1) width cols
;;

(* The R-pentomino: .XX / XX. / .X. with its top left at (22, 22). *)
let start_row r width =
  if r = 22 then make_row 0 width [ 23; 24 ]
  else if r = 23 then make_row 0 width [ 22; 23 ]
  else if r = 24 then make_row 0 width [ 23 ]
  else zeros width
;;

let rec start r size = if r = size then [] else start_row r size :: start (r + 1) size
;;

let () =
  let width = 48 in
  let n = try int_of_string (Array.get Sys.argv 1) with _ -> 100 in
  Printf.printf "%d\n" (population (generations (start 0 width) n (zeros width)) 0)
