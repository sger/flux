-- Port of benchmarks/flux/pyth.flx.
import System.Environment

foldInt :: Int -> Int -> Int -> (Int -> Int -> Int) -> Int
foldInt lo hi acc f
  | lo > hi = acc
  | otherwise = let next = f lo acc in next `seq` foldInt (lo + 1) hi next f

foldWhile :: Int -> Int -> Int -> (Int -> Int -> Maybe Int) -> Int
foldWhile lo hi acc f
  | lo > hi = acc
  | otherwise =
      case f lo acc of
        Just next -> next `seq` foldWhile (lo + 1) hi next f
        Nothing -> acc

pyth :: Int -> Int
pyth n =
  foldInt 1 (n `div` 3) 0 $ \x xcount ->
    let xx = x * x
     in foldInt (x + 1) (n `div` 2) xcount $ \y ycount ->
          let yy = y * y
           in foldWhile (y + 1) (n `div` 2) ycount $ \z zcount ->
                let zz = z * z
                 in if xx + yy == zz
                      then Just (zcount + 1)
                      else
                        if xx + yy >= zz && x + y + z <= n
                          then Just zcount
                          else Nothing

main :: IO ()
main = do
  args <- getArgs
  let n = case args of
        [] -> 4000
        (arg : _) -> read arg
  print (pyth n)
