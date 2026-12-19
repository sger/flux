{-# LANGUAGE BangPatterns #-}
{-# OPTIONS_GHC -fno-full-laziness -fno-cse #-}
-- Port of benchmarks/flux/knights.flx: knight's tours of an 8 x 8 board by
-- Warnsdorff's rule, with the visited squares kept in a strict list.
import System.Environment

data List a = Nil | Cons !a !(List a)

data Move = Move !Int !Int

moves :: List Move
moves =
  Cons (Move 1 2) $ Cons (Move 2 1) $ Cons (Move 2 (-1)) $ Cons (Move 1 (-2)) $
    Cons (Move (-1) (-2)) $ Cons (Move (-2) (-1)) $ Cons (Move (-2) 1) $ Cons (Move (-1) 2) Nil

member :: Int -> List Int -> Bool
member _ Nil = False
member x (Cons y ys) = x == y || member x ys

-- Whether the knight can land on (r, c): on the board and not yet visited.
free :: Int -> Int -> Int -> List Int -> Bool
free r c n path = r >= 0 && r < n && c >= 0 && c < n && not (member (r * n + c) path)

degree :: Int -> Int -> Int -> List Int -> List Move -> Int -> Int
degree _ _ _ _ Nil !acc = acc
degree r c n path (Cons (Move dr dc) rest) !acc =
  degree r c n path rest (if free (r + dr) (c + dc) n path then acc + 1 else acc)

-- The free square with the fewest onward moves, or -1 if there is none.
best :: Int -> Int -> Int -> List Int -> List Move -> Int -> Int -> Int
best _ _ _ _ Nil sq _ = sq
best r c n path (Cons (Move dr dc) rest) sq deg
  | free (r + dr) (c + dc) n path =
      pick r c n path rest sq deg ((r + dr) * n + c + dc) (degree (r + dr) (c + dc) n path moves 0)
  | otherwise = best r c n path rest sq deg

pick :: Int -> Int -> Int -> List Int -> List Move -> Int -> Int -> Int -> Int -> Int
pick r c n path ms sq deg cand d =
  if d < deg then best r c n path ms cand d else best r c n path ms sq deg

tour :: Int -> Int -> List Int -> List Int
tour sq n path =
  let next = best (sq `quot` n) (sq `rem` n) n path moves (-1) 9
   in if next < 0 then path else tour next n (Cons next path)

hash :: List Int -> Int -> Int
hash Nil !acc = acc
hash (Cons sq rest) !acc = hash rest ((acc * 67 + sq + 1) `rem` 1000000007)

run :: Int -> Int -> Int
run 0 !acc = acc
run i !acc =
  let start = i `rem` 64
   in run (i - 1) ((acc + hash (tour start 8 (Cons start Nil)) 0) `rem` 1000000007)

main :: IO ()
main = do
  args <- getArgs
  let n = case args of
        [] -> 10
        (arg : _) -> read arg
  print (run n 0)
