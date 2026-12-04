-- Port of benchmarks/flux/rec_ack_direct.flx: sandmark's rec_seq_ack.
import System.Environment

ack :: Int -> Int -> Int
ack m n
  | m == 0 = n + 1
  | n == 0 = ack (m - 1) 1
  | otherwise = ack (m - 1) (ack m (n - 1))

main = do
  args <- getArgs
  let n =
        case args of
          [] -> 11
          (arg : _) -> read arg
  print (ack 3 n)
