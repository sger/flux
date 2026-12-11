-module(pyth).
-export([main/0, main/1]).

%% Port of benchmarks/flux/pyth.flx.

main() ->
    run(4000).

main([]) ->
    run(4000);
main([Arg | _]) ->
    run(list_to_integer(Arg)).

run(N) ->
    io:format("~b~n", [pyth(N)]).

fold_int(Lo, Hi, Acc, _) when Lo > Hi -> Acc;
fold_int(Lo, Hi, Acc, F) -> fold_int(Lo + 1, Hi, F(Lo, Acc), F).

fold_while(Lo, Hi, Acc, _) when Lo > Hi -> Acc;
fold_while(Lo, Hi, Acc, F) ->
    case F(Lo, Acc) of
        {some, Next} -> fold_while(Lo + 1, Hi, Next, F);
        none -> Acc
    end.

pyth(N) ->
    fold_int(1, N div 3, 0, fun(X, XCount) ->
        XX = X * X,
        fold_int(X + 1, N div 2, XCount, fun(Y, YCount) ->
            YY = Y * Y,
            fold_while(Y + 1, N div 2, YCount, fun(Z, ZCount) ->
                ZZ = Z * Z,
                if
                    XX + YY =:= ZZ -> {some, ZCount + 1};
                    XX + YY >= ZZ, X + Y + Z =< N -> {some, ZCount};
                    true -> none
                end
            end)
        end)
    end).
