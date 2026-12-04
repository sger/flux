-- Port of benchmarks/flux/rec_motzkin_direct.flx: sandmark's
-- rec_seq_motzkin.
import System.Environment

sumTo :: (Int -> Int) -> Int -> Int -> Int -> Int
sumTo f i stop acc = if i > stop then acc else sumTo f (i + 1) stop (acc + f i)

motz :: Int -> Int
motz n
  | n <= 1 = 1
  | otherwise =
      let limit = n - 2
          product i = motz i * motz (limit - i)
       in motz (n - 1) + sumTo product 0 limit 0

main = do
  args <- getArgs
  let n =
        case args of
          [] -> 21
          (arg : _) -> read arg
  print (motz n)
