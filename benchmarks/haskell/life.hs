{-# LANGUAGE BangPatterns #-}
-- Port of benchmarks/flux/life.flx: Conway's Game of Life on a 48 x 48 board
-- kept as a list of rows of 0s and 1s. The lists are strict, as Flux's are.
import System.Environment

data List a = Nil | Cons !a !(List a)

zeros :: Int -> List Int
zeros n = if n == 0 then Nil else Cons 0 (zeros (n - 1))

-- Each cell plus its left and right neighbours.
rowSums :: List Int -> Int -> List Int
rowSums Nil _ = Nil
rowSums (Cons c Nil) left = Cons (left + c) Nil
rowSums (Cons c rest@(Cons r _)) left = Cons (left + c + r) (rowSums rest c)

add3 :: List Int -> List Int -> List Int -> List Int
add3 (Cons x xs) (Cons y ys) (Cons z zs) = Cons (x + y + z) (add3 xs ys zs)
add3 _ _ _ = Nil

-- The next row from the 3 x 3 sums, which include the cell itself.
rule :: List Int -> List Int -> List Int
rule (Cons s ss) (Cons c cs) =
  Cons (if s == 3 || (c == 1 && s == 4) then 1 else 0) (rule ss cs)
rule _ _ = Nil

stepRows :: List Int -> List (List Int) -> List Int -> List (List Int)
stepRows _ Nil _ = Nil
stepRows above (Cons row rest) blank =
  Cons (stepRow above row (firstOr rest blank)) (stepRows row rest blank)

firstOr :: List (List Int) -> List Int -> List Int
firstOr (Cons next _) _ = next
firstOr _ blank = blank

stepRow :: List Int -> List Int -> List Int -> List Int
stepRow above row below = rule (add3 (rowSums above 0) (rowSums row 0) (rowSums below 0)) row

generations :: List (List Int) -> Int -> List Int -> List (List Int)
generations !board n blank =
  if n == 0 then board else generations (stepRows blank board blank) (n - 1) blank

countRow :: List Int -> Int -> Int
countRow Nil !acc = acc
countRow (Cons c cs) !acc = countRow cs (acc + c)

population :: List (List Int) -> Int -> Int
population Nil !acc = acc
population (Cons row rest) !acc = population rest (countRow row acc)

-- A row of width cells with the given columns alive; cols is sorted.
makeRow :: Int -> Int -> List Int -> List Int
makeRow col width cols
  | col == width = Nil
  | otherwise = case cols of
      Cons c cs
        | c == col -> Cons 1 (makeRow (col + 1) width cs)
        | otherwise -> Cons 0 (makeRow (col + 1) width cols)
      Nil -> Cons 0 (makeRow (col + 1) width cols)

-- The R-pentomino: .XX / XX. / .X. with its top left at (22, 22).
startRow :: Int -> Int -> List Int
startRow r width
  | r == 22 = makeRow 0 width (Cons 23 (Cons 24 Nil))
  | r == 23 = makeRow 0 width (Cons 22 (Cons 23 Nil))
  | r == 24 = makeRow 0 width (Cons 23 Nil)
  | otherwise = zeros width

start :: Int -> Int -> List (List Int)
start r size = if r == size then Nil else Cons (startRow r size) (start (r + 1) size)

main :: IO ()
main = do
  args <- getArgs
  let n = case args of
        [] -> 100
        (arg : _) -> read arg
      width = 48
  print (population (generations (start 0 width) n (zeros width)) 0)
