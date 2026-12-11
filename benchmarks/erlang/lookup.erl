-module(lookup).
-export([main/0, main/1]).

%% Port of benchmarks/flux/lookup.flx.

main() ->
    run(1000).

main([]) ->
    run(1000);
main([Arg | _]) ->
    run(list_to_integer(Arg)).

run(N) ->
    io:format("~b~n", [search(N, range(1, 1000000, []), 0)]).

range(Lo, Hi, Acc) when Hi < Lo -> Acc;
range(Lo, Hi, Acc) -> range(Lo, Hi - 1, [Hi | Acc]).

lookup([X | XX], Pred) ->
    case Pred(X) of
        true -> {some, X};
        false -> lookup(XX, Pred)
    end;
lookup([], _) -> none.

search(0, _, Found) -> Found;
search(I, Xs, Found) ->
    case lookup(Xs, fun(X) -> X + I =:= 0 end) of
        {some, _} -> search(I - 1, Xs, Found + 1);
        none -> search(I - 1, Xs, Found)
    end.
