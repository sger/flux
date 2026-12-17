-- Port of benchmarks/flux/rbtree_poly.flx. The Ord class is Haskell's own;
-- ghc -O2 may specialise the insertion for Int keys.
import System.Environment

data Color = Red | Black

data Tree k v
  = Leaf
  | Node !Color !(Tree k v) !k !v !(Tree k v)

isRed :: Tree k v -> Bool
isRed (Node Red _ _ _ _) = True
isRed _ = False

balanceLeft :: Tree k v -> k -> v -> Tree k v -> Tree k v
balanceLeft (Node _ (Node Red lx kx vx rx) ky vy ry) k v r =
  Node Red (Node Black lx kx vx rx) ky vy (Node Black ry k v r)
balanceLeft (Node _ ly ky vy (Node Red lx kx vx rx)) k v r =
  Node Red (Node Black ly ky vy lx) kx vx (Node Black rx k v r)
balanceLeft (Node _ lx kx vx rx) k v r = Node Black (Node Red lx kx vx rx) k v r
balanceLeft Leaf _ _ _ = Leaf

balanceRight :: Tree k v -> k -> v -> Tree k v -> Tree k v
balanceRight l k v (Node _ (Node Red lx kx vx rx) ky vy ry) =
  Node Red (Node Black l k v lx) kx vx (Node Black rx ky vy ry)
balanceRight l k v (Node _ lx kx vx (Node Red ly ky vy ry)) =
  Node Red (Node Black l k v lx) kx vx (Node Black ly ky vy ry)
balanceRight l k v (Node _ lx kx vx rx) = Node Black l k v (Node Red lx kx vx rx)
balanceRight _ _ _ Leaf = Leaf

ins :: Ord k => Tree k v -> k -> v -> Tree k v
ins Leaf key value = Node Red Leaf key value Leaf
ins (Node Red l kx vx r) key value
  | key < kx = Node Red (ins l key value) kx vx r
  | kx < key = Node Red l kx vx (ins r key value)
  | otherwise = Node Red l key value r
ins (Node Black l kx vx r) key value
  | key < kx =
      if isRed l
        then balanceLeft (ins l key value) kx vx r
        else Node Black (ins l key value) kx vx r
  | kx < key =
      if isRed r
        then balanceRight l kx vx (ins r key value)
        else Node Black l kx vx (ins r key value)
  | otherwise = Node Black l key value r

setBlack :: Tree k v -> Tree k v
setBlack (Node _ l k v r) = Node Black l k v r
setBlack Leaf = Leaf

insert :: Ord k => Tree k v -> k -> v -> Tree k v
insert t key value
  | isRed t = setBlack (ins t key value)
  | otherwise = ins t key value

foldTree :: Tree k v -> a -> (k -> v -> a -> a) -> a
foldTree (Node _ l k v r) acc f = foldTree r (f k v (foldTree l acc f)) f
foldTree Leaf acc _ = acc

makeTree :: Int -> Int -> Tree Int Bool -> Tree Int Bool
makeTree i n t
  | i == n = t
  | otherwise = let t' = insert t i (i `mod` 10 == 0) in t' `seq` makeTree (i + 1) n t'

count :: Tree Int Bool -> Int
count t = foldTree t 0 (\_ v r -> if v then r + 1 else r)

main :: IO ()
main = do
  args <- getArgs
  let n = case args of
        [] -> 4200000
        (arg : _) -> read arg
  print (count (makeTree 0 n Leaf))
