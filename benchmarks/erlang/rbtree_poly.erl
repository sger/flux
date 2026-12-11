-module(rbtree_poly).
-export([main/0, main/1]).

%% Port of benchmarks/flux/rbtree_poly.flx. Any keys work, as < orders every
%% Erlang term. Node(c, l, k, v, r) is {C, L, K, V, R} with C = red | black;
%% Leaf is the atom leaf.

main() ->
    run(4200000).

main([]) ->
    run(4200000);
main([Arg | _]) ->
    run(list_to_integer(Arg)).

run(N) ->
    Count = fun(_, V, R) -> case V of true -> R + 1; false -> R end end,
    io:format("~b~n", [fold(make_tree(0, N, leaf), 0, Count)]).

is_red({red, _, _, _, _}) -> true;
is_red(_) -> false.

balance_left({_, {red, LX, KX, VX, RX}, KY, VY, RY}, K, V, R) ->
    {red, {black, LX, KX, VX, RX}, KY, VY, {black, RY, K, V, R}};
balance_left({_, LY, KY, VY, {red, LX, KX, VX, RX}}, K, V, R) ->
    {red, {black, LY, KY, VY, LX}, KX, VX, {black, RX, K, V, R}};
balance_left({_, LX, KX, VX, RX}, K, V, R) ->
    {black, {red, LX, KX, VX, RX}, K, V, R};
balance_left(leaf, _, _, _) -> leaf.

balance_right(L, K, V, {_, {red, LX, KX, VX, RX}, KY, VY, RY}) ->
    {red, {black, L, K, V, LX}, KX, VX, {black, RX, KY, VY, RY}};
balance_right(L, K, V, {_, LX, KX, VX, {red, LY, KY, VY, RY}}) ->
    {red, {black, L, K, V, LX}, KX, VX, {black, LY, KY, VY, RY}};
balance_right(L, K, V, {_, LX, KX, VX, RX}) ->
    {black, L, K, V, {red, LX, KX, VX, RX}};
balance_right(_, _, _, leaf) -> leaf.

ins(leaf, Key, Value) ->
    {red, leaf, Key, Value, leaf};
ins({red, L, KX, VX, R}, Key, Value) ->
    if
        Key < KX -> {red, ins(L, Key, Value), KX, VX, R};
        KX < Key -> {red, L, KX, VX, ins(R, Key, Value)};
        true -> {red, L, Key, Value, R}
    end;
ins({black, L, KX, VX, R}, Key, Value) ->
    if
        Key < KX ->
            case is_red(L) of
                true -> balance_left(ins(L, Key, Value), KX, VX, R);
                false -> {black, ins(L, Key, Value), KX, VX, R}
            end;
        KX < Key ->
            case is_red(R) of
                true -> balance_right(L, KX, VX, ins(R, Key, Value));
                false -> {black, L, KX, VX, ins(R, Key, Value)}
            end;
        true -> {black, L, Key, Value, R}
    end.

set_black({_, L, K, V, R}) -> {black, L, K, V, R};
set_black(leaf) -> leaf.

insert(T, Key, Value) ->
    case is_red(T) of
        true -> set_black(ins(T, Key, Value));
        false -> ins(T, Key, Value)
    end.

fold({_, L, K, V, R}, Acc, F) -> fold(R, F(K, V, fold(L, Acc, F)), F);
fold(leaf, Acc, _) -> Acc.

make_tree(N, N, T) -> T;
make_tree(I, N, T) -> make_tree(I + 1, N, insert(T, I, I rem 10 =:= 0)).
