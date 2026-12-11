-- Port of benchmarks/flux/lookup.flx.
import Prelude hiding (lookup)
import System.Environment

data List = Nil | Cons !Int !List

range :: Int -> Int -> List -> List
range lo hi acc
  | hi < lo = acc
  | otherwise = range lo (hi - 1) (Cons hi acc)

lookup :: List -> (Int -> Bool) -> Maybe Int
lookup (Cons x xx) p
  | p x = Just x
  | otherwise = lookup xx p
lookup Nil _ = Nothing

run :: Int -> List -> Int -> Int
run 0 _ found = found
run i xs found =
  case lookup xs (\x -> x + i == 0) of
    Just _ -> run (i - 1) xs (found + 1)
    Nothing -> run (i - 1) xs found

main :: IO ()
main = do
  args <- getArgs
  let n = case args of
        [] -> 1000
        (arg : _) -> read arg
  print (run n (range 1 1000000 Nil) 0)
